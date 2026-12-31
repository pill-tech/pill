// A cloud sandbox's screen in the live preview (`LiveSessionPreview.tsx`): how it is watched, who drives it, and the one
// status it says, as data. Pure, so it is tested with no page. Apart from `liveSession.ts`, which the chrome reads from
// the start: these words come with the thread.

import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import { isSandboxScreen } from "./liveSession";
import type { SessionRow, ShownFrame } from "./liveSession";

/** How long one way of watching a screen may take to draw before the next is tried. */
export const SCREEN_WITHIN_MS = 10_000;
/** How long a take over, or a hand back, may take to show on the row before it is said not to have happened. */
export const TAKEOVER_WITHIN_MS = 10_000;

/**
 * How a sandbox's screen stands here: on its way, drawn live, lost after it was drawn (its last frame stands while it is
 * asked again), or its pictures alone.
 */
export type ScreenPhase = "connecting" | "live" | "reconnecting" | "frames";

/** The shape a sandbox's screen has: its row's, else its newest picture's, else a desktop's 16:10 or a phone's 9:16. */
export function sandboxShape(s: Pick<SessionRow, "kind" | "width" | "height">, f: Pick<ShownFrame, "width" | "height"> | null): number {
  const of = (x: { width?: number | null; height?: number | null } | null) => (x && Number(x.width) > 0 && Number(x.height) > 0 ? Number(x.width) / Number(x.height) : 0);
  return of(s) || of(f) || (s.kind === "sandbox_android" ? 0.5625 : 1.6);
}

/** Whether a person drives a sandbox's screen, as its row says. */
export const humanDrives = (s: Pick<SessionRow, "kind" | "controller"> | null | undefined): boolean => !!s && isSandboxScreen(s.kind) && s.controller === "human";

/**
 * Who drives, in words, or none: a person (`Shared control` where the agent is not held back, so `You're in control`
 * never stands while it can still click), or the agent while its turn runs (a session outlives its turn).
 */
export function controlWord(s: Pick<SessionRow, "kind" | "controller" | "agent_paused"> | null | undefined, working: boolean): string {
  if (!s || !isSandboxScreen(s.kind)) return "";
  if (humanDrives(s)) return s.agent_paused === false ? t("thread.live.sharedControl") : t("thread.live.inControl");
  return working ? t("thread.live.agentDriving") : "";
}

/** The one status a sandbox's enlarged view says, the first that holds (a stop that failed is its own pill, before them). */
export function screenStatus(phase: ScreenPhase, control: string): string {
  if (phase === "reconnecting") return t("thread.cua.reconnecting");
  if (phase === "connecting") return t("thread.live.connecting");
  if (phase === "frames") return t("thread.live.notLive");
  return control;
}

/** What to do once a screen's VNC closed: ask again after a wait, ask a new ticket at once, or show its pictures. */
export type VncEnd = "retry" | "ticket" | "frames";

/**
 * What a VNC's close code asks (`pill/crates/hub/src/screen_vnc.rs`; on an end-to-end way a refusal is 4000 and its HTTP
 * status): 4410, 4404 and 4409 are a screen stopped or shown another way, 4429 a provider with no room for another
 * viewer; none of them is asked again. 4403 is a ticket or an access that changed: a new ticket, once (`opened`: on a way
 * whose tunnel never opened it is a host that is not the hub, so never). Anything else is a line lost.
 */
export function vncEnd(code: number, opened: boolean, askedAgain: boolean): VncEnd {
  if (code === 4410 || code === 4404 || code === 4409 || code === 4429) return "frames";
  if (code === 4403) return opened && !askedAgain ? "ticket" : "frames";
  return "retry";
}
