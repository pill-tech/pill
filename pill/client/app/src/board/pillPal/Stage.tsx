// A live Pill Pal: the agent's 3D bot, drawn by the page's one shared renderer (live.js) while it has
// something to show, and still between. It breathes, blinks, looks at the cursor, plays the clip for
// what the agent is doing (state.ts says which), reacts to a click (one of five click reactions, picked at
// random, unless `clickable` is false), and, where it is interactive, spins round on a drag. Its harness's Crown Halo swaps in place when
// the harness changes. It is always the whole bot, feet to hat, in a portrait stage it fills, standing on
// the surface it owns with no tile behind it (cut.ts: the halo from 96px, the small cut under 56px, the
// capsule alone under 28px). Until its first frame it shows the brand capsule in its hue; with no WebGL2,
// a full pool or a lost context that does not come back it keeps the still picture (RoleBotAvatar's),
// with reduced motion it stands still, and on a software renderer it keeps the still picture. The renderer and three load with the first stage, in a chunk of their own.

import { crafted } from "../../craft/which";
import { Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import { render } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { StaticAvatar, hueColor } from "../RoleBotAvatar";
import { palTraits } from "./traits";
import { cutFor, widthFor } from "./cut";
import type { Facing } from "./cut";
import type { ClickClipId, StageHandle } from "./live.js";
import type { PalClip } from "./state";
import "../../design/pillpal.css";
import { palette, paletteKey } from "../../appearance/active";
import { mix } from "../../appearance/color";
import { lessMotion, onMotion } from "../../appearance/motion";

export type { PalClip };
export { palClip, calmClip, openedClip, ENTRANCE_MS } from "./state";
export const PAL_CLIPS: readonly PalClip[] = ["spawn", "idle", "thinking", "tool", "post", "approval", "merged", "error"];

export interface PalStageProps {
  /** The role's slug or name (`workhorse`, `Tester`). */
  role: string;
  /** The harness it runs on (`claude-code`, `codex`, `antigravity`...): its Crown Halo floats overhead. None: no mark. */
  harness: string | null;
  /** The pal's height, in CSS pixels: its width and cut follow from it (cut.ts). */
  size: number;
  /** What the agent is doing: thinking, tool and approval hold while set; the rest play once, then idle. */
  clip?: PalClip;
  /** Drag spins it round (360 degrees); the cursor is tracked either way. */
  interactive?: boolean;
  /** A click plays a click reaction (one of five, picked at random). On unless false. */
  clickable?: boolean;
  /** Its accessible name. None: decoration. */
  label?: string;
  /** The agent's handle, hue and seed: the same bot as its avatar everywhere. */
  handle?: string | null;
  hue?: number | null;
  seed?: string | null;
  /** A brighter halo (running a turn). */
  glow?: boolean;
  /** Which way it turns: towards what it works on (front by default), or an exact yaw. */
  facing?: Facing;
  yaw?: number;
  /** Stands on a 2D UI edge (the Desk, an ask, a plinth card): a tight contact shadow. Off for a pal standing in the open. */
  edge?: boolean;
  /** Rests between a loop's plays: a pal at work now and then, not one that never stops moving. */
  calm?: boolean;
  class?: string;
}

type Live = typeof import("./live.js");
let live: Promise<Live | null> | null = null;
const loadLive = (): Promise<Live | null> =>
  (live ??= import("./live.js").then(
    (m) => {
      const g = globalThis as { __PILL_TEST__?: boolean; __pillStage?: unknown };
      if (g.__PILL_TEST__)
        g.__pillStage = {
          stats: m.liveStats,
          pose: (el: Element) => (el as { __handle?: StageHandle }).__handle?.pose() ?? null,
          poke: (el: Element, id?: ClickClipId) => (el as { __handle?: StageHandle }).__handle?.poke(id) ?? null,
          still: () => import("./snap").then(() => true),
        };
      return m;
    },
    () => ((live = null), null),
  ));

/**
 * After the page's first paint, when it is idle: a stage's WebGL (the context, the studio's lighting, its bot's
 * programs) is made then, never in the task that mounts it, so the first paint (and a turn's start, when its
 * pal mounts) shows the capsule at once instead of waiting on the GPU. At most PAINT_WAIT_MS on a page that is
 * never idle.
 */
const PAINT_WAIT_MS = 150;
const afterPaint = (): Promise<void> =>
  new Promise((done) => {
    const ric = (globalThis as { requestIdleCallback?: (cb: () => void, o: { timeout: number }) => number }).requestIdleCallback;
    const go = () => (ric ? ric(() => done(), { timeout: PAINT_WAIT_MS }) : setTimeout(done, PAINT_WAIT_MS));
    // a frame first: the idle time asked for is after this paint, not before it
    if (typeof requestAnimationFrame === "function" && document.visibilityState === "visible") requestAnimationFrame(() => go());
    else go();
  });

const themeNow = (): "dark" | "light" => (document.documentElement.dataset.mode === "paper" ? "light" : "dark");
/** The stage a Pal stands on and its ring, in the page's palette: halfway from the ground to the panel, and the text. */
const tonesNow = () => {
  const p = palette();
  if (p.id === "pill") return null;
  return { stage: { dark: mix(p.dark.ground, p.dark.panel, 0.5), light: mix(p.light.ground, p.light.panel, 0.5) }, ring: { dark: p.dark.text, light: p.light.text } };
};

export function PalStage(props: PalStageProps): JSX.Element {
  return (
    <Show when={!crafted()}>
      <LivePal {...props} />
    </Show>
  );
}
function LivePal(props: PalStageProps): JSX.Element {
  const [mode, setMode] = createSignal<"wait" | "live" | "still">("wait", { ownedWrite: true });
  const [drawn, setDrawn] = createSignal(false, { ownedWrite: true });
  const [theme, setTheme] = createSignal<"dark" | "light">(themeNow(), { ownedWrite: true });
  const [reduced, setReduced] = createSignal(lessMotion(), { ownedWrite: true });
  const [handle, setHandle] = createSignal<StageHandle | null>(null, { ownedWrite: true });
  let canvas: HTMLCanvasElement | undefined;
  let mounted: StageHandle | null = null;
  let played: string | null = null;

  const traits = createMemo(() => palTraits({ role: props.role, handle: props.handle ?? null, hue: props.hue ?? null, harness: props.harness, seed: props.seed ?? null }));
  const spec = createMemo(() => ({
    combo: traits().combo,
    harness: traits().harness,
    theme: theme(),
    tone: paletteKey(),
    tones: tonesNow(),
    size: props.size,
    dpr: globalThis.devicePixelRatio || 1,
    reduced: reduced(),
    interactive: !!props.interactive,
    clickable: props.clickable !== false,
    live: !!props.glow,
    calm: !!props.calm,
    facing: props.facing,
    yaw: props.yaw,
    edge: !!props.edge,
  }));
  const cut = createMemo(() => cutFor(props.size, !!traits().harness));
  const width = createMemo(() => widthFor(props.size, !!traits().harness));

  onSettled(() => {
    const mo = new MutationObserver(() => setTheme(themeNow()));
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-mode"] });
    const offMotion = onMotion((less) => setReduced(less));
    let gone = false;
    // The chunk loads at once; the stage is made once the page has painted.
    void Promise.all([loadLive(), afterPaint()]).then(([m]) => {
      if (gone) return;
      const h = m && canvas ? m.mountStage(canvas, spec(), { drawn: () => setDrawn(true), lost: () => ((mounted = null), setHandle(null), setMode("still")) }) : null;
      if (!h) return void setMode("still");
      (canvas as unknown as { __handle?: StageHandle }).__handle = h;
      mounted = h;
      played = props.clip ?? "idle";
      h.clip(played as PalClip);
      setHandle(h);
      setMode("live");
    });
    return () => {
      gone = true;
      mo.disconnect();
      offMotion();
    };
  });
  onCleanup(() => {
    mounted?.dispose();
    mounted = null;
  });

  // New props reach the stage as they change; the bot is rebuilt only when what it is drawn from changes.
  createEffect(
    () => [handle(), JSON.stringify(spec())] as const,
    ([h]) => {
      if (h) h.update(spec());
    },
  );
  createEffect(
    () => [handle(), props.clip ?? "idle"] as const,
    ([h, c]) => {
      if (!h || c === played) return;
      played = c;
      h.clip(c);
    },
  );

  return (
    <Show
      when={mode() !== "still" && !cut().capsule}
      fallback={<StaticAvatar role={props.role} handle={props.handle ?? undefined} hue={props.hue} harness={props.harness} seed={props.seed} glow={props.glow} size={props.size} label={props.label} class={props.class} facing={props.facing} yaw={props.yaw} edge={props.edge} />}
    >
      <span
        // Never one string: that writes the whole attribute over, and live.js's own classes (`pps-jump`, `pps-pass`) with
        // it. Its first picture is drawn mid-spawn, so `on` took the jump off: the taller canvas stood in the stage's own
        // row for a frame, and pushed the pal down out of its place.
        class={["pps", props.class ?? "", { on: drawn(), spin: !!props.interactive, poke: props.clickable !== false }]}
        data-pal={drawn() ? "live" : "loading"}
        data-clip={props.clip ?? "idle"}
        data-role={props.role}
        data-win={cut().win}
        data-cut={cut().small ? "small" : "full"}
        style={{ width: `${width()}px`, height: `${props.size}px`, "--c": hueColor(props.hue) }}
        role={props.label ? "img" : undefined}
        aria-label={props.label || undefined}
        aria-hidden={props.label ? undefined : "true"}
      >
        <svg class="pps-cap" viewBox="0 0 48 48" width={width()} height={width()} aria-hidden="true">
          <g transform="rotate(-12 24 24)">
            <rect x="9" y="17" width="30" height="14" rx="7" fill="none" stroke="currentColor" stroke-width="1.35" vector-effect="non-scaling-stroke" />
            <path d="M24 17h-8a7 7 0 0 0 0 14h8z" fill="var(--c)" />
          </g>
        </svg>
        <canvas ref={(el) => (canvas = el)} class="pps-cv" aria-hidden="true" />
      </span>
    </Show>
  );
}

// For the tests only: a stage of its own in `el`, its props changed from outside.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillStageMount?: unknown }).__pillStageMount = (el: HTMLElement, first: PalStageProps) => {
    let set: ((p: PalStageProps) => void) | null = null;
    let cur = first;
    const stop = render(() => {
      const [p, setP] = createSignal<PalStageProps>(first, { ownedWrite: true });
      set = setP;
      return (
        <PalStage role={p().role} harness={p().harness} size={p().size} clip={p().clip} interactive={p().interactive} clickable={p().clickable} label={p().label} handle={p().handle} hue={p().hue} seed={p().seed} glow={p().glow} calm={p().calm} facing={p().facing} yaw={p().yaw} edge={p().edge} />
      );
    }, el);
    return {
      set: (next: Partial<PalStageProps>) => {
        cur = { ...cur, ...next };
        set?.(cur);
      },
      stop,
    };
  };
}
