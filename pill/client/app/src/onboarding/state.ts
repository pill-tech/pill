// The setup guide's pure rules: when it may open by itself, how its screens are written in the address, the tour's
// sample state, and what the live checklist says from the workspace's real rows. No page, no hub: the tests read it.

import { ASKS, BEAT_COUNT, CHECKS, DIAL, ONBOARDING_STEPS, STEPS, promptName } from "./data";
import type { NavStep, OnboardingStep } from "./data";

/** The assistant's name until it is given one (`ASSISTANT_NAME` in ui.tsx). */
const DEFAULT_NAME = "Pill-E";

/** Set once the guide has been closed or finished on this device: it never opens by itself again. */
export const WELCOME_SEEN = "pill.welcome-seen";
/** What the guide keeps on this device between visits: the tour's sample state and which steps were passed. */
export const PROGRESS = "pill.onboarding";

// ------------------------------------------------------------ opening by itself

export interface AutoOpenFacts {
  /**
   * The app's one first-sync guard (`syncSettled()` in `shell/hub.ts`, held steady by `useSteady`, with the first
   * sync's screen down): the copy is known to be the workspace's. A device holding a whole copy knows at once; a newly
   * paired one only once its first whole catch-up ended (a first part opened at Home carries no thread and no project).
   */
  settled: boolean;
  /** `hub.status`'s `setup.ready`: undefined until the hub has said. */
  ready: boolean | undefined;
  /** The workspace's threads and projects, once loaded (undefined before). */
  threads: number | undefined;
  projects: number | undefined;
  /** `localStorage[WELCOME_SEEN]`. */
  seen: string | null;
}

/**
 * Whether the guide opens by itself: `wait` until the copy is whole enough to tell (a device newly paired to a full
 * workspace never sees it flash before its rows arrive), then `open` only for a workspace that cannot run anything,
 * holds no thread and no project, and was never closed here; else `skip`, decided once.
 */
export function shouldAutoOpenOnboarding(f: AutoOpenFacts): "wait" | "open" | "skip" {
  // Only settled: a first part opened at Home carries no thread and no project (`Part::First`), so a device newly paired
  // to a workspace with Home threads would see the guide before its threads came.
  if (f.settled !== true) return "wait";
  if (f.ready === undefined || f.threads === undefined || f.projects === undefined) return "wait";
  if (f.seen === "1") return "skip";
  return f.ready === false && f.threads === 0 && f.projects === 0 ? "open" : "skip";
}

// ------------------------------------------------------------ the address

export interface OnboardingPlace {
  step: OnboardingStep;
  /** The tour's idea, 1 to 5, on `how`. */
  beat?: number;
}

/** The guide's place from the address parts after `onboarding` (`how/3`, `assistant`). Anything else is the welcome. */
export function onboardingFromParts(parts: readonly string[]): OnboardingPlace {
  const [a = "", b = ""] = parts;
  if (a === "how") {
    const n = Math.min(BEAT_COUNT, Math.max(1, parseInt(b, 10) || 1));
    return { step: "how", beat: n };
  }
  if ((ONBOARDING_STEPS as readonly string[]).includes(a) && a !== "welcome" && a !== "how") return { step: a as OnboardingStep };
  return { step: "welcome" };
}

/** The address of a place in the guide, after `#/`: `onboarding`, `onboarding/how/2`, `onboarding/devices`. */
export function onboardingPath(p: OnboardingPlace): string {
  if (p.step === "welcome") return "onboarding";
  if (p.step === "how") return `onboarding/how/${Math.min(BEAT_COUNT, Math.max(1, p.beat ?? 1))}`;
  return `onboarding/${p.step}`;
}

// ------------------------------------------------------------ steps

export interface Done {
  how: boolean;
  assistant: boolean;
  harnesses: boolean;
  devices: boolean;
  ready: boolean;
}
const HAND: readonly NavStep[] = ["assistant", "harnesses", "devices"];
/** The first step still to do by hand, or Ready when none is left. */
export const firstOpen = (done: Done): NavStep => HAND.find((s) => !done[s]) ?? "ready";
/** Which step of the top bar a screen stands on: the tour's welcome is How it works; the agent mode stands on the first step still to do. */
export function navStepOf(step: OnboardingStep, done: Done): NavStep {
  // The rebuilt guide's own screen too: connecting to another device is no step of setting this one up.
  if (step === "welcome" || step === "how" || step === "join") return "how";
  if (step === "agent") return firstOpen(done);
  // The rebuilt guide's own step: opened here, its Devices.
  if (step === "permissions") return "devices";
  return step;
}
export const navIndex = (s: NavStep): number => STEPS.findIndex((x) => x.id === s);

// ------------------------------------------------------------ the tour's sample workspace

export interface Tour {
  facts: number[];
  dial: string;
  asks: Record<string, "approved" | "denied">;
  /** Beat 2's place: Needs you, or a discussion (`list` on a phone: the list of them). */
  b2: string;
  steered: Record<string, boolean>;
  place: "home" | "project";
  mention: string;
  runsOn: { hive: string; workhorse: string };
  roles: string[];
  plug: string;
  plugDraft: string;
  plugged: string[];
  plugLog: Array<[who: string, text: string]>;
}
export const freshTour = (): Tour => ({
  facts: [],
  dial: "nothing",
  asks: {},
  b2: "needs",
  steered: {},
  place: "home",
  mention: "",
  runsOn: { hive: "claude-code", workhorse: "codex" },
  roles: [],
  plug: "",
  plugDraft: "",
  plugged: [],
  plugLog: [],
});
export const dialLevel = (t: Pick<Tour, "dial">): number => Math.max(0, DIAL.findIndex((d) => d[0] === t.dial));
export const asksNow = (t: Pick<Tour, "dial">) => ASKS.filter((a) => a.lv <= dialLevel(t));
export const pendingAsks = (t: Pick<Tour, "dial" | "asks">) => asksNow(t).filter((a) => !t.asks[a.id]);

export interface Progress {
  v: 1;
  tour: Tour;
  tourDone: boolean;
  nameDone: boolean;
  skipped: Partial<Record<NavStep, boolean>>;
  /** Where the guide opens again after macOS quit Pill to apply a permission (`resumeStep`), and since when. */
  resume?: { step: "permissions"; at: number };
}
export const freshProgress = (): Progress => ({ v: 1, tour: freshTour(), tourDone: false, nameDone: false, skipped: {} });

/** How long a permission asked for may bring the guide back: past it, opening Pill is no part of allowing one. */
export const RESUME_MS = 30 * 60_000;
/** The step the guide opens at again now, by itself: whether or not it was closed on this device before. */
export function resumeStep(p: Pick<Progress, "resume">, now: number): "permissions" | null {
  const r = p.resume;
  return r && now >= r.at && now - r.at < RESUME_MS ? r.step : null;
}

/** A kept tour, field by field: anything of the wrong shape is the fresh tour's, so a hand-edited copy never breaks it. */
function tourOf(got: Partial<Tour>): Tour {
  const t = freshTour();
  const nums = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is number => Number.isInteger(x)) : []);
  const strs = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
  const rec = <T,>(v: unknown, ok: (x: unknown) => boolean): Record<string, T> => {
    if (!v || typeof v !== "object" || Array.isArray(v)) return {};
    return Object.fromEntries(Object.entries(v).filter(([, x]) => ok(x))) as Record<string, T>;
  };
  const str = (v: unknown, fallback: string) => (typeof v === "string" ? v : fallback);
  return {
    facts: nums(got.facts),
    dial: DIAL.some((d) => d[0] === got.dial) ? (got.dial as string) : t.dial,
    asks: rec<"approved" | "denied">(got.asks, (x) => x === "approved" || x === "denied"),
    b2: str(got.b2, t.b2),
    steered: rec<boolean>(got.steered, (x) => x === true),
    place: got.place === "project" ? "project" : "home",
    mention: str(got.mention, ""),
    runsOn: {
      hive: str((got.runsOn as Tour["runsOn"] | undefined)?.hive, t.runsOn.hive),
      workhorse: str((got.runsOn as Tour["runsOn"] | undefined)?.workhorse, t.runsOn.workhorse),
    },
    roles: strs(got.roles),
    plug: "",
    plugDraft: "",
    plugged: strs(got.plugged),
    plugLog: Array.isArray(got.plugLog) ? got.plugLog.filter((m): m is [string, string] => Array.isArray(m) && m.length === 2 && m.every((x) => typeof x === "string")) : [],
  };
}

/** The progress kept on this device, or a fresh one: a broken or older copy is never trusted. */
export function readProgress(raw: string | null): Progress {
  const p = freshProgress();
  try {
    const got = JSON.parse(raw ?? "{}") as Partial<Progress>;
    if (got && got.v === 1) {
      p.tourDone = got.tourDone === true;
      p.nameDone = got.nameDone === true;
      p.skipped = typeof got.skipped === "object" && got.skipped ? { ...got.skipped } : {};
      const back = got.resume as Partial<NonNullable<Progress["resume"]>> | undefined;
      if (back?.step === "permissions" && typeof back.at === "number" && Number.isFinite(back.at)) p.resume = { step: "permissions", at: back.at };
      if (got.tour && typeof got.tour === "object" && !Array.isArray(got.tour)) p.tour = tourOf(got.tour as Partial<Tour>);
    }
  } catch {
    // Unreadable: started fresh.
  }
  return p;
}

// ------------------------------------------------------------ the live checklist

export interface LiveFacts {
  /** The name the prompt asks for, and the one the workspace carries now. */
  wantName: string;
  name: string;
  /** The harnesses added that can run now, by label. */
  ready: string[];
  /** A harness sign-in waits on the person. */
  signInWaiting: boolean;
  /** Harnesses added that cannot run yet: the person signs one in, or picks its provider. */
  unready: number;
  /** The assistant was named already (here, by an agent, in Settings or on another device). */
  named: boolean;
  relayOn: boolean;
  relayReady: boolean;
  /** The devices signed in besides this one, by name. */
  paired: string[];
  /** A device waits on the person's approval. */
  pairWaiting: boolean;
}
export interface CheckRow {
  id: (typeof CHECKS)[number]["id"];
  title: string;
  done: boolean;
  /** What it stands at, in a few words. */
  state: string;
  /** Something only the person can do now. */
  need: "" | "sign-in" | "approve";
}

/** The agent's checklist, read from the workspace's real rows: each row ticks as the agent's commands land. */
export function checklist(f: LiveFacts): CheckRow[] {
  // The name as the prompt sends it (`promptName`: no quotes, the default for none), so a name an agent can only send
  // without its apostrophe still ticks. The default name ticks once the assistant was named, never before the agent ran.
  const want = promptName(f.wantName);
  const named = f.name.trim() === want && (want !== DEFAULT_NAME || f.named);
  return CHECKS.map((c) => {
    if (c.id === "name") return { id: c.id, title: c.t, done: named, state: named ? f.name : "To do", need: "" };
    if (c.id === "harness") {
      const done = f.ready.length > 0;
      const need = !done && (f.signInWaiting || f.unready > 0);
      return { id: c.id, title: c.t, done, state: done ? f.ready.join(", ") : f.signInWaiting ? "Waiting for you to sign in" : f.unready > 0 ? "Added, set up to use it" : "To do", need: need ? "sign-in" : "" };
    }
    if (c.id === "relay") return { id: c.id, title: c.t, done: f.relayReady, state: f.relayReady ? "On" : f.relayOn ? "Connecting" : "To do", need: "" };
    const done = f.paired.length > 0;
    return { id: c.id, title: c.t, done, state: done ? f.paired.join(", ") : f.pairWaiting ? "A device is waiting for you" : "To do", need: f.pairWaiting ? "approve" : "" };
  });
}

/**
 * Whether copying the agent's prompt names the assistant: only when the name it asks for is the one the workspace
 * already carries (a fresh workspace's pre-filled Pill-E, kept). No command in it will rename anything then, so the copy
 * itself is the naming, and "Name the assistant" ticks instead of waiting on a rename that never comes.
 */
export const namedByCopy = (want: string, current: string): boolean => promptName(want) === current.trim();

/** Names joined as a person says them: `A`, `A and B`, `A, B and C`. */
export const and = (names: readonly string[]): string => (names.length <= 1 ? (names[0] ?? "") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`);

// ------------------------------------------------------------ adding a phone

/**
 * The way a phone falls back to when the one picked cannot be made ready here (an address never set, Tailscale not on
 * the hub's computer): pill.link while this hub has its key or has it on, else Local, which is ready as it is. Never a
 * pill.link that cannot be turned on.
 */
export const fallbackWay = (c: { relayKeyed: boolean; relayOn: boolean }): "relay" | "local" => (c.relayKeyed || c.relayOn ? "relay" : "local");

/** The one move a way that cannot pair yet offers: its own switch turned on, or the way it falls back to. */
export type PairMove = "relay-on" | "tailscale-on" | "use-relay" | "use-local";
export function pairMove(via: string, c: { relayKeyed: boolean; relayOn: boolean; tsFound: string; tsOn: boolean }): PairMove {
  if (via === "relay") return "relay-on";
  if (via === "tailscale" && c.tsFound && !c.tsOn) return "tailscale-on";
  return fallbackWay(c) === "relay" ? "use-relay" : "use-local";
}
/** Each move as its button says it (the phone's preview says the same). */
export const PAIR_MOVE: Record<PairMove, string> = { "relay-on": "Turn on pill.link", "tailscale-on": "Turn on Tailscale", "use-relay": "Use pill.link", "use-local": "Use Local" };
