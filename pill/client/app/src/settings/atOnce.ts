// A place's At once as Places steps and types it (settings/Places.tsx), and what it shares with the Roles page's stepper
// (kit/AtOnceStepper.tsx): the pure part, so the unit tests read it.

/** The fewest and most threads a place runs at once. */
export const AT_ONCE_MIN = 1;
export const AT_ONCE_MAX = 999;

/** Typed text as an At once that may be kept: a whole number from 1 to 999, else none. */
export function keptNumber(raw: string): number | null {
  const t = raw.trim();
  const v = Number(t);
  return /^\d+$/.test(t) && v >= AT_ONCE_MIN && v <= AT_ONCE_MAX ? v : null;
}

/**
 * How far a press or a step key moves At once: one, or ten with Shift or a Page key; down is negative. Home and End
 * (and any other key) move it nowhere: a person moving the caret never sets a place to 1 or 999.
 */
export function stepOf(reason: string, ev?: { key?: string; shiftKey?: boolean }): number {
  const by = ev?.shiftKey ? 10 : 1;
  if (reason === "increment-press") return by;
  if (reason === "decrement-press") return -by;
  if (reason !== "step-key") return 0;
  if (ev?.key === "ArrowUp") return by;
  if (ev?.key === "ArrowDown") return -by;
  if (ev?.key === "PageUp") return 10;
  if (ev?.key === "PageDown") return -10;
  return 0;
}

/** The kept number moved by a step, held to 1..999. */
export const steppedFrom = (kept: number, step: number): number => Math.min(AT_ONCE_MAX, Math.max(AT_ONCE_MIN, kept + step));

/** How long a press is held before ui-sdk repeats its step (`bindRepeatPresses`' own delay): let go sooner, it is a tap. */
export const HOLD_MS = 400;

/** How far a finger goes, in CSS px, before it is on its way elsewhere and not just unsteady (`bindHold`'s own default). */
const SWIPE_PX = 10;

/**
 * How long after the page heard a finger's last such move a cancel must come for the finger to have rested on the button
 * in between (it drifted, then held), and not been swiping: a cancel heard late mostly follows its swipe sooner than
 * this. Not always: WebKit (iPhone, iPad) stamps a cancel as it hands it to the page, not as the pan took the finger, so
 * a page stuck this long between the last move it heard and the cancel still reads a swipe on the button as a hold.
 */
const REST_MS = 1000;

/** What `StepPress` reads of an event: any DOM event is one. */
export interface PressEvent {
  type: string;
  timeStamp: number;
  pointerId?: number;
  pointerType?: string;
  clientX?: number;
  clientY?: number;
  /** At its `pointerdown`, the − or + pressed. */
  currentTarget?: EventTarget | null;
  view?: Pick<EventTarget, "addEventListener" | "removeEventListener"> | null;
}

/** Where a press's finger went, each time as the finger's own (`timeStamp`), however late the page heard it. */
interface Finger {
  /** Off the button since then; none while on it. Read as ui-sdk reads it, which steps only a press on its button. */
  off?: number;
  /** Its last move `SWIPE_PX` or more from where it went down, and when the page heard that. */
  far?: { at: number; heard: number };
}

/** What a release heard late leaves: a tap's first step, or (`cancelled`) the number from before a swipe or a slide off. */
export interface LateRelease {
  value: number | null;
  cancelled: boolean;
}

/**
 * The press on a stepper's − or + whose steps are landing. ui-sdk repeats a step on a timer from when the page heard the
 * press until it hears the release: on a busy phone the release of a tap, or the cancel of a swipe that scrolls the page,
 * is heard late, and it has stepped again by then (− from 3 to no limit). When the finger really left is the release's own
 * `timeStamp`: under `HOLD_MS` after the press, a tap keeps its first step alone and a swipe keeps nothing. A cancel says
 * it less well: Chrome stamps it when it starts to scroll, which on a busy phone is late too, so the finger's own moves
 * before it are what count. They count for a finger that slid off the button and lifted there too: it keeps nothing, as
 * when ui-sdk hears it in time. (A mouse steps as it goes down, and keeps that step wherever it is let go.)
 */
export class StepPress {
  private open: { down: PressEvent; finger: Finger; before: number | null; first: number | null; kept: boolean } | undefined;
  private readonly fingers = new WeakMap<PressEvent, Finger>();

  /**
   * `missed`: a release heard late that ui-sdk committed nothing for, so `ended` was not asked. It commits only a number
   * other than the one the edit began from: 4 typed over no limit and then stepped down to no limit is none, nor is a
   * step its caller cancelled and made itself. `now`: the clock events are stamped by.
   */
  constructor(
    private readonly missed: (late: LateRelease) => void,
    private readonly now: () => number = () => performance.now(),
  ) {}

  /**
   * − or + went down (their `onPointerDown`). A finger's first step comes only `HOLD_MS` later, so its moves are followed
   * from here: one that has swiped by then may not move again before its cancel.
   */
  pressed(down: PressEvent): void {
    this.follow(down);
  }

  /** Follows the press that began at `down` until its pointer is let go, once however often it is asked. */
  private follow(down: PressEvent): Finger {
    const followed = this.fingers.get(down);
    if (followed) return followed;
    const finger: Finger = {};
    this.fingers.set(down, finger);
    const box = (down.currentTarget as Element | null | undefined)?.getBoundingClientRect?.();
    // On the window, so after ui-sdk's own listeners, which are on the document, and any commit they make.
    const view = down.view;
    const heard = (e: Event) => {
      const { type, pointerId, clientX, clientY, timeStamp } = e as PointerEvent;
      if (pointerId !== down.pointerId) return;
      if (type === "pointermove") {
        const on = !box || (clientX >= box.left && clientX <= box.right && clientY >= box.top && clientY <= box.bottom);
        finger.off = on ? undefined : (finger.off ?? timeStamp);
        if (Math.hypot(clientX - (down.clientX ?? 0), clientY - (down.clientY ?? 0)) >= SWIPE_PX) finger.far = { at: timeStamp, heard: this.now() };
        return;
      }
      for (const t of ["pointermove", "pointerup", "pointercancel"]) view?.removeEventListener(t, heard);
      // A second finger on − or + is followed too, though ui-sdk steps nothing for it: its release ends only its own press.
      const late = this.open?.down === down ? this.ended(e) : undefined;
      if (late) this.missed(late);
    };
    for (const t of ["pointermove", "pointerup", "pointercancel"]) view?.addEventListener(t, heard);
    return finger;
  }

  /**
   * A step landed: whether it was its press's first, from `before` to `first`. Only a step at `pointerdown` can be
   * repeated: a tap heard in time steps on its `pointerup`, a click with no pointer on its `click`. `kept`: the caller
   * has kept this step already (it cancelled ui-sdk's, which then never repeats), so only a swipe changes it.
   */
  stepped(event: PressEvent | undefined, before: number | null, first: number | null, kept = false): boolean {
    if (event?.type !== "pointerdown" || this.open?.down === event) return false;
    this.open = { down: event, finger: this.follow(event), before, first, kept };
    return true;
  }

  /**
   * The press ended in `event`, as ui-sdk commits it: what to keep instead of the committed number, or nothing when that
   * number stands (a real hold; a blur or Escape, which ui-sdk commits as the press's `pointerdown`). A commit of
   * something else (typing, a key) leaves the press as it is.
   */
  ended(event: PressEvent | undefined): LateRelease | undefined {
    const press = this.open;
    if (!press || !event?.type.startsWith("pointer")) return undefined;
    this.open = undefined;
    const { off, far } = press.finger;
    const lifted = event.type === "pointerup";
    const cancelled = event.type === "pointercancel" || (lifted && off !== undefined && press.down.pointerType !== "mouse");
    const rested = far !== undefined && event.timeStamp - far.heard >= REST_MS;
    const left = (cancelled ? (off ?? (rested ? undefined : far?.at)) : undefined) ?? event.timeStamp;
    if (left - press.down.timeStamp >= HOLD_MS) return undefined;
    if (cancelled) return { value: press.before, cancelled: true };
    return lifted && !press.kept ? { value: press.first, cancelled: false } : undefined;
  }

  /** The field was put back under the press (its number set elsewhere, or a save refused): a later step starts it anew. */
  dropped(): void {
    this.open = undefined;
  }
}

/**
 * The values a stepper told its caller and the caller has not shown back yet (kit/AtOnceStepper.tsx), oldest first: the
 * pure part, so a model test drives the same code the field runs. A caller that saves to the hub (the Roles page)
 * shows the hub's value, which comes back a moment after each save. A change in that moment (+ from no limit and −
 * at once, a typed 3 and then a typed 0) is a change from what was told last, not from the value the caller still
 * shows. And a value told coming back, in the order told, is no news to the field, which stays as it is, a press under
 * way included: reset to it (or to no limit, from a clear told just before), the press would end on the value it
 * started from, or on − turned off, and save nothing. Any other value is the caller's (set elsewhere), and shown.
 */
export class AtOnceEcho {
  private told: Array<{ v: number | null }> = [];
  /**
   * The caller's value as matched against `told`: the last one this field has taken in, so a value is never matched
   * twice (once by an answer, and again, against a later told of the same number, when it is taken in). An answer
   * clears on it, which is only the answer's own save when the caller draws each save ahead (the Roles page:
   * `role.update` in `sync/src/predict.ts`). A caller that shows the hub's value alone may still hold an older one
   * that happens to be equal: − then + from 3 leaves it at 3 when the + is answered, so that answer clears the −
   * before its 2 comes back.
   */
  private heardValue: number | null;

  /** `value`: the caller's value as it stands now; `show`: what the field shows. */
  constructor(
    private readonly value: () => number | null,
    private readonly show: (v: number | null) => void,
  ) {
    this.heardValue = value();
  }

  /** The values told and not yet shown back, oldest first. */
  get pending(): readonly (number | null)[] {
    return this.told.map((t) => t.v);
  }

  /** The caller's value as it came in (`createEffect` on it). */
  heard(v: number | null): void {
    // The same value again is no news: the hub's row for a save sync drew at once comes back as a new row with the
    // value already taken in, and this runs again for it. Matched again, it would take a later told of the same
    // number (+ − + from 2: the hub's 2 taking the last 3), and the next value would reset the field.
    if (v === this.heardValue) return;
    this.heardValue = v;
    // The oldest told that it matches: the hub takes saves and sends their values back in order, so + − + from 2
    // ([3, 2, 3]) answers 3, then 2, then 3. Matched from the newest, the first 3 would take the last, and the 2
    // after it would read as a change made elsewhere and reset the field.
    const at = this.told.findIndex((t) => t.v === v);
    if (at >= 0) {
      this.told = this.told.slice(at + 1);
      return;
    }
    this.told = [];
    this.show(v);
  }

  /** Tells the caller `next` (`onChange`), unless it is what was told last, or the caller's value with nothing told. */
  tell(next: number | null, onChange: (next: number | null) => unknown): void {
    // Against the value as it is set, not as a step would clamp it: from 1500, a typed 999 is a change.
    if (next === (this.told.length ? this.told[this.told.length - 1]!.v : this.value())) return;
    const mine = { v: next };
    this.told.push(mine);
    const refused = () => {
      if (!this.told.includes(mine)) return;
      this.told = [];
      this.show(this.value());
    };
    void Promise.resolve(onChange(next)).then((taken) => {
      // Refused: the caller's value is shown again. Taken, with the field's last value taken in equal to it: nothing
      // more to wait for, from it or before it. So when the hub merges several saves into one value, which matches only
      // the oldest of them, the newest one's answer clears the rest. That holds because the Roles page draws each save
      // at once (`sync/src/predict.ts`), so its value is in by its answer; equal values alone don't make it this save's
      // (a caller that doesn't draw ahead may hold an older equal one, `heardValue`).
      if (taken === false) return refused();
      const at = this.told.indexOf(mine);
      if (at >= 0 && this.heardValue === next) this.told = this.told.slice(at + 1);
    }, refused);
  }
}

/**
 * What a place's At once makes of the place as it stands (`PlaceAtOnceSends.seen`):
 * - `ahead`: its own number out, drawn ahead by sync or back before the hub answered or before the row holds that write;
 *   not its echo yet, and a step held behind it waits on.
 * - `same`: only the revision moved (another write to the place, or a draw-ahead dropped as the copy caught up).
 * - `echo`: its own number's echo, seen once; `send` is the step held behind it, to go now against the row it brought.
 * - `elsewhere`: At once set elsewhere; `dropped` when a step held behind the send out is dropped with it.
 */
export type PlaceAtOnceSeen = { kind: "ahead" } | { kind: "same" } | { kind: "echo"; send?: number } | { kind: "elsewhere"; dropped: boolean };

/**
 * The numbers a place's At once (settings/Places.tsx, `AtOnceRow`) has out to the hub: the pure part, so the unit tests
 * drive the same code the row runs. One `place.update` is out at a time; a number stepped to while it is out is held
 * (the latest only) and goes once that one's echo is in, against the row it brought. Sync draws a `place.update` ahead
 * at once (`sync/src/predict.ts`), at the row's old revision, so its own number shown before the row reaches the
 * revision the hub applied it at (its answer's) is never its echo.
 */
export class PlaceAtOnceSends {
  /** The last number sent from here, whose own echo is no conflict. */
  private sent: number | undefined;
  /** The revision the hub applied `sent` at, once answered: its echo is the place's row at or past it. */
  private sentAt: number | undefined;
  /** Each send's own mark: an answer of a send already given up (its number moved elsewhere) changes nothing. */
  private mark: object | undefined;
  /** A number stepped to while `sent` is not back yet: the latest. */
  private held: number | undefined;
  /** At once as last seen: only a change of it, or its own echo, is news. */
  private lastCap: number;

  /** `cap`: the place's At once as the row is drawn. */
  constructor(cap: number) {
    this.lastCap = cap;
  }

  /** The number the row means now: held, else sent, else the place's (`cap`). */
  meant(cap: number): number {
    return this.held ?? this.sent ?? cap;
  }

  /** A send out and not yet seen back; and the step held behind it. */
  get out(): { sent: number | undefined; held: number | undefined } {
    return { sent: this.sent, held: this.held };
  }

  /** Sends `v`: its mark, to hand `answered`, or none when one is out already and `v` is held behind it instead. */
  send(v: number): object | undefined {
    if (this.sent !== undefined) {
      this.held = v;
      return undefined;
    }
    this.sent = v;
    this.sentAt = undefined;
    return (this.mark = {});
  }

  /**
   * The hub's answer to the send `mark` stands for: `stale` when that send was given up (its number moved elsewhere);
   * `refused` drops it and any step held behind it (the row shows the place's own again); `answered` notes the
   * revision it was applied at, so its echo may be in already (`seen` the place as it stands then).
   */
  answered(mark: object, ok: boolean, rev: number | undefined): "stale" | "refused" | "answered" {
    if (mark !== this.mark) return "stale";
    if (!ok) {
      this.sent = this.sentAt = this.mark = this.held = undefined;
      return "refused";
    }
    this.sentAt = rev;
    return "answered";
  }

  /** At once as the place stands (`c`, at revision `r`): seen on each change of either, and once the send out answers. */
  seen(c: number, r: number): PlaceAtOnceSeen {
    const moved = c !== this.lastCap;
    this.lastCap = c;
    const mine = this.sent !== undefined && c === this.sent;
    if (mine && (this.sentAt === undefined || r < this.sentAt)) return { kind: "ahead" };
    if (!mine && !moved) return { kind: "same" };
    // Its own echo is seen once: after it, that number set elsewhere again is a change like any other. It is dropped at
    // the first change of any number: the sync hands on only a row's latest value per batch, so an echo folded into a
    // later change never comes on its own.
    const next = this.held;
    this.sent = this.sentAt = this.mark = this.held = undefined;
    if (!mine) return { kind: "elsewhere", dropped: next !== undefined };
    return next !== undefined && next !== c ? { kind: "echo", send: next } : { kind: "echo" };
  }
}
