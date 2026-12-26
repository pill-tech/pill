// Types for live.js (plain JavaScript beside the approved Studio's pal.js and the vendored three).
import type { Combo } from "./traits";
import type { HarnessId } from "./icons";
import type { Facing } from "./cut";

export type ClipId = "spawn" | "idle" | "thinking" | "tool" | "post" | "approval" | "merged" | "error";
/** A click reaction (anim.js CLICK_CLIPS): `click_reduced` is reduced motion's, a smile and a glow with nothing moving. */
export type ClickClipId = "click_hop" | "click_hop_2" | "click_twirl" | "click_twirl_ccw" | "click_wave" | "click_curious" | "click_boop" | "click_busy" | "click_eager" | "click_reduced";

export interface StageSpec {
  combo: Combo;
  harness: HarnessId | null;
  theme: "dark" | "light";
  /** The page's palette, named (`appearance/active.ts`), and the stage and ring it gives a Pal; null, Pill Default's. */
  tone?: string;
  tones?: { stage: { dark: string; light: string }; ring: { dark: string; light: string } } | null;
  /** The pal's height, in CSS pixels: its width and cut follow (cut.ts). */
  size: number;
  dpr: number;
  /** prefers-reduced-motion: a still pose. */
  reduced: boolean;
  /** Drag spins the bot round (a turntable). */
  interactive: boolean;
  /** A click plays a click reaction (one of five, picked at random). On unless false. */
  clickable?: boolean;
  /** A brighter halo. */
  live: boolean;
  /** Which way it turns (front by default), or an exact yaw. */
  facing?: Facing;
  yaw?: number;
  /** Stands on a 2D UI edge (the Desk, an ask, a plinth card): a tight contact shadow. Off for a pal standing in the open. */
  edge?: boolean;
  /** Rests between a loop's plays (thinking, tool, approval) instead of playing it back to back. */
  calm?: boolean;
}

export interface StagePose {
  yaw: number;
  pitch: number;
  lookX: number;
  lookY: number;
  orbit: number;
  harness: HarnessId | null;
  icon: string | null;
  clip: string;
  steady: string;
  frames: number;
  reduced: boolean;
  visible: boolean;
  /** The picture's height and width, in device pixels. */
  px: number;
  w: number;
  h: number;
  /** Its framing window: A (feet to hat) or B (feet to halo). */
  win: "A" | "B";
  halo: boolean;
  /** The small cut (28 to 55px tall). */
  small: boolean;
  baseYaw: number;
  /** The board-post ring's colour, as #RRGGBB. */
  ring: string | null;
}

export interface StageHandle {
  update(next: Partial<StageSpec>): void;
  clip(id: ClipId | null | undefined): void;
  /** A click reaction (`id`, or one picked at random): the clip played, or null when no bot is drawn. */
  poke(id?: ClickClipId): ClickClipId | null;
  pose(): StagePose | null;
  dispose(): void;
}

export function mountStage(canvas: HTMLCanvasElement, spec: StageSpec, on?: { drawn?: () => void; lost?: () => void }): StageHandle | null;

export function liveStats(): { stages: number; visible: number; frames: number; losses: number; unavailable: boolean; running: boolean; soft: boolean; core: number; opened: number };
