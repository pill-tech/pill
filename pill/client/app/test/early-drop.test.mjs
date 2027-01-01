// What a component starts as its body runs, or from a `ref` (Solid 2.0 runs a ref as the element is made), is let go of
// however soon its owner is dropped. `onSettled(() => () => …)` never runs for an owner disposed before it settles, so
// a listener, observer or timer released from there alone stayed for good (#53734 N1): each is now released from an
// `onCleanup` in the body. Every case runs the component's own lines, as shipped, under the browser's Solid, with a
// page that counts what is still held.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
// The browser's Solid (Node resolves its server build, which settles nothing).
const { createEffect, createRoot, createSignal, flush, onCleanup, onSettled } = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));

/**
 * A component's own lines, from `from` up to and with `to`, run as they are shipped (their types dropped) with `given`
 * in scope; `back` is what they hand back.
 */
function linesOf(path, from, to, given, back) {
  const src = readFileSync(resolve(SRC, path), "utf8");
  const start = src.indexOf(from);
  const end = src.indexOf(to, start);
  assert.ok(start >= 0 && end > start, `${path}: its lines are found`);
  const js = ts.transpileModule(src.slice(start, end + to.length), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  return new Function(...Object.keys(given), `${js}\nreturn ${back};`)(...Object.values(given));
}

/** A page that holds what is started on it, and says how much of it is still held. */
function pageOf() {
  const held = new Set();
  // As the DOM keeps a listener: by its type, function and capture, so one removed with the wrong phase stays held.
  const target = () => {
    const mine = new Map();
    const keyed = (type, f, o) => {
      const capture = typeof o === "object" ? !!o?.capture : !!o;
      const key = [...mine.keys()].find((k) => k.type === type && k.f === f && k.capture === capture);
      return key ?? { type, f, capture };
    };
    return {
      addEventListener: (type, f, o) => {
        const k = keyed(type, f, o);
        mine.set(k, true);
        held.add(k);
      },
      removeEventListener: (type, f, o) => {
        const k = keyed(type, f, o);
        mine.delete(k);
        held.delete(k);
      },
    };
  };
  class Observer {
    observe() {
      held.add(this);
    }
    disconnect() {
      held.delete(this);
    }
  }
  const query = Object.assign(target(), { matches: false });
  const matchMedia = () => query;
  const document = Object.assign(target(), { documentElement: {}, querySelector: () => null });
  const window = Object.assign(target(), { matchMedia });
  return {
    held,
    given: {
      createEffect,
      createSignal,
      onCleanup,
      onSettled,
      document,
      window,
      matchMedia,
      MutationObserver: class extends Observer {},
      ResizeObserver: class extends Observer {},
      setTimeout: () => {
        const t = {};
        held.add(t);
        return t;
      },
      clearTimeout: (t) => held.delete(t),
      queueMicrotask: () => {},
      requestAnimationFrame: () => 0,
      themeType: () => "dark",
      focusScroller: () => {},
    },
  };
}

const el = () => ({ isConnected: false, clientWidth: 0, scrollHeight: 0, clientHeight: 0, querySelector: () => null });
const never = () => assert.fail("not called here");

/** Each place: its lines, what else they read, what they hand back, how it is started (a hook as it is called), and how much it then holds. */
const PLACES = [
  { name: "HtmlView's Dark or Light", path: "viz/HtmlView.tsx", from: "function useDark()", to: "return dark;\n}", back: "useDark", start: (f) => f(), holds: 1 },
  { name: "HtmlView's phone width", path: "viz/HtmlView.tsx", from: "function usePhone()", to: "return on;\n}", given: () => ({ PHONE_MAX: 700 }), back: "usePhone", start: (f) => f(), holds: 1 },
  { name: "HtmlView's stage", path: "viz/HtmlView.tsx", from: "let stageWatch:", to: "stageWatch?.disconnect());", given: () => ({ setStageW: never, putMiddle: never }), back: "watchStage", start: (f) => f(el()), holds: 1 },
  {
    name: "HtmlView's frame",
    path: "viz/HtmlView.tsx",
    from: "const mount = (el: HTMLIFrameElement",
    to: "onCleanup(unlink);",
    // Its page's link and the hand-over each listen on the window until stopped, and a page that never says it is ready is timed.
    given: ({ window, document }) => {
      const listens = () => {
        const f = () => {};
        window.addEventListener("message", f);
        return () => window.removeEventListener("message", f);
      };
      return {
        ...{ link: undefined, unhand: undefined, late: undefined, frame: undefined, closed: false },
        ...{ full: () => false, untrack: (f) => f(), wheels: { cancel: () => {} }, startMostMs: () => 1000 },
        ...{ rested: "", docBasis: () => "", tall: { hold: never, stop: () => {} } },
        ...{ heard: never, close: never, setStalled: never },
        // Its page may refuse a finger's moves: the document listens for them (`frameMoves`).
        moves: undefined,
        frameMoves: () => {
          const f = () => {};
          document.addEventListener("touchmove", f);
          return { want: () => {}, stop: () => document.removeEventListener("touchmove", f) };
        },
        linkView: () => ({ stop: listens() }),
        handDoc: listens,
      };
    },
    back: "mount",
    start: (f) => f(el(), { key: "k", channel: "c", html: "" }, false),
    holds: 4,
  },
  { name: "a chart's width", path: "viz/Chart.tsx", from: "function useWidth(", to: "  ];\n}", back: "useWidth", start: (f) => f()[1](el()), holds: 1 },
  { name: "a table's box", path: "viz/Table.tsx", from: "let sizes: ResizeObserver", to: "sizes.observe(table);\n  };", back: "watch", start: (f) => f(el()), holds: 1 },
  { name: "an ask's figures", path: "asks/Figures.tsx", from: "let sizes: ResizeObserver", to: "sizes.observe(table);\n  };", back: "watch", start: (f) => f(el()), holds: 1 },
  { name: "a diagram's less motion", path: "wiki/Mermaid.tsx", from: "function useReduced()", to: "return reduced;\n}", given: (page) => ({ lessMotion: () => false, onMotion: (f) => { const q = page.matchMedia("(prefers-reduced-motion: reduce)"); q.addEventListener("change", f); return () => q.removeEventListener("change", f); } }), back: "useReduced", start: (f) => f(), holds: 1 },
  { name: "a diagram's Dark or Light", path: "wiki/Mermaid.tsx", from: "function useDark()", to: "return dark;\n}", back: "useDark", start: (f) => f(), holds: 1 },
  { name: "a diagram's frame", path: "wiki/Mermaid.tsx", from: "let scroller: HTMLDivElement", to: "sizes.observe(el);\n  };", given: () => ({ title: () => "" }), back: "watch", start: (f) => f(el()), holds: 1 },
  { name: "the Wiki's pane", path: "wiki/Wiki.tsx", from: "let ro: ResizeObserver", to: ".observe(el);\n  };", given: () => ({ setPaneW: never }), back: "measure", start: (f) => f(el()), holds: 1 },
  { name: "the Assistant's screen", path: "assistant/Assistant.tsx", from: "let ro: ResizeObserver", to: ".observe(el);\n  };", given: () => ({ setCramped: never, STACK_BELOW: 0 }), back: "measure", start: (f) => f(el()), holds: 1 },
  { name: "the Roles page", path: "roles/Roles.tsx", from: "let ro: ResizeObserver", to: ".observe(el);\n  };", given: () => ({ setWidth: never }), back: "measure", start: (f) => f(el()), holds: 1 },
  { name: "the redesigned Roles", path: "roles/RolesLedger.tsx", from: "let ro: ResizeObserver", to: ".observe(el);\n  };", given: () => ({ setWidth: never }), back: "measure", start: (f) => f(el()), holds: 1 },
  {
    name: "a role's clamped words",
    path: "roles/Roles.tsx",
    from: "let ro: ResizeObserver | undefined;\n  let el: HTMLElement",
    to: "queueMicrotask(measure);\n  };",
    given: () => ({ open: () => false, setCut: () => {}, props: { text: "" } }),
    back: "watch",
    start: (f) => f(el()),
    holds: 1,
  },
  {
    name: "the entity cards' host",
    path: "attach/EntityHover.tsx",
    from: "const card = createHoverCardController",
    to: 'window.removeEventListener("blur", close);\n  });',
    // Its eight listeners, and what it hears of the tooltips (`onTip`, kit/tooltip.ts).
    given: (given, held) => ({ createHoverCardController: () => ({ isOpen: () => false, open: never, close: never }), closeTip: never, tipInside: never, onTip: (f) => (held.add(f), () => held.delete(f)) }),
    back: "undefined",
    start: () => {},
    holds: 9,
  },
];

for (const p of PLACES) {
  test(`${p.name} (${p.path}): dropped before it settles, nothing is left; nor once it has settled (#53734 N1)`, () => {
    for (const settles of [false, true]) {
      const { held, given } = pageOf();
      const dispose = createRoot((d) => {
        p.start(linesOf(p.path, p.from, p.to, { ...given, ...p.given?.(given, held) }, p.back));
        return d;
      });
      assert.equal(held.size, p.holds, "started as it is drawn");
      if (settles) flush();
      assert.equal(held.size, p.holds, "held while it stays");
      dispose();
      const how = settles ? "settled, then dropped" : "dropped before it settled";
      assert.equal(held.size, 0, `${how}: all let go`);
      flush();
      assert.equal(held.size, 0, `${how}: nor started again after`);
    }
  });
}
