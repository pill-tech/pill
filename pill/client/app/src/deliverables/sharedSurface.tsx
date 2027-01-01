// One Deliverable Surface shared by the hosts a file moves between without closing (DELIVERABLES_UNIFIED_SPEC 2.2,
// 2.3): beside its thread (the Side Panel) and Expanded at `#/deliverable/<id>`. The surface is mounted once, here in
// the app, and handed to whichever host holds it: the host draws an empty slot and the surface's own node is moved into
// it. Panel to Expanded and back changes the address (Back still returns to the thread) but never the surface: the same
// `section.dlv`, the same adapter, so the sheet in view, the scroll, the zoom, the selection, a draft and open Notes
// are all as they were.
//
// The file is let go only when no host holds it any more, a moment after the last one let go (the next screen's host
// takes it in that moment), or when a host shows another file. Its close steps run where they always did: the host's
// own Close, a second file replacing the first (`openBeside`), and the surface's own moves. Its close steps and its save
// state (`closeCheck`, `saveCheck`) are handed to whichever host holds it, and taken back from one that lets it go.

import { Show, createMemo, createSignal, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { DeliverableView, targetKey, type DeliverableLoaded, type DeliverableTarget, type DeliverableViewProps, type DlvViewPhase } from "./DeliverableView";
import type { DeliverableSaveCheck } from "./DeliverableSurface";
import { ORIGIN_TTL_MS, collapseGhost, differs, expandFrom, peekOriginElement, shrinkTarget, takeOriginEntry, type Rect } from "../shell/spatialTransition";
import { morphing } from "../shell/morph";
import { justLanded } from "../shell/behind";
import { beforeLeave, phone, type Place } from "../route";
import { besideOf, sameTarget, type Beside } from "../thread/besideStore";
import "./sharedSurface.css";
import { HOST_SLOT, SHARED_BOX } from "./sharedNames";
import { noteSurfaceReparented } from "./surfaceMoves";

type Check = (() => Promise<boolean>) | null;
type SaveCheck = DeliverableSaveCheck | null;

/** A host's props: the surface's, and whether the host still holds its file (false: it is closing it). */
export type SharedSurfaceProps = DeliverableViewProps & { held?: boolean };

interface Claim {
  id: number;
  slot: HTMLElement;
  props: () => SharedSurfaceProps;
}

/** How long the surface waits, parked, for the next screen's host before it is let go. */
export const HANDOFF_MS = 400;

let nextId = 0;
const [claims, setClaims] = createSignal<readonly Claim[]>([], { ownedWrite: true });
/** The host the surface reads its props from: the newest claim, or the last one while it waits for the next host. */
const [current, setCurrent] = createSignal<{ id: number; props: () => DeliverableViewProps } | null>(null, { ownedWrite: true });
const [mount, setMount] = createSignal(0, { ownedWrite: true });
/** The surface's own node (moved between slots) and where it waits between hosts. */
let box: HTMLDivElement | undefined;
let park: HTMLDivElement | undefined;
/** The surface's close steps, handed on to whichever host holds it. */
let check: Check = null;
/** The surface's save state (`saveCheck`), handed on as its close steps are (Review 1 Minor 4, `#25660`). */
let save: SaveCheck = null;
/** What the surface last said it shows, said again to a host that takes it already read. */
let loaded: { key: string; value: DeliverableLoaded } | null = null;
/** Where the surface last said it is (`onPhase`), said again at once to a host that takes the same file. */
let phaseState: { key: string; value: DlvViewPhase } | null = null;
let letGo: ReturnType<typeof setTimeout> | undefined;
/** Where the surface stood as it was parked (Wave N9b): the next host grows it from there, within `ORIGIN_TTL_MS`. */
let parkedAt: { rect: Rect; at: number } | null = null;
/**
 * The card (or chip) the file shown now was opened from, held weakly, with the file it opened (its `targetKey`): its
 * silhouette shrinks back onto it as that file closes. The surface's own, never the page's: an Overlay opened over it
 * keeps its own, and another file shown here (a host's next file, one swapped in place) takes its own card or none,
 * never this one (Wave N9b follow-up).
 */
let opener: { key: string; ref: WeakRef<Element> } | null = null;
/** The claim and file the surface last followed: the same claim showing another file is a swap in place. */
let followed: { id: number; key: string | null } | null = null;
const clock = () => (typeof performance !== "undefined" ? performance.now() : Date.now());

/** The surface's own box (its slot and box draw none of their own), where it stands now. */
function surfaceRect(): Rect | null {
  const r = box?.firstElementChild?.getBoundingClientRect();
  return r && r.width > 0 && r.height > 0 ? { top: r.top, left: r.left, width: r.width, height: r.height } : null;
}

/**
 * The surface, just handed to its next host, shown moving there from `from` (Wave N9b): it grows out of a smaller box
 * (a card, the Side Panel going Full screen), and a larger one it leaves (Full screen back to the Side Panel) shrinks
 * onto it as a silhouette. Read on the next frame, laid out in its new host; the move itself is never held, and nothing
 * on the surface is scaled or left on it.
 */
function spatialFrom(from: Rect | null, slot: HTMLElement): void {
  // Carried there already, by the view transition (`shell/morph.ts`) or by a finger: one move is shown once.
  if (!from || morphing() || justLanded() || typeof requestAnimationFrame !== "function") return;
  requestAnimationFrame(() => {
    if (box?.parentElement !== slot) return;
    // The host's own box (the Side Panel, Full screen's pane): the slot and the surface's box draw none, and the file
    // inside may still be drawing its first frame (a loading state far smaller than where it will stand).
    const host = hostOf(slot);
    if (!host) return;
    const r = host.getBoundingClientRect();
    const to: Rect = { top: r.top, left: r.left, width: r.width, height: r.height };
    if (!(to.width > 0 && to.height > 0) || !differs(from, to)) return;
    if (from.width * from.height > to.width * to.height * 1.2) collapseGhost(from, to);
    else expandFrom(host, from, { defer: false });
  });
}

/** The nearest element around `slot` that draws a box of its own (`display: contents` draws none). */
function hostOf(slot: HTMLElement): HTMLElement | null {
  for (let el: HTMLElement | null = slot; el; el = el.parentElement) {
    if (el === document.body) return null;
    if (getComputedStyle(el).display !== "contents" && el.getClientRects().length > 0) return el;
  }
  return null;
}

/** Scrolled elements, each with where it was scrolled to. */
type Scrolls = [HTMLElement, number, number][];
/**
 * The surface's scroll offsets as it was parked, read before anything there could clamp them: the next host is handed
 * these, never what the park's own size (or the next placement, laid out while still parked) left of them (`#29444`).
 */
let parkedScrolls: Scrolls | null = null;
/** The frame a move's offsets are put back in once laid out again: a newer move's replaces it. */
let restoring: number | undefined;
/**
 * A scroller its host had too little room for (Expanded's 151 in a Panel whose bottom is 131): where it was asked to
 * go, and where it was clamped to. Not scrolled since, a host with the room puts it back where it was asked to go; once
 * the person scrolls it, where they scrolled wins.
 */
const clamped = new WeakMap<HTMLElement, { top: number; left: number; clampedTop: number; clampedLeft: number }>();

/** A long document's part (`adapters.css`): off the screen the browser skips it, neither styled nor laid out. */
const PART = ".dla-md-body[data-long]>.dla-md-part";
/** All but what stands in such a part. */
const OUT_OF_PARTS = `*:not(${PART}, ${PART} *)`;
/** What was scrolled in a long document's parts (a wide table, sideways), by its document: gone with it. */
const scrolledIn = new WeakMap<Element, Set<HTMLElement>>();

/** A scroll anywhere in the surface: one in a long document's part is kept, for `scrolls` to ask no other there. */
function onScrolled(e: Event): void {
  const el = e.target;
  if (!(el instanceof HTMLElement)) return;
  const doc = el.closest(PART)?.parentElement;
  if (!doc) return;
  const seen = scrolledIn.get(doc);
  if (seen) seen.add(el);
  else scrolledIn.set(doc, new Set([el]));
}

/**
 * Every element under `root` scrolled away from its start, and where to (where it was asked to go, if only clamped).
 * In a long document's parts only what was scrolled is asked: to be asked where it is scrolled to, an element in a part
 * the browser skips is styled and laid out first, and so was every one of them (a table of 6 MB held the page for
 * minutes as it was closed, or went Full screen).
 */
function scrolls(root: HTMLElement): Scrolls {
  const out: Scrolls = [];
  const all = [...root.querySelectorAll<HTMLElement>(OUT_OF_PARTS)];
  for (const el of all.slice()) for (const at of scrolledIn.get(el) ?? []) if (el.contains(at)) all.push(at);
  for (const el of all) {
    const c = clamped.get(el);
    if (c && Math.abs(el.scrollTop - c.clampedTop) <= 1 && Math.abs(el.scrollLeft - c.clampedLeft) <= 1) out.push([el, c.top, c.left]);
    else {
      if (c) clamped.delete(el);
      if (el.scrollTop || el.scrollLeft) out.push([el, el.scrollTop, el.scrollLeft]);
    }
  }
  return out;
}

/**
 * Moves the surface's node into `to`, its state kept: `moveBefore` where the browser has it (a frame is not reloaded,
 * focus stays), else a plain move, counted (`surfaceMoves.ts`) so a live frame in it is drawn afresh; the scroll offsets (`kept`, read before the move's host changed anything; else read
 * now) are put back either way, now and once laid out again.
 */
function moveInto(to: HTMLElement, kept?: Scrolls): void {
  if (!box || box.parentElement === to) return;
  const keep = kept ?? scrolls(box);
  const move = (to as HTMLElement & { moveBefore?: (n: Node, ref: Node | null) => void }).moveBefore;
  const node = box;
  // Counted as it goes: the live views in it are drawn afresh on the screen's next turn, before the frames it reloads
  // say anything (their leaving is never taken for a page sent elsewhere).
  const plain = () => {
    noteSurfaceReparented();
    to.appendChild(node);
  };
  try {
    if (typeof move === "function" && box.isConnected && to.isConnected) move.call(to, box, null);
    else plain();
  } catch {
    plain();
  }
  const restore = () => {
    for (const [el, top, left] of keep) {
      if (!el.isConnected) continue;
      el.scrollTop = top;
      el.scrollLeft = left;
      if (Math.abs(el.scrollTop - top) > 1 || Math.abs(el.scrollLeft - left) > 1) clamped.set(el, { top, left, clampedTop: el.scrollTop, clampedLeft: el.scrollLeft });
      else clamped.delete(el);
    }
  };
  // An earlier move's frame would put back its own offsets over these.
  if (restoring !== undefined && typeof cancelAnimationFrame === "function") cancelAnimationFrame(restoring);
  restoring = undefined;
  restore();
  if (typeof requestAnimationFrame === "function")
    restoring = requestAnimationFrame(() => {
      restoring = undefined;
      restore();
    });
}

/**
 * Parks the surface, at the size it had, until the next host takes it. Measured on the surface itself: its slot and
 * box are `display: contents`, with no box of their own (0 by 0). Its offsets are read first, for the next host.
 */
function toPark(): void {
  if (!park) return;
  const r = box?.firstElementChild?.getBoundingClientRect();
  if (r && r.width > 0 && r.height > 0) Object.assign(park.style, { width: `${Math.round(r.width)}px`, height: `${Math.round(r.height)}px` });
  // Where it stood in the host it leaves (not the park's own place): the next host's move starts there.
  if (r && r.width > 0 && r.height > 0 && box?.parentElement !== park) parkedAt = { rect: { top: r.top, left: r.left, width: r.width, height: r.height }, at: clock() };
  parkedScrolls = box ? scrolls(box) : null;
  moveInto(park, parkedScrolls ?? undefined);
}

/** A host's props as they are now, each read once (one its host can no longer read is left out). */
function freeze(props: () => SharedSurfaceProps): SharedSurfaceProps {
  return untrack(() => {
    const live = props();
    const out: Record<string, unknown> = {};
    for (const k of Object.keys(live)) {
      try {
        out[k] = (live as unknown as Record<string, unknown>)[k];
      } catch {
        /* gone with its host */
      }
    }
    return out as unknown as SharedSurfaceProps;
  });
}

const keyOf = (c: { props: () => DeliverableViewProps } | null) => (c ? targetKey(c.props().target) : null);

/**
 * The file `k` is shown now, `taken` the origin it was opened from (if any): its card is its opener; with none, the
 * opener stands only for the same file (the Side Panel going Expanded), and is forgotten for another.
 */
function openedFrom(k: string | null, taken: { el: Element | null } | null): void {
  if (taken) opener = taken.el && k !== null && typeof WeakRef !== "undefined" ? { key: k, ref: new WeakRef(taken.el) } : null;
  else if (opener && opener.key !== k) opener = null;
}

/**
 * The file the surface shows, followed (by the host's memo, as it reads it): a claim whose file changed in place (a
 * second file opened in the first's place, its host the same) notes the card it was opened from, so the file swapped
 * in shrinks back onto its own card as it closes, or onto none, never the first file's. Peeked, never taken: a host
 * mounted afresh for that file (the thread's keyed Side Panel) still takes the origin and grows the file out of its
 * card, and a memo read twice notes the same card twice.
 */
function follow(c: { id: number; props: () => DeliverableViewProps } | null): string | null {
  const k = c ? keyOf(c) : null;
  if (c && followed && followed.id === c.id && followed.key !== k) {
    untrack(() => {
      const el = peekOriginElement();
      openedFrom(k, el ? { el } : null);
    });
  }
  followed = c ? { id: c.id, key: k } : null;
  return k;
}

/** Hands the surface to claim `c`: its slot, its close steps, and what was last read when it is the same file. */
function hand(c: Claim): void {
  // The offsets first: the new host's placement, laid out while the surface is still parked (or in the last slot), may
  // clamp them (a shorter bar, a grid that grew), and that clamp is never carried into the new slot (`#29444`).
  const kept = box && box.parentElement === park && parkedScrolls ? parkedScrolls : box ? scrolls(box) : [];
  parkedScrolls = null;
  // Where it comes from (Wave N9b): a card it was opened from, else the host it was parked from a moment ago, else the
  // slot it stands in now. Read before it moves.
  const parked = parkedAt && clock() - parkedAt.at <= ORIGIN_TTL_MS ? parkedAt.rect : null;
  parkedAt = null;
  const taken = takeOriginEntry();
  const from = taken?.rect ?? (box && box.parentElement === park ? parked : surfaceRect());
  const k = untrack(() => keyOf(c));
  openedFrom(k, taken);
  followed = { id: c.id, key: k };
  setCurrent({ id: c.id, props: c.props });
  moveInto(c.slot, kept);
  untrack(() => c.props().closeCheck?.(check));
  untrack(() => c.props().saveCheck?.(save));
  const l = loaded;
  if (l && l.key === k) queueMicrotask(() => untrack(() => c.props().onLoaded?.(l.value)));
  // At once, not on a microtask: the file moved from the Side Panel to Expanded is already drawn there, so the page's
  // edge (`dlvEdgeRoot.ts`) is right on its first frame; another file starts opening.
  const ph = phaseState && phaseState.key === k ? phaseState.value : "opening";
  untrack(() => c.props().onPhase?.(ph));
  spatialFrom(from, c.slot);
}

function claim(slot: HTMLElement, props: () => SharedSurfaceProps): Claim {
  if (letGo !== undefined) clearTimeout(letGo);
  letGo = undefined;
  const c: Claim = { id: ++nextId, slot, props };
  setClaims((all) => [...all, c]);
  hand(c);
  return c;
}

function release(c: Claim): void {
  const rest = untrack(claims).filter((x) => x !== c);
  setClaims(rest);
  untrack(() => c.props().closeCheck?.(null));
  untrack(() => c.props().saveCheck?.(null));
  if (untrack(current)?.id !== c.id) return;
  const next = rest.at(-1);
  if (next) return hand(next);
  // No host holds it. A host that closed its file (its own Close, Escape, the lineage) lets it go at once: nothing is
  // parked with props its host can no longer give (a target read from a file that is gone).
  const frozen = freeze(c.props);
  if (frozen.held === false || !frozen.target) {
    // Closed: a silhouette of it shrinks back onto the card it was opened from (when still on screen) as it goes at once.
    // That card is this file's alone, and forgotten with it.
    const shut = frozen.target ? targetKey(frozen.target) : followed?.key ?? null;
    const o = opener;
    opener = null;
    collapseGhost(surfaceRect(), shrinkTarget(o && o.key === shut ? o.ref.deref() : null));
    toPark();
    parkedAt = null;
    followed = null;
    setCurrent(null);
    loaded = null;
    phaseState = null;
    // Let go: no offsets of a file that is gone are kept (nor its scrollers with them).
    parkedScrolls = null;
    return;
  }
  // Else parked, with what it was given frozen (the host's own reads are going), until the next screen's host takes
  // it, or it is let go.
  setCurrent({ id: c.id, props: () => frozen });
  toPark();
  letGo = setTimeout(() => {
    letGo = undefined;
    if (untrack(claims).length === 0) {
      setCurrent(null);
      loaded = null;
      phaseState = null;
      parkedScrolls = null;
      // No host took it back: its card is no next file's.
      opener = null;
      followed = null;
    }
  }, HANDOFF_MS);
}

/** What `surfaceStays` reads of the app: the window, the file shown and what each thread has beside it. */
export interface StayContext {
  phone: boolean;
  target: DeliverableTarget | null;
  besideOf: (thread: string) => Beside | null;
}

/**
 * Whether a move from `from` to `next` keeps the shared surface mounted as it is (its unsaved edits with it), so its
 * leave guard asks nothing: the same Expanded file, the same pinned View, the same thread (its Side Panel stays), or a
 * handoff between Expanded and the Side Panel of the thread holding the same file, on a desktop or an iPad. In every
 * browser: where a move re-inserts the node (WebKit, no `moveBefore`) only frames reload, and no editor keeps unsaved
 * edits in one (they are held by its own mount). The move also drops the focus with no `blur` there, so an editor whose
 * open box stages its words on `blur` says them as unsaved while they wait (`openDraft`) and stages them as it is saved
 * or closed, focus or none (the PDF's `setDraft`). An editor drawn in a frame would have to be asked about there first.
 */
export function surfaceStays(next: Place, from: Place, at: StayContext): boolean {
  const a = from.screen;
  const b = next.screen;
  if (a.kind === "deliverable" && b.kind === "deliverable") return a.id === b.id && !!a.page === !!b.page;
  if (a.kind === "view" && b.kind === "view") return a.slug === b.slug && from.project === next.project;
  if (a.kind === "thread" && b.kind === "thread") return a.id === b.id;
  if (at.phone || !at.target) return false;
  if (a.kind === "deliverable" && b.kind === "thread") return sameTarget(at.besideOf(b.id)?.target, at.target);
  if (a.kind === "thread" && b.kind === "deliverable") return sameTarget(at.target, b.page ? { kind: "page", page: b.id } : { kind: "deliverable", id: b.id });
  return false;
}

/**
 * The shared surface's one leave guard (`beforeLeave`), for every host that holds it (Expanded, a pinned View, a
 * thread's Side Panel): clean, held by none, or a move that keeps it mounted (`surfaceStays`) goes on at once; any
 * other exit runs its close steps first (unsaved edits asked about), and a no keeps the screen.
 */
function surfaceLeaves(next: Place, from: Place): boolean | Promise<boolean> {
  if (untrack(claims).length === 0 || !save || !check || save() === null) return true;
  const target = untrack(() => current()?.props().target ?? null);
  if (surfaceStays(next, from, { phone: untrack(phone), target, besideOf: (t) => untrack(() => besideOf(t)) })) return true;
  return check();
}

/** Mounts the shared file again: a move in place that ran its close steps (Back from Compare), never Expand and back. */
export function remountSurface(): void {
  loaded = null;
  phaseState = null;
  parkedScrolls = null;
  setMount((n) => n + 1);
}

/** The one shared surface, mounted once by the app: parked, out of sight, while no host holds it. */
export function SharedSurfaceHost(): JSX.Element {
  /** What the host holding it gives, or what was last given while the surface is going (never read from nothing). */
  let last: DeliverableViewProps | null = null;
  const p = (): DeliverableViewProps => {
    const c = current();
    if (c) last = c.props();
    return last!;
  };
  const key = createMemo(() => {
    const c = current();
    const k = follow(c);
    return c ? `${k}#${mount()}` : null;
  });
  // Leaving the screen that holds the surface over unsaved edits asks first, whichever host holds it.
  onSettled(() => beforeLeave(surfaceLeaves));
  // A page opened at a file's own address may claim the surface before this is in (it comes after the first screen,
  // App.tsx): with no node to move then, the claim waited. Taken now, or the file would stay parked, out of sight.
  onSettled(() => {
    const waiting = untrack(claims).at(-1);
    if (waiting) moveInto(waiting.slot);
  });
  return (
    <div class="dlv-park" aria-hidden="true" inert ref={(el: HTMLDivElement) => (park = el)}>
      <div class={SHARED_BOX} ref={(el: HTMLDivElement) => {
        box = el;
        // A scroll does not bubble: heard on its way down.
        el.addEventListener("scroll", onScrolled, { capture: true, passive: true });
      }}>
        <Show when={key()} keyed>
          {(k) => (
            <DeliverableView
              target={p().target}
              placement={p().placement}
              onPlacementChange={p().onPlacementChange}
              pin={p().pin}
              rev={p().rev}
              refreshKey={p().refreshKey}
              onPickRevision={p().onPickRevision}
              onLoaded={(l) => {
                loaded = { key: k.slice(0, k.lastIndexOf("#")), value: l };
                p().onLoaded?.(l);
              }}
              onPhase={(ph) => {
                phaseState = { key: k.slice(0, k.lastIndexOf("#")), value: ph };
                // Parked with no host, it says it to none: the last host's page is gone, its signals with it.
                if (untrack(claims).length > 0) untrack(() => p().onPhase?.(ph));
              }}
              fallback={p().fallback}
              onClose={p().onClose}
              closeKeeps={p().closeKeeps}
              nameHint={p().nameHint}
              context={p().context}
              closeLabel={p().closeLabel}
              besideLabel={p().besideLabel}
              pinned={p().pinned}
              delivered={p().delivered}
              standalone={p().standalone}
              onStartThread={p().onStartThread}
              foot={p().foot}
              cue={p().cue}
              onOpenInFiles={p().onOpenInFiles}
              onCopyPath={p().onCopyPath}
              onCopyLink={p().onCopyLink}
              canShowBeside={p().canShowBeside}
              onSaid={p().onSaid}
              sidebarPin={p().sidebarPin}
              siblings={p().siblings}
              appSidebar={p().appSidebar}
              onToggleSidebarPin={p().onToggleSidebarPin}
              onRestore={p().onRestore}
              onUnpinSidebar={p().onUnpinSidebar}
              sidebarActions={p().sidebarActions}
              onSidebarAction={p().onSidebarAction}
              onOpenThread={p().onOpenThread}
              note={p().note}
              notesOpen={p().notesOpen}
              closeCheck={(c) => {
                check = c;
                untrack(() => current() && p().closeCheck?.(c));
              }}
              saveCheck={(c) => {
                save = c;
                untrack(() => current() && p().saveCheck?.(c));
              }}
            />
          )}
        </Show>
      </div>
    </div>
  );
}

/**
 * Where a host shows the shared file: an empty slot the surface is moved into while this host holds it. The same file
 * moving from one host to the next keeps its mount; another file mounts afresh (its host ran its close steps first).
 */
export function SharedSurface(props: SharedSurfaceProps): JSX.Element {
  let slot: HTMLDivElement | undefined;
  onSettled(() => {
    if (!slot) return;
    const c = claim(slot, () => props);
    return () => release(c);
  });
  return <div class={HOST_SLOT} ref={(el: HTMLDivElement) => (slot = el)} />;
}
