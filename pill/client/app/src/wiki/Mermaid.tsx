// A ```` ```mermaid ```` diagram on a wiki page, drawn on this device. Mermaid never runs in the app's own page: it is
// drawn in a hidden frame of its own (`diagramFrame.ts`): the app's sandbox host page (`shell/sandboxFrame.ts`), served
// with a policy of its own (`sandbox allow-scripts allow-forms`), and the frame itself `sandbox="allow-scripts"` with no
// same-origin and no forms (a frame gets only the flags both say), so an opaque origin with no reach into the app; the host writes the diagram page it is handed, whose own
// policy blocks every load but its own two scripts (by a nonce of its own), inline style and `data:` pictures. Mermaid 13 draws
// without the page (it writes an SVG as text, and fetches nothing), and should anything it is given ever try to load, in
// the frame the browser blocks it before it leaves the device, whatever policy the page around it has (a desktop hub
// serves the app with none). Mermaid's bundle is loaded as text only when a page has a diagram, and the frame is made once, then
// reused; diagrams go to it only over the port its own page handed over. One that does not answer a diagram in time,
// or leaves its own page, is taken down and made again for the next; one that never starts is not made again.
// Before that a diagram is still read for the plainest ways to reach elsewhere (`refusal`, `diagram.ts`) and, holding
// any, shown as its source; it is drawn with `securityLevel: "stricter"` (no address but a relative one) and no pictures
// in labels, labels as SVG text, and the settings a diagram could change for itself locked (`SECURE`). The SVG the frame sends back is cleaned once more (`cleanSvg`)
// and shown as a picture (`<img>` from a `data:` address), never put into the page as markup, so nothing in it can run
// or load. Drawn in the app's own colours, again when Dark or Light changes; held still under reduced motion. A
// diagram that does not draw shows its source, said plainly; a tap opens it in Review to zoom.

import { Show, createEffect, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { themeType } from "../md/pierre";
import { svgUrl } from "../md/imageRef";
import { blobOfDataUrl, openDeliverableOverlay } from "../deliverables/overlayStore";
import { focusScroller } from "../md/Words";
import { Ic } from "../ui";
import { DIAGRAM_MOST, EDGES_MOST, SECURE, cleanSvg, diagramKind, diagramTitle, plainSource, refusal } from "./diagram";
import { LAYOUT, finish, themeFor } from "./diagramLook";
import type { DiagramColours } from "./diagramLook";
import { FRAME_STYLE, frameToken, framePage, readReply } from "./diagramFrame";
import type { FrameReply } from "./diagramFrame";
import { emptyFrame, frameSrc, handDoc } from "../shell/sandboxFrame";
import { watchLoads, watchUnload } from "../shell/frameGuard";
import { paletteKey } from "../appearance/active";
import { lessMotion, onMotion } from "../appearance/motion";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/wiki";

/**
 * How long a diagram may take to draw, and the frame to start once its page is set (not counting Mermaid's own bundle
 * coming in, which may be slow on a slow line, and has a limit of its own), before the frame is taken down.
 */
const DRAW_MOST_MS = 10_000;
const START_MOST_MS = 20_000;
const LOAD_MOST_MS = 120_000;

let script: Promise<string> | undefined;
const mermaidScript = (): Promise<string> =>
  (script ??= import("./mermaidScript").then((m) => m.default).catch((e: unknown) => ((script = undefined), Promise.reject(e))));

/**
 * Set once a frame's page was set and it could not start (it said it can't draw here, or never answered, as when the
 * sandbox host page is missing or served under the app's own policy, which runs no inline script): diagrams then fail
 * at once for the rest of the session, rather than each waiting and reading Mermaid's bundle again. Mermaid's bundle
 * failing to come in is not this: that is tried again.
 */
let cannotStart: Error | undefined;

type Drawn = Extract<FrameReply, { t: "drawn" }>;
interface Frame {
  el: HTMLIFrameElement;
  token: string;
  /** Once the frame is ready: the port it handed over, the only way a diagram goes in and a drawing comes back. */
  ready: Promise<MessagePort>;
  /** Fails once the frame is taken down, for whatever was waiting on it. */
  gone: Promise<never>;
  waiting: Map<string, (r: Drawn | Extract<FrameReply, { t: "csp" }>) => void>;
  close: () => void;
}

let frame: Frame | undefined;

/**
 * The diagram frame, made when first asked for: hidden, sandboxed, with its own token, nonce and policy. Taken down,
 * its page emptied, as soon as it leaves its own page (any `load` after its own two, the sandbox host page's and the
 * diagram page's written in its place, or the frame saying it leaves): a page it went to never receives a diagram,
 * since diagrams only go over the port its own page handed over. The second load counts only once the page's guard
 * vouches for it over that port (`shell/frameGuard.ts`): a page wiped (`document.open()`) is taken down as the guard
 * sees it, and one its frame navigated to after a wipe cannot answer at all. It is asked again for as long as the frame
 * lives (`watchUnload`).
 */
function openFrame(): Frame {
  if (frame) return frame;
  const token = frameToken();
  const nonce = frameToken();
  const el = document.createElement("iframe");
  el.setAttribute("sandbox", "allow-scripts");
  el.setAttribute("aria-hidden", "true");
  el.setAttribute("tabindex", "-1");
  el.setAttribute("title", t("wiki.dia.drawing"));
  el.setAttribute("style", FRAME_STYLE);
  el.className = "wk-mmd-frame";
  const waiting: Frame["waiting"] = new Map();
  let started: (port: MessagePort) => void = () => {};
  let failed: (e: Error) => void = () => {};
  const ready = new Promise<MessagePort>((res, rej) => ((started = res), (failed = rej)));
  let goneNow: (e: Error) => void = () => {};
  const gone = new Promise<never>((_, rej) => (goneNow = rej));
  ready.catch(() => undefined);
  gone.catch(() => undefined);
  let closed = false;
  let port: MessagePort | undefined;
  let late: ReturnType<typeof setTimeout> | undefined;
  let unhand: (() => void) | undefined;
  // Its own loads are two (the sandbox host page, then the diagram page written in its place, vouched for by its guard);
  // any load after that, or a wipe, is the frame on another page.
  const loads = watchLoads({
    ask: () => (port ? (port.postMessage({ token, t: "vouch" }), true) : false),
    end: () => made.close(),
  });
  // The app's own going (a reload cancelled, a download) has the page say it leaves too: not the page's doing.
  const unload = watchUnload({
    ear: window,
    ask: () => (port && loads.vouched ? (port.postMessage({ token, t: "vouch" }), true) : false),
    end: () => made.close(),
  });
  const onLoad = () => {
    if (closed) return;
    loads.load();
    if (port) unload.watch();
  };
  /** The frame could not start: taken down, and no other made this session. */
  const startFailed = (why: string) => {
    cannotStart ??= new Error(why);
    made.close();
  };
  const onPort = (ev: MessageEvent) => {
    if (closed) return;
    const r = readReply(ev.data, token);
    if (r?.t === "loaded") unload.heard();
    if (r?.t === "loaded" || r?.t === "reset") return loads.heard(r.t);
    if (r?.t === "drawn") waiting.get(r.id)?.(r);
    else if (r?.t === "csp") waiting.get("csp")?.(r);
  };
  const on = (ev: MessageEvent) => {
    if (closed || ev.source !== el.contentWindow || ev.source === null) return;
    const r = readReply(ev.data, token);
    if (!r) return;
    if (r.t === "leave") return unload.excuses() ? undefined : made.close();
    if (r.t !== "ready" || port) return;
    const p = ev.ports[0];
    if (!r.ok || !p) return startFailed("Diagrams can't be drawn here");
    port = p;
    port.onmessage = onPort;
    clearTimeout(late);
    started(port);
    loads.opened();
    // Asked to vouch from now on: a page that hung, or went without a word, is taken down for saying nothing.
    unload.watch();
  };
  const made: Frame = {
    el,
    token,
    ready,
    gone,
    waiting,
    close() {
      if (closed) return;
      closed = true;
      clearTimeout(late);
      loads.stop();
      unload.stop();
      removeEventListener("message", on);
      unhand?.();
      el.removeEventListener("load", onLoad);
      if (port) {
        port.onmessage = null;
        port.close();
      }
      // Emptied first: whatever page it is on goes at once.
      emptyFrame(el);
      el.remove();
      const e = new Error("The diagram frame closed");
      failed(e);
      goneNow(e);
      if (frame === made) frame = undefined;
    },
  };
  addEventListener("message", on);
  el.addEventListener("load", onLoad);
  frame = made;
  // Mermaid's bundle coming in has a limit of its own; failing, or too slow, it is tried again for the next diagram.
  late = setTimeout(() => made.close(), LOAD_MOST_MS);
  mermaidScript().then(
    (js) => {
      if (closed) return;
      // The token is the frame's channel too: the host page is handed the diagram page once, then hears nothing.
      unhand = handDoc(el, token, framePage(js, token, nonce));
      el.src = frameSrc(token);
      document.body.appendChild(el);
      // The start's own clock, from when its page is set.
      clearTimeout(late);
      late = setTimeout(() => startFailed("The diagram frame didn't start"), START_MOST_MS);
    },
    () => made.close(),
  );
  return made;
}

/** One diagram drawn at a time. */
let queue: Promise<unknown> = Promise.resolve();
let seq = 0;

/** Waits for `p`, or takes the frame down after `ms` and fails. */
function inTime<T>(p: Promise<T>, ms: number, f: Frame): Promise<T> {
  return new Promise<T>((res, rej) => {
    const t = setTimeout(() => (f.close(), rej(new Error("Took too long"))), ms);
    p.then(
      (v) => (clearTimeout(t), res(v)),
      (e: unknown) => (clearTimeout(t), rej(e)),
    );
  });
}

/** The SVG Mermaid drew in the frame for `source`, with `config`; or why it didn't. No guard but the frame's own. */
function drawInFrame(source: string, config: Record<string, unknown>): Promise<Drawn> {
  const run = queue.then(async () => {
    if (cannotStart) throw cannotStart;
    const f = openFrame();
    const port = await f.ready;
    const id = `wk-mmd-${++seq}`;
    const answer = new Promise<Drawn>((res) => f.waiting.set(id, (r) => res(r as Drawn)));
    port.postMessage({ token: f.token, t: "draw", id, source, config });
    try {
      return await inTime(Promise.race([answer, f.gone]), DRAW_MOST_MS, f);
    } finally {
      f.waiting.delete(id);
    }
  });
  queue = run.catch(() => undefined);
  return run;
}

/** A colour as Mermaid reads it (`#rrggbb`): any CSS colour the app's tokens hold, through a canvas. */
function hexOf(css: string, fallback: string): string {
  try {
    const ctx = document.createElement("canvas").getContext("2d");
    if (!ctx || !css) return fallback;
    ctx.fillStyle = fallback;
    ctx.fillStyle = css;
    const v = String(ctx.fillStyle);
    return /^#[0-9a-f]{6}$/i.test(v) ? v : fallback;
  } catch {
    return fallback;
  }
}

/** The app's colours for a diagram, read from its tokens where it is drawn. */
function palette(at: HTMLElement, dark: boolean): DiagramColours {
  const probe = document.createElement("span");
  probe.style.display = "none";
  at.appendChild(probe);
  const read = (token: string, fallback: string) => {
    probe.style.color = `var(${token})`;
    return hexOf(getComputedStyle(probe).color, fallback);
  };
  const text = read("--text", dark ? "#ecebe6" : "#121311");
  const text2 = read("--text-2", dark ? "#a3a29b" : "#5f5e58");
  // The diagram sits in its frame (`wiki.css`, `.wk-mmd`): its ground is the frame's surface, the panel, and a node is
  // filled one step up from it, the control. A frame inside a callout says its own two (`--wk-dia-*`).
  const surf = read("--wk-dia-surf, var(--u-panel, var(--panel))", dark ? "#1d1e1b" : "#e7e7e2");
  const fill = read("--wk-dia-fill, var(--u-control, var(--control))", dark ? "#2a2b27" : "#deded9");
  const line = read("--line", dark ? "#3a3b37" : "#d9d8d2");
  // A chart's series, in the app's own order (`design/canvas.css`): Mermaid's are creams that hardly show on the panel.
  const series = (dark ? ["#3987e5", "#ec4c22", "#1baf7a", "#bb7f00", "#7d6ae6", "#d2648f"] : ["#2a78d6", "#e0461a", "#14966a", "#a87200", "#6250d6", "#c05289"]).map((hex, i) => read(`--s${i}`, hex));
  const fault = read("--u-fault", dark ? "#ff5c6c" : "#c0182a");
  probe.remove();
  return { surf, fill, text, text2, line, fault, series };
}

/**
 * The drawing as a picture of its own size (its `viewBox`'s, so it scales down to the page and never past itself),
 * cleaned of anything that could load, run or link elsewhere, finished as the app draws one (`diagramLook.ts`), and held
 * still under `reduced` motion.
 */
function sized(svg: string, reduced: boolean, colours: DiagramColours): string {
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
  const root = doc.documentElement;
  if (root.nodeName.toLowerCase() !== "svg" || doc.querySelector("parsererror")) throw new Error("Not a drawing");
  cleanSvg(root, reduced);
  finish(root, colours);
  const vb = (root.getAttribute("viewBox") ?? "").trim().split(/[\s,]+/).map(Number);
  if (vb.length === 4 && vb.every(Number.isFinite) && vb[2]! > 0 && vb[3]! > 0) {
    root.setAttribute("width", String(Math.ceil(vb[2]!)));
    root.setAttribute("height", String(Math.ceil(vb[3]!)));
  }
  root.removeAttribute("style");
  root.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  return new XMLSerializer().serializeToString(root);
}

/**
 * The settings `source` is drawn with: the app's colours, as its kind wears them, and what a diagram may not change.
 * `output.cssVariables` off writes each colour as itself: Mermaid's own way is variables in the drawing's root `style`,
 * which `sized` takes off. `maxEdges` is said because Mermaid 13's own is ten times 12's: a phone lays the diagram out too.
 */
function configFor(source: string, dark: boolean, colours: DiagramColours): Record<string, unknown> {
  return {
    startOnLoad: false,
    securityLevel: "stricter",
    imageLabels: false,
    secure: [...SECURE],
    maxTextSize: DIAGRAM_MOST,
    maxEdges: EDGES_MOST,
    theme: "base",
    darkMode: dark,
    themeVariables: themeFor(colours, dark, diagramKind(source)),
    fontFamily: 'ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif',
    ...LAYOUT,
    // More people than Mermaid's own six variables hold start again from the first.
    journey: { actorColours: [...colours.series] },
    output: { cssVariables: false },
    suppressErrorRendering: true,
  };
}

/** A diagram drawn in the frame and cleaned: its picture's address, or why it wasn't. */
async function drawn(source: string, dark: boolean, at: HTMLElement, reduced: boolean): Promise<string> {
  const words = plainSource(source);
  const colours = palette(at, dark);
  const r = await drawInFrame(words, configFor(words, dark, colours));
  if (!r.ok) throw new Error("This diagram couldn't be drawn");
  return svgUrl(new TextEncoder().encode(sized(r.svg, reduced, colours)));
}

/** A diagram drawn: its picture's address, or why it wasn't. A refused one never reaches Mermaid. */
export function drawMermaid(source: string, dark: boolean, at: HTMLElement, reduced = false): Promise<string> {
  const why = refusal(source);
  if (why) return Promise.reject(new Error(`Not drawn: ${why}`));
  return drawn(source, dark, at, reduced);
}

/** Whether less motion is asked for, by the member or their device, followed as it changes. */
function useReduced(): () => boolean {
  const [reduced, setReduced] = createSignal(lessMotion(), { ownedWrite: true });
  // Said in the body, not from `onSettled`, which never runs for an owner dropped before it settles.
  onCleanup(onMotion((less) => setReduced(less)));
  return reduced;
}

/** Dark or Light as the app is drawn now, followed as it changes. */
function useDark(): () => boolean {
  const [dark, setDark] = createSignal(themeType() === "dark", { ownedWrite: true });
  const watch = new MutationObserver(() => setDark(themeType() === "dark"));
  watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-mode"] });
  onCleanup(() => watch.disconnect());
  return dark;
}

type State = { s: "wait" } | { s: "ok"; url: string } | { s: "no" };

export function MermaidBlock(props: { source: string }): JSX.Element {
  const dark = useDark();
  const reduced = useReduced();
  const [state, setState] = createSignal<State>({ s: "wait" }, { ownedWrite: true });
  let box: HTMLElement | undefined;
  const title = () => diagramTitle(props.source);
  createEffect(
    () => [props.source, dark(), reduced(), paletteKey()] as const,
    ([source, d, r]) => {
      let live = true;
      if (!box) return;
      drawMermaid(source, d, box, r).then(
        (url) => live && setState({ s: "ok", url }),
        () => live && setState({ s: "no" }),
      );
      return () => void (live = false);
    },
  );
  const open = () => {
    const s = state();
    if (s.s !== "ok") return;
    // The drawn diagram's own SVG, held as a file on this device: the overlay draws it from a `data:` address of its
    // checked bytes, zoomed and panned as any picture.
    const blob = blobOfDataUrl(s.url);
    if (blob) openDeliverableOverlay({ target: { kind: "local", blob, name: `${title() || t("wiki.dia.name")}.svg` }, context: "page", title: title() || t("wiki.dia.name") });
  };
  // The frame scrolls sideways when the diagram is wider than the column, and only then takes a tab stop, named, so a
  // keyboard can read it (as a table's box does, `md/Words.tsx`).
  let scroller: HTMLDivElement | undefined;
  const reach = () => scroller && focusScroller(scroller, t("wiki.dia.scrolls", { title: title() }));
  let sizes: ResizeObserver | undefined;
  onCleanup(() => sizes?.disconnect());
  const watch = (el: HTMLDivElement) => {
    scroller = el;
    if (typeof ResizeObserver !== "function") return;
    sizes ??= new ResizeObserver(() => reach());
    sizes.observe(el);
  };
  return (
    <figure ref={(el) => (box = el)} class="wk-blk wk-mmd" data-state={state().s} aria-busy={state().s === "wait" ? "true" : undefined}>
      <Show
        when={state().s !== "no"}
        fallback={
          <div class="wk-blk-x">
            <p class="wk-blk-why">{t("wiki.dia.couldnt")}</p>
            <pre class="wk-blk-src">
              <code>{props.source}</code>
            </pre>
          </div>
        }
      >
        <Show when={state().s === "ok" && (state() as Extract<State, { s: "ok" }>)} fallback={<span class="wk-mmd-w" role="img" aria-label={title()} />}>
          {(ok) => (
            <>
              <div class="wk-mmd-x" ref={watch}>
                <img class="wk-mmd-i" src={ok().url} alt={title()} decoding="async" draggable="false" onLoad={reach} />
              </div>
              <figcaption class="wk-cap">
                <span class="wk-cap-t">{title()}</span>
                <button type="button" class="u-ib wk-zoom" aria-label={t("wiki.dia.larger")} title={t("wiki.dia.larger")} onClick={open}>
                  <Ic i="i-full" class="ic" />
                </button>
              </figcaption>
            </>
          )}
        </Show>
      </Show>
    </figure>
  );
}

// For the tests only: the guard as the page runs it (a diagram's refusal, a drawing cleaned), a diagram drawn in the
// frame with no refusal first (so a test sees the frame itself keep it in), what the frame's policy blocked, and
// Mermaid's bundle as text (for a test's own unguarded control).
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillDiagram?: unknown }).__pillDiagram = {
    refusal,
    clean(svg: string, reduced: boolean): string {
      const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
      cleanSvg(doc.documentElement, reduced);
      return new XMLSerializer().serializeToString(doc.documentElement);
    },
    async unguarded(source: string): Promise<{ ok: boolean; svg?: string; why?: string; csp: string[] }> {
      let r: Drawn;
      const dark = themeType() === "dark";
      const colours = palette(document.body, dark);
      try {
        r = await drawInFrame(source, configFor(source, dark, colours));
      } catch (e) {
        return { ok: false, why: String(e), csp: [] };
      }
      // What the frame's policy blocked is kept, whether or not what came back is a drawing.
      try {
        return r.ok ? { ok: true, svg: sized(r.svg, false, colours), csp: r.csp } : { ok: false, why: r.why, csp: r.csp };
      } catch (e) {
        return { ok: false, why: String(e), csp: r.csp };
      }
    },
    async blocked(): Promise<string[]> {
      const f = frame;
      if (!f) return [];
      const port = await f.ready;
      const answer = new Promise<string[]>((res) => f.waiting.set("csp", (r) => res(r.csp)));
      port.postMessage({ token: f.token, t: "csp" });
      try {
        return await inTime(Promise.race([answer, f.gone]), 2000, f);
      } finally {
        f.waiting.delete("csp");
      }
    },
    frames: () => document.querySelectorAll("iframe.wk-mmd-frame").length,
    script: mermaidScript,
  };
}
