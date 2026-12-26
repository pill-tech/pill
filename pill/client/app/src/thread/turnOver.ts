// Which reply the pointer is over or the focus is in, said on the turn itself (`data-over`): its row of actions shows by
// it (design/message-actions.css). A rule that read `.ag:hover>…` would have the browser look through everything in the
// turn, some 1,200 elements of a long one, each time the pointer comes or goes.
//
// The attribute follows `:hover` and `:focus-within`, and a browser moves those with no event a turn hears: the list
// scrolled or grown under a pointer that rests, words redrawn as it leaves, a pressed button taken out of the page. So no
// turn listens for itself. One watch on the document asks every turn drawn (the few near the screen) at whatever could
// have moved either, and never searches the page for them. WebKit moves `:hover` a moment after what is under the pointer
// did, with nothing to say so: after anything but the pointer's own moves the turns are asked once more when it is still.

const OVER = ":is(:hover,:focus-within)";
/** How long after the last change WebKit has moved `:hover` by (its own wait is a tenth of a second or less). */
const SETTLE_MS = 250;

const turns = new Set<HTMLElement>();
const marked = new Set<HTMLElement>();
let frame = 0;
let settle: ReturnType<typeof setTimeout> | undefined;
let sizes: ResizeObserver | undefined;
/** Turns drawn since the last frame, their size watched from the next one (`watchOver`). */
const drawn = new Set<HTMLElement>();
let drawnFrame = 0;
let inside: MutationObserver | undefined;

function read(): void {
  let moved = false;
  for (const el of turns) {
    const on = el.matches(OVER);
    if (on === marked.has(el)) continue;
    moved = true;
    el.toggleAttribute("data-over", on);
    if (on) marked.add(el);
    else marked.delete(el);
  }
  if (moved) watchInside();
}

/** What is drawn or taken away in a turn that is marked: a pressed button gone, with the turn's size as it was. */
function watchInside(): void {
  inside?.disconnect();
  for (const el of marked) inside?.observe(el, { childList: true, subtree: true });
}

/** Asked once before the next frame is drawn, however many ask. */
function soon(): void {
  frame ||= requestAnimationFrame(() => {
    frame = 0;
    read();
  });
}

function changed(): void {
  soon();
  clearTimeout(settle);
  settle = setTimeout(read, SETTLE_MS);
}

/** The pointer or the focus landing: at once, as a press may come before the frame does. */
function landed(): void {
  read();
  soon();
}

const HEARD: readonly (readonly [string, () => void])[] = [
  ["mouseover", landed],
  ["focusin", landed],
  ["mousemove", soon],
  ["mouseout", changed],
  ["focusout", changed],
  ["scroll", changed],
  ["click", changed],
  ["keydown", changed],
];

/** Says `data-over` on a turn from now on. Its `ref`; `leaveOver` once it is no longer drawn. */
export function watchOver(el: HTMLElement): void {
  if (!turns.size) {
    for (const [type, hear] of HEARD) document.addEventListener(type, hear, { capture: true, passive: true });
    if (typeof ResizeObserver !== "undefined") sizes = new ResizeObserver(changed);
    if (typeof MutationObserver !== "undefined") inside = new MutationObserver(changed);
  }
  turns.add(el);
  // Its size from the next frame: a turn can be drawn while the thread is being told of a resize (follow.ts), and one
  // watched in that step, as deep as those being told, has the browser raise a ResizeObserver loop error.
  drawn.add(el);
  drawnFrame ||= requestAnimationFrame(() => {
    drawnFrame = 0;
    for (const n of drawn) sizes?.observe(n);
    drawn.clear();
  });
}

export function leaveOver(el: HTMLElement | undefined): void {
  if (!el || !turns.delete(el)) return;
  drawn.delete(el);
  sizes?.unobserve(el);
  if (marked.delete(el)) watchInside();
  if (turns.size) return changed();
  for (const [type, hear] of HEARD) document.removeEventListener(type, hear, { capture: true });
  sizes?.disconnect();
  inside?.disconnect();
  cancelAnimationFrame(frame);
  cancelAnimationFrame(drawnFrame);
  clearTimeout(settle);
  frame = drawnFrame = 0;
}
