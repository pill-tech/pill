// When the iOS and Android apps ask the store for its own rating sheet (`platform.review`): after the member has answered
// an ask or steered a thread a few times and it went through, with the hub there and well, at most once for a version and
// once in 90 days. Nothing of Pill's is drawn, and nothing is asked first: everyone who gets this far is asked the same way,
// whatever they answered. What is counted stays in this device's storage, and is never sent anywhere.
//
// A leaf: `sync.ts` tells it of each command, and the app hands it the platform (`reviewOn`, main.tsx), so the data layer
// loads none of the platform's.

import type { Status } from "@pill/sync";
import type { PlatformBridge } from "./types";

export const REVIEW_KEY = "pill.review-prompt.v1";
/** How many of the member's own commands the hub must have taken first, over every session. */
export const REVIEW_AFTER = 3;
/** How long after one sheet the next may be asked for. */
export const REVIEW_REST_MS = 90 * 24 * 60 * 60 * 1000;

/** Each settles something the member was waiting on, or turned. */
const DELIGHTS: ReadonlySet<string> = new Set(["ask.answer", "ask.answer_many", "thread.steer"]);

/**
 * Whether the hub took it, and with it an answer or a steer. A batch is taken even where every ask it names was left for
 * the member to answer one by one (`left`), and each of those is sent again as its own answer: one that took an answer to
 * any other counts, as that answer sent alone would, though it only part answered the ask or changed one answered before
 * (`answered` counts neither).
 */
function took(name: string, args: Readonly<Record<string, unknown>>, answer: unknown): boolean {
  const a = answer as { ok?: unknown; output?: { left?: unknown } | null } | null | undefined;
  if (a?.ok !== true) return false;
  if (name !== "ask.answer_many") return true;
  const named = new Set((Array.isArray(args.answers) ? args.answers : []).map((one: { ask?: unknown } | null) => one?.ask));
  return typeof a.output?.left === "number" && named.size > a.output.left;
}

/** What this device keeps of it. */
export interface ReviewState {
  actions: number;
  lastPromptAt: number | null;
  lastPromptVersion: string | null;
}

/** The hub and the app's version, as the command was taken. */
export interface ReviewAt {
  /** The hub this device is paired with, or null. */
  hub: unknown;
  status: Pick<Status, "line" | "ready" | "why"> | null | undefined;
  version: string;
}

type Platform = Pick<PlatformBridge, "kind" | "review">;

let platformNow: () => Platform | null = () => null;
/**
 * The store has it now, or took it since the app was opened. One it did not take is let go of, to be asked again after the
 * next that counts: the app was not in front, say, which the answer does not tell from a build with no store.
 */
let asked = false;

/** Where the platform is read from. Until it is said, nothing is counted or asked. */
export function reviewOn(read: () => Platform | null): void {
  platformNow = read;
}

const FRESH: ReviewState = { actions: 0, lastPromptAt: null, lastPromptVersion: null };

/** What is kept, a value that is not one as none kept; null where storage cannot be read. */
function kept(): ReviewState | null {
  let text: string | null;
  try {
    text = localStorage.getItem(REVIEW_KEY);
  } catch {
    return null;
  }
  try {
    const v = JSON.parse(text ?? "null") as Partial<Record<keyof ReviewState, unknown>> | null;
    return {
      actions: typeof v?.actions === "number" && Number.isSafeInteger(v.actions) && v.actions > 0 ? v.actions : 0,
      lastPromptAt: typeof v?.lastPromptAt === "number" && Number.isFinite(v.lastPromptAt) ? v.lastPromptAt : null,
      lastPromptVersion: typeof v?.lastPromptVersion === "string" ? v.lastPromptVersion : null,
    };
  } catch {
    return { ...FRESH };
  }
}

/** Whether it was kept. */
function keep(state: ReviewState): boolean {
  try {
    localStorage.setItem(REVIEW_KEY, JSON.stringify(state));
    return true;
  } catch {
    return false;
  }
}

/** A phone's app that can ask its store. */
const canAsk = (p: Platform | null): p is Platform & { review: NonNullable<Platform["review"]> } => (p?.kind === "ios" || p?.kind === "android") && typeof p.review?.request === "function";

/** Whether the sheet may be asked for now, by all but what the store has, or took, this session. */
export function reviewDue(state: ReviewState, at: ReviewAt, now: number): boolean {
  const { hub, status, version } = at;
  if (hub === null || hub === undefined || status?.line !== "open" || status.ready !== true || status.why) return false;
  if (state.actions < REVIEW_AFTER || state.lastPromptVersion === version) return false;
  return state.lastPromptAt === null || now - state.lastPromptAt >= REVIEW_REST_MS;
}

/**
 * A command sent with `args`: `answer` says whether the hub took it, and one that did something is counted, and may be
 * followed by the sheet. `at` is read only then. Never throws and never holds the command up; the promise is for the tests.
 */
export async function recordDelightAction(name: string, args: Readonly<Record<string, unknown>>, answer: unknown, at: () => ReviewAt, now: () => number = Date.now): Promise<void> {
  if (!DELIGHTS.has(name)) return;
  try {
    if (!took(name, args, await answer)) return;
    const platform = platformNow();
    if (!canAsk(platform)) return;
    const was = kept();
    if (!was) return;
    const state = { ...was, actions: was.actions + 1 };
    // What cannot be kept would be asked again at every opening: not at all, then.
    if (!keep(state) || asked) return;
    const when = at();
    if (!reviewDue(state, when, now())) return;
    asked = true;
    try {
      asked = (await platform.review.request()) === true;
    } catch {
      asked = false;
    }
    if (!asked) return;
    // Read again: more may have been counted while the store had it.
    keep({ ...(kept() ?? state), lastPromptAt: now(), lastPromptVersion: when.version });
  } catch {
    // Refused, no line, or a platform that failed: the command's own screen says so, and there is no sheet.
  }
}
