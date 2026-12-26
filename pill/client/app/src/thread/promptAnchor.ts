// Prompt-to-Top (Track #6): a message the reader sends from this thread's composer is put at the top of the thread's
// screen, with room left below it for the reply, and the reply unfolds down into that room while the screen stays
// still. Once the reply fills the screen (no room left), the screen parks where it is: the reply goes on below the fold
// and Jump to latest is offered, never chased line by line.
//
// Pure: what Thread.tsx reads off the page (where the prompt stands, how tall the scroll is) comes in as numbers, and
// what it is to do (how far down the room reaches, where to put the scroll) goes out as numbers. Thread.tsx applies them.
//
//   idle ──send──▶ anchored ──reply fills the screen──▶ parked ──reader at the end / Jump to latest──▶ idle
//                     │  ▲                                  │
//                     │  └──────────── send ◀──────────────┘ (any phase: the new prompt is anchored)
//                     └── reader scrolls away / turn ends ──▶ idle, the room left to ebb (never a jump); a reply past the
//                                                             screen by the first look after the end is parked first
//
// The room is drawn as how far down the scroll may reach (`reach`, in the scroller's own coordinates: an empty box the
// scroller holds, out of the turns' flow, Thread.tsx `.th-reach`), never as a box among the turns: the turns grow into
// it with nothing written, frame by frame, so a streaming reply never moves the screen. The room left below the turns is
// `reach - contentEnd` (`roomFor`), never read: only whether the turns (measured without it) reach past it is.
//
// Taking the room away under a screen standing on it would clamp the scroll (a jump the reader sees), so once let go of
// it ebbs only as the screen leaves it: idle with room left, it never reaches further than the screen's foot, and it
// goes once the turns reach past it or the screen is back at the top.

export type AnchorPhase = "idle" | "anchored" | "parked";

export interface PromptAnchor {
  readonly phase: AnchorPhase;
  /**
   * The prompt held at the top, by the key it is drawn with: its pending id (`pnd*`) until its copy comes, then the
   * copy's (`pickPrompt` carries it over). Null: the newest prompt drawn, whichever it is.
   */
  readonly key: string | null;
  /** How far down the scroll may reach with the room drawn (px, the scroller's coordinates); null: no room. */
  readonly reach: number | null;
  /** A turn was seen running since the send: its end lets go of the anchor. */
  readonly live: boolean;
  /**
   * Its turn just ended, the page not looked at since. A reply that ran past the screen as it ended (its last piece, a
   * row in it pressed open, a slow frame holding both) was never seen to: the first look parks it (`measure`).
   */
  readonly ended?: boolean;
}

export const IDLE: PromptAnchor = Object.freeze({ phase: "idle", key: null, reach: null, live: false });

/** What Thread.tsx reads off the page for one look. */
export interface AnchorMeasure {
  /** The scroller's height (`clientHeight`). */
  view: number;
  /** Where it is scrolled to (`scrollTop`). */
  scrollTop: number;
  /**
   * Where the turns end, the room left out (the scroller's own end padding included): never read from the scroll's
   * height, which holds the room's box too (and in WebKit its height from before the last write, a frame stale).
   */
  height: number;
  /** The held prompt's top, in the scroller's own coordinates (`scrollTop` added); null: not drawn (yet). */
  promptTop: number | null;
  /** How far below the scroller's top the prompt stands once put there (its padding and a breath). */
  topPad: number;
  /** Where the scroll stood, and how tall the scroller was, at the last look (none: no look yet). */
  prevTop?: number | null;
  prevView?: number | null;
  /**
   * A finger gone further than a tap's wobble, or a held button, on the thread (follow.ts `scrolling`): where the scroll
   * goes is the reader's, never put back. A finger only resting there is none: what moves under it is the page's.
   */
  hand?: boolean;
}

/** What a look asks of the page. */
export interface AnchorStep {
  next: PromptAnchor;
  /** Where to put the scroll once the room is drawn as `next.reach` says, or null to leave it. */
  scrollTo: number | null;
  /** Anchored to parked by this look: the reply fills the screen (Jump to latest to be offered). */
  parked: boolean;
}

/** Less than this is no move (px): the scroll is not written for it, nor is the room's reach moved. */
export const SLOP = 1;

/** The prompt's distance under the scroller's top, beyond its own padding (px). */
export const BREATH = 8;

/**
 * Ebbing, the room's reach steps down in whole steps of this many px (`ebbReach`), never with every pixel scrolled: a
 * few writes to the page as the reader reads up, not one a scroll event.
 */
export const EBB_STEP = 128;
/** Ebbing, the reach is kept at least this far past the screen's foot: the end never clamps the scroll to the pixel. */
export const EBB_SLACK = 16;

/** Where an ebbing room reaches with the screen at `scrollTop`: past its foot by the slack, in whole steps, never further. */
export const ebbReach = (reach: number, scrollTop: number, view: number): number =>
  Math.min(reach, Math.ceil((Math.max(0, scrollTop) + Math.max(0, view) + EBB_SLACK) / EBB_STEP) * EBB_STEP);

/** Where the scroll stands with a prompt whose top is at `promptTop` at the top of the screen. */
export const holdFor = (promptTop: number, topPad: number): number => Math.max(0, Math.round(promptTop - topPad));

/** How far down the scroll must reach to stand at `hold`: none at the very top (nothing to push down from there). */
export const reachFor = (hold: number, view: number): number | null => (hold > 0 ? hold + Math.max(0, view) : null);

/**
 * The room below the turns that lets the scroll stand at `hold` (the spec's spacer height): the screen reaches
 * `hold + view` down, the turns `contentEnd`. None when the turns reach that far already (a reply that fills the screen,
 * a prompt taller than the screen), nor at the very top (a thread's first message is at the top already).
 */
export const roomFor = (hold: number, view: number, contentEnd: number): number => {
  const reach = reachFor(hold, view);
  return reach === null ? 0 : Math.max(0, Math.ceil(reach - contentEnd));
};

/** The follow (follow.ts) is not to put the thread at its end: a prompt is held, or its room is still drawn. */
export const holds = (s: PromptAnchor): boolean => s.phase === "anchored" || s.reach !== null;

/**
 * A prompt still held, or parked at once (taller than the screen), whose turn has not been seen to run, nor answered: a
 * message sent now goes in after it, to the turn about to run (the page not told of it yet), and its reply comes in above
 * that message. Held at the top, the newer one would keep that reply off the screen: sent as a steer is (the end), never held.
 */
export const awaits = (s: PromptAnchor, answered: boolean): boolean => s.phase !== "idle" && !s.live && !answered;

/**
 * A message sent from here and not held at the top (one drawn by no bubble: a comment alone, one whose file still uploads;
 * one sent right after another; a steer no turn took, sent again as a message), its turn not seen to run yet: `ag`, the
 * newest reply there was as it went.
 */
export interface SentUnheld {
  readonly ag: string | null;
  /** A steer sent again: the turn the page still showed running as it was refused (`unheldAt`). */
  readonly over?: string | null;
}
/** Whether it still waits for its reply: none newer than the newest there was (`ag`). A message sent meanwhile goes in after it, as `awaits`. */
export const unanswered = (s: SentUnheld | null, ag: string | null): boolean => s !== null && s.ag === ag;
/**
 * The same, as the thread's turn is looked at: running or not (`on`), which (`turn`), and the newest reply now (`ag`). A
 * turn seen to run is its own: told by that from then on. Never the one that had ended as it refused a steer (`over`), the
 * page not told yet, nor that one's reply, however late it is drawn: it waits from where that turn is seen to end.
 */
export const unheldAt = (s: SentUnheld | null, on: boolean, turn: string | null, ag: string | null): SentUnheld | null => {
  if (s === null) return null;
  const over = s.over !== undefined;
  if (on) return over && s.over === turn ? s : null;
  return over ? { ag } : s;
};

/**
 * A message sent from here: anchored on it (a new send while anchored or parked anchors the new one). `running`: a turn
 * runs as it is sent (steered into it), whose end lets go of it as one started by it would.
 */
export function send(s: PromptAnchor, key: string | null, running = false): PromptAnchor {
  return { phase: "anchored", key, reach: s.reach, live: running };
}

/**
 * Let go of. `"ebb"` (the reader scrolled away, or the turn ended): the room stays and ebbs as the screen leaves it,
 * never a jump. `"drop"` (Jump to latest, another thread, a window jumped to, a Send with no bubble of its own): the
 * room goes with it, the caller putting the screen where it goes anyway.
 */
export function release(s: PromptAnchor, how: "ebb" | "drop"): PromptAnchor {
  if (how === "drop" || s.reach === null) return IDLE;
  if (s.phase === "idle") return s;
  return { phase: "idle", key: null, reach: s.reach, live: false };
}

/** The thread's turn running or not: a turn that ran since the send and has ended lets go (the room left to ebb). */
export function live(s: PromptAnchor, on: boolean): PromptAnchor {
  if (s.phase === "idle") return s;
  if (on) return s.live ? s : { ...s, live: true };
  if (!s.live) return s;
  // Parked, the turns hold the screen up themselves: an empty room (reach 0), so the first look after the turn's end
  // can still put back a scroll the screen growing clamped (the Desk's running row laid over the thread as the turn
  // ends: a reply ending less than that past the fold would drop), and lets it go otherwise (`measure`).
  if (s.phase === "parked") return { phase: "idle", key: null, reach: 0, live: false };
  // Held still: the room left to ebb (an empty one at the very top, where there was none), so the follow is held off
  // until the first look has said whether the reply runs past the screen.
  return { phase: "idle", key: null, reach: s.reach ?? 0, live: false, ended: true };
}

const still = (s: PromptAnchor): AnchorStep => ({ next: s, scrollTo: null, parked: false });

/** One look: the room and the scroll for what the page says now. */
export function measure(s: PromptAnchor, m: AnchorMeasure): AnchorStep {
  const view = Math.max(0, m.view);
  if (s.phase === "parked") return still(s.reach === null ? s : { ...s, reach: null });
  if (s.phase === "idle") {
    if (s.reach === null) return still(s);
    // The first look since its turn ended, and the reply runs past the screen: parked where it is, as it would have been
    // a frame before. Let go of with the end still followed, the screen would be flung down to it.
    if (s.ended) {
      if (m.height > Math.max(s.reach, m.scrollTop + view) + SLOP) return { next: IDLE, scrollTo: null, parked: true };
      return measure({ phase: s.phase, key: s.key, reach: s.reach, live: s.live }, m);
    }
    // The scroller grew taller since the last look (a phone's composer closed to one line as the turn ends, a keyboard put
    // away) and the scroll fell to the very end (further than the screen grew where the turns' end shrank with it, the
    // turn's live row gone as it ends): the room, sized for the shorter screen, let the end clamp the scroll. Reached
    // to the taller screen's foot and the scroll put back, before the frame is drawn: nothing moves. Never a scroll up
    // of the reader's or a move of the list's own, however small, which leave the end further down.
    if (!m.hand && m.prevTop != null && m.prevView != null) {
      const grew = view - m.prevView;
      const fell = m.prevTop - m.scrollTop;
      const clamped = m.scrollTop + view >= Math.max(m.height, s.reach) - 2 * SLOP;
      if (grew > SLOP && fell > SLOP && clamped) {
        const reach = Math.max(s.reach, Math.ceil(m.prevTop + view));
        return { next: reach === s.reach ? s : { ...s, reach }, scrollTo: m.prevTop, parked: false };
      }
    }
    // The turns reach past the room: it holds nothing up any more.
    if (m.height > s.reach + SLOP) return still(IDLE);
    // Back at the top (within the slack): none.
    if (m.scrollTop <= EBB_SLACK) return still(IDLE);
    // Ebbing: never further down than a step past the screen's foot, so taking it away clamps nothing.
    const reach = ebbReach(s.reach, m.scrollTop, view);
    return still(reach === s.reach ? s : { ...s, reach });
  }
  // Anchored, its prompt not drawn yet: held as it is until it is.
  if (m.promptTop === null) return still(s);
  const hold = holdFor(m.promptTop, m.topPad);
  const scrollTo = Math.abs(m.scrollTop - hold) > SLOP ? hold : null;
  // The turns reach past the screen standing at `hold`.
  const overflow = m.height > hold + view + SLOP;
  if (overflow) return { next: { phase: "parked", key: s.key, reach: null, live: s.live }, scrollTo, parked: true };
  const reach = reachFor(hold, view);
  const next = reach === s.reach || (reach !== null && s.reach !== null && Math.abs(reach - s.reach) <= SLOP) ? s : { ...s, reach };
  return { next, scrollTo, parked: false };
}

/**
 * Which prompt is held, of the reader's messages drawn (oldest first, by key: the list's own, then those drawn as sent,
 * `pnd*`): the one asked for while it is drawn. Asked for and never found yet (its bubble not drawn yet, `seen` null):
 * none, never an older message. Found once with `seen` messages drawn, then gone with as many or more drawn: its copy
 * came in its place (`pnd3` drawn now by its seq), the newest of the list's own (never another bubble still drawn as
 * sent). Gone with fewer drawn (refused, its bubble taken away): none. Null: none to hold.
 */
export function pickPrompt(keys: readonly string[], want: string | null, seen: number | null = want === null ? 0 : null): string | null {
  if (!keys.length) return null;
  if (want !== null && keys.includes(want)) return want;
  if (seen === null || keys.length < seen) return null;
  for (let i = keys.length - 1; i >= 0; i--) if (pendingN(keys[i]!) === null) return keys[i]!;
  return null;
}

/** The number of a pending bubble's key (`pnd<n>`), or null for any other key. */
export const pendingN = (key: string): number | null => (key.startsWith("pnd") ? Number(key.slice(3)) || null : null);
