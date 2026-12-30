// The metered sessions' chrome pill (NI-P4): what the member pays for or left open, said once on screen wherever they
// are. One pill a viewport, never two (the single-slot rule of the sync's words, `InitialSync.tsx`):
// - a desktop or a tablet with the sidebar out: in the sidebar's foot, right above the member and the health mark;
// - the sidebar put away: in the active screen's header, beside the sync's words;
// - a phone: an in-flow strip under the drawer's header, or under a thread's head (there it counts the sessions of the
//   other threads: this thread's own are its preview's), never floating over the dock, the composer or the keyboard.
//
// Data, never sentences: `iOS Sim` `6m`, `Cloud Browser` `4m`, `2 iOS Sims` `6m`, `3 Live` `6m`, a muted `Stopping` in
// the timer's place while a stop is on its way. The paid cloud sessions alone (a simulator, a browser, a kind this
// client does not know): a vault is never on it (it locks itself per its secret lease, dec_01MABF7QFWH76ANC4TTM7CNTP8).
// One quiet hairline capsule, the whole of it one target: a kind's outline icon, the name, a tabular timer; never a
// Stop on it (the owner: Stop is kept in the thread). One session with a thread: it opens its thread, where its Stop
// is. Several (or one with no thread): it opens a flat list, each row's body opening its thread beside its own Stop,
// and (several) Stop all at its foot.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import { render } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { onPark, useParked } from "../thread/parked";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { nameGap } from "../i18n/join";
import { drawer, openThread, phone, place } from "../route";
import { Ic } from "../ui";
import { inTerminal } from "../kit/terminalRows";
import { calmPane } from "./calmPane";
import { sidebarOff } from "./SidebarResize";
import { swipePeeking } from "./swipePeek";
import { chromeSessions, chromeSummary, failedWord, pendingWord, popRows } from "../thread/liveSession";
import type { SessionRow } from "../thread/liveSession";
import { stopAll, stopSession, useClock, useLiveSessions, usePending } from "../thread/sessionStore";
// The preview's sheet, which no longer comes with the store: here, where it always stood in the order of the sheets.
import "../thread/cua-preview.css";
import "./session-chrome-pill.css";

/** Where the one pill stands: the sidebar's foot, the phone's drawer, under a phone's thread head, or a screen's header. */
export type ChromeAt = "side" | "drawer" | "thread" | "head";

/**
 * The one place the pill stands now, or none (a phone's screen other than the drawer and a thread). A swipe back's peek
 * at the drawer has it there already, as it stands once landed.
 */
export function chromeAt(): ChromeAt | null {
  if (phone()) {
    if (drawer() || swipePeeking() || place().screen.kind === "none") return "drawer";
    return place().screen.kind === "thread" ? "thread" : null;
  }
  return sidebarOff() ? "head" : "side";
}

// Slots of each place, in the order they were drawn: the first still drawn of the place chosen shows the pill.
const [slots, setSlots] = createSignal<ReadonlyArray<{ at: ChromeAt; token: symbol }>>([], { ownedWrite: true });
function useSlot(at: ChromeAt): Accessor<boolean> {
  const token = Symbol(at);
  setSlots((s) => [...s, { at, token }]);
  onCleanup(() => setSlots((s) => s.filter((x) => x.token !== token)));
  return () => chromeAt() === at && slots().find((x) => x.at === at)?.token === token;
}

/** What a reader hears of a session in one go, joined as the language joins it. */
const saidTogether = (...said: Array<string | null>): string => said.filter(Boolean).join(t("common.kit.comma"));

/** The pill itself: drawn by whichever slot holds it. `except`: a thread whose own sessions its preview says. */
function ChromePill(props: { at: ChromeAt; live: Accessor<SessionRow[]> }): JSX.Element {
  const now = useClock(props.live);
  const pending = usePending(props.live);
  const summary = createMemo(() => chromeSummary(props.live(), now(), pending()));
  const rows = createMemo(() => popRows(props.live(), now(), pending()));
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  // Only the count moving shuts the list: a heartbeat replacing a row leaves it open.
  const count = createMemo(() => props.live().length);
  const needsList = createMemo(() => count() > 1 || !props.live()[0]?.thread_id);
  createEffect(needsList, (yes) => void (!yes && setOpen(false)));
  onPark(useParked(), () => setOpen(false));
  const jump = (thread: string | null, project: string | null) => {
    if (!thread) return;
    setOpen(false);
    openThread(thread, project, { under: null });
  };
  const stopOne = (id: string, busy: boolean) => {
    const one = props.live().find((x) => x.id === id);
    if (one && !busy) stopSession(one);
  };
  /** The word a stop on its way says in the timer's place: `Stopping` (the owner's choice, #38702). */
  const onItsWay = (s: NonNullable<ReturnType<typeof summary>>) => (s.single ? pendingWord(s.single.kind) : s.bulkPending);
  /** What the pill says to a reader: its words, and `Failed` with the scrubbed reason when a stop failed. */
  const spoken = () => {
    const s = summary();
    if (!s) return "";
    const failed = s.failed > 0 && !s.pending ? (s.single?.error ? t("common.kit.pair", { what: failedWord(), value: s.single.error }) : failedWord()) : null;
    return saidTogether(s.name, s.pending ? onItsWay(s) : s.timer, failed);
  };
  // The capsule's face: the kind's icon, the name, the timer on the right (a muted `Stopping` while a stop is on its
  // way, the capsule still a live target), a quiet `Failed`, and the list's chevron.
  const body = (list: boolean) => (
    <>
      <Ic i={summary()!.icon} class="ic scp-i" />
      <span class="scp-n one">{summary()!.name}</span>
      <Show when={summary()!.pending} fallback={<span class="scp-t num">{summary()!.timer}</span>}>
        <span class="scp-t scp-p">{onItsWay(summary()!)}</span>
      </Show>
      <Show when={summary()!.failed > 0 && !summary()!.pending}>
        <span class="scp-f" title={summary()!.single?.error || undefined}>
          {failedWord()}
        </span>
      </Show>
      <Show when={list}>
        <Ic i="i-down" class="ic scp-chev" />
      </Show>
    </>
  );
  return (
    <Show when={summary()}>
      {(s) => (
        <div class="scp" data-at={props.at} role="group" aria-label={t("shell.session.live")}>
          <Show
            when={s().count > 1 || !s().single?.thread_id}
            fallback={
              <button type="button" class="scp-b" aria-label={t("shell.session.openThread", { said: spoken() })} onClick={() => jump(s().single!.thread_id ?? null, s().single!.project_id ?? null)}>
                {body(false)}
              </button>
            }
          >
            <Popover open={open()} onOpenChange={(o: boolean) => setOpen(o)}>
              <PopoverTrigger class="scp-b" aria-label={spoken()}>
                {body(true)}
              </PopoverTrigger>
              <PopoverContent class={phone() ? "scp-pop pop upop pksh" : "scp-pop pop upop"} aria-label={t("shell.session.live")} side={props.at === "side" ? "top" : "bottom"} align={props.at === "side" ? "start" : "end"} sideOffset={4} collisionPadding={8}>
                <ul class="scp-list">
                  <For each={rows()} keyed={(r) => r.id}>
                    {(r) => {
                      // A row's body: its kind's icon, its label over its kind and timer (and a quiet `Failed`).
                      const meta = () => (
                        <>
                          <Ic i={r().icon} class="ic scp-i" />
                          <span class="scp-meta">
                            <span class="scp-n one" title={r().name}>
                              {r().name}
                            </span>
                            <span class="scp-sub">
                              <span class="scp-k">{r().kindWord}</span>
                              <span class="scp-t num">{r().timer}</span>
                              <Show when={r().failed && !r().pending}>
                                <span class="scp-f" title={r().error || undefined}>
                                  {failedWord()}
                                </span>
                              </Show>
                            </span>
                          </span>
                        </>
                      );
                      return (
                        <li class="scp-row">
                          <Show when={r().thread} fallback={<div class="scp-go scp-static">{meta()}</div>}>
                            <button type="button" class="scp-go" aria-label={t("shell.session.openThread", { said: saidTogether(r().name, r().kindWord, r().timer, r().failed && !r().pending ? failedWord() : null) })} onClick={() => jump(r().thread, r().project)}>
                              {meta()}
                            </button>
                          </Show>
                          <button
                            type="button"
                            class="scp-row-x"
                            aria-disabled={r().pending ? "true" : undefined}
                            aria-busy={r().pending ? "true" : undefined}
                            aria-label={`${r().pending ? pendingWord(r().kind) : r().action}${nameGap(r().pending ? pendingWord(r().kind) : r().action, r().name)}${r().name}`}
                            onClick={() => stopOne(r().id, r().pending)}
                          >
                            {r().pending ? pendingWord(r().kind) : r().action}
                          </button>
                        </li>
                      );
                    }}
                  </For>
                </ul>
                <Show when={s().count > 1}>
                  <div class="scp-foot">
                    <span class="scp-cnt num">{t("shell.session.active", { n: String(s().count) })}</span>
                    <button type="button" class="scp-all" aria-disabled={s().pending ? "true" : undefined} aria-busy={s().pending ? "true" : undefined} onClick={() => !s().pending && stopAll(props.live())}>
                      {s().pending ? s().bulkPending : s().bulk}
                    </button>
                  </div>
                </Show>
              </PopoverContent>
            </Popover>
          </Show>
        </div>
      )}
    </Show>
  );
}

/**
 * The pill's slot in a place's own flow: the sidebar's foot (`side`), the phone's drawer (`drawer`), under a phone's
 * thread head (`thread`, counting the other threads' sessions). Draws only while it is the one slot chosen.
 */
export function SessionChromeSlot(props: { at: "side" | "drawer" | "thread"; thread?: string }): JSX.Element {
  const mine = useSlot(props.at);
  // The thread a swipe is taking away keeps its own until it is gone: taken out under the finger, all the thread's
  // words would jump up by its height as the swipe begins.
  const leaving = () => props.at === "thread" && phone() && swipePeeking();
  const all = useLiveSessions();
  // The paid cloud sessions alone (never a vault); under a phone's thread head, the other threads'.
  const live = createMemo(() => chromeSessions(props.at === "thread" && props.thread ? all().filter((s) => s.thread_id !== props.thread) : all()), { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  return (
    <Show when={(mine() || leaving()) && live().length > 0}>
      <ChromePill at={props.at} live={live} />
    </Show>
  );
}

/** Every top header a screen can have, as the sync's words find them (`InitialSync.tsx`), never the sidebar's. */
const HEADS = [".thh", ".u-bar", ".pgh", ".mh", ".ab-bar", ".amh", ".akv-nav", ".ccbar", ".iac-h", ".lns-bar", ".dlv-bar"].map((h) => `.scr.app ${h}`).join(", ");

/**
 * What no header is looked for in. A thread's head behind the file over it (`thread/besideFocus.ts`) is inert too, but is
 * the screen's still: the pill stands where it stood before the file came.
 */
const NOT_HEADS = ".sh, .sft, .lnp, .srp, [inert]:not(.th:has(> .dlp) > .thh)";

/**
 * The active screen's top header: drawn, in the window's upper half, the topmost (then the widest reaching right). A new
 * discussion's is where its pane is: the pill stands at the pane's top, wherever the title is (`calmPane`).
 */
export function activeHeader(): HTMLElement | null {
  let best: { el: HTMLElement; r: DOMRect } | null = null;
  for (const h of document.querySelectorAll<HTMLElement>(HEADS)) {
    if (h.closest(NOT_HEADS)) continue;
    const r = (calmPane(h) ?? h).getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0 || r.top >= innerHeight / 2 || r.bottom <= 0) continue;
    const see = h.checkVisibility;
    if (see && !see.call(h, { visibilityProperty: true })) continue;
    if (!best || r.top < best.r.top - 0.5 || (Math.abs(r.top - best.r.top) <= 0.5 && r.right > best.r.right + 0.5)) best = { el: h, r };
  }
  return best?.el ?? null;
}

/**
 * Where the pill goes in a header, always before the header's own tools (they keep the header's end):
 * 1. just before the tools that follow a title in a header laid out on its own: an outcome's head (a grid, `.mh.omh`:
 *    its Find, copy-id and More, `.srch`, `.omc`, `.omb`; the pill takes its own column between the title and them,
 *    the sync's words keeping theirs after them) and the Assistant's (`.amh`: its model and Pre-approve, `.amm`,
 *    `.apreb`, after its tabs);
 * 2. else just before the sync's words when they are the header's own child (a thread's, an older page's, an ask's
 *    back row, a chat's);
 * 3. else right after its title block: `.who`, an `h1`, `.mhn`, `.pgt`, a chat's name and line (`.iac-who`,
 *    `.ccwho`) and a kit page's (`.u-bar-who`), whose `h1` is a level down; a kit page's words are inside its tools,
 *    so the pill stands just before `.u-bar-tools`;
 * 4. else just before the tools of a bar with no title block: an ask's keys (`.akv-end`), a file's
 *    right slot (`.dlv-bar-slot[data-slot=right]`);
 * 5. else after the Board's spacer (`.ab-grow`), before its layout switch and buttons;
 * 6. else at its end (Lineage's bar, whose name block is its last child and which has no tools).
 * Before tools, the pill also goes before the empty text a screen keeps where its words come (Solid's place for a
 * `<Show>` drawing nothing), so the words, once they come, stand after the pill, never between it and its name.
 */
function placeIn(head: HTMLElement, mount: HTMLElement): void {
  /** Just before `at`, and before the empty text a `<Show>` drawing nothing keeps right before it. */
  const before = (at: ChildNode) => {
    while (at.previousSibling && at.previousSibling.nodeType !== Node.ELEMENT_NODE) at = at.previousSibling;
    head.insertBefore(mount, at);
  };
  const ends = head.querySelector(":scope.omh > :is(.srch, .omc, .omb), :scope.amh > :is(.amm, .apreb)");
  const words = head.querySelector(":scope > .sy-st");
  const who = head.querySelector(":scope > :is(.who, h1, .mhn, .pgt, .iac-who, .ccwho, .u-bar-who)");
  const tools = head.querySelector(":scope > :is(.akv-end, .dlv-bar-slot[data-slot=right])");
  const grow = head.querySelector(":scope > .ab-grow");
  if (ends) before(ends);
  else if (words) head.insertBefore(mount, words);
  else if (who) who.after(mount);
  else if (tools) before(tools);
  else if (grow) grow.after(mount);
  else head.append(mount);
}

/**
 * The sidebar put away (a desktop or a tablet): the pill in the active screen's header, beside the sync's words. The
 * header is found again as the screen changes, the window resizes or the frame's screens come and go.
 */
export function SessionChromeHost(): JSX.Element {
  const all = useLiveSessions();
  // The paid cloud sessions alone (never a vault), as the slots say them.
  const live = createMemo(() => chromeSessions(all()), { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  const on = createMemo(() => chromeAt() === "head" && live().length > 0);
  const [mount, setMount] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  let node: HTMLElement | null = null;
  const find = () => {
    if (!on()) return void (node?.remove(), setMount(null));
    const head = activeHeader();
    if (!head) return void (node?.remove(), setMount(null));
    if (!node) {
      node = document.createElement("span");
      node.className = "scp-at";
    }
    if (node.parentElement !== head) placeIn(head, node);
    if (mount() !== node) setMount(node);
  };
  // Coalesced: one look on the next frame and one after the screen has settled, never a pile of them; none after
  // the host is gone (a late one would put the emptied mount back).
  let gone = false;
  let frame = 0;
  let later: ReturnType<typeof setTimeout> | undefined;
  const look = () => void (!gone && find());
  const soon = () => {
    if (gone) return;
    if (!frame) frame = requestAnimationFrame(() => ((frame = 0), look()));
    clearTimeout(later);
    later = setTimeout(look, 300);
  };
  createEffect(
    () => [on(), place().screen, place().project, sidebarOff()] as const,
    () => soon(),
  );
  // Drawn into the header apart from the frame's own tree: a root of its own, let go as the header changes.
  createEffect(mount, (m) => {
    if (!m) return;
    const dispose = render(() => <ChromePill at="head" live={live} />, m);
    return () => dispose();
  });
  // As the sync's words find their header (`InitialSync.tsx`): any change inside the frame, and its size.
  // Only while the pill is in a header: with none, a reply streaming in is not told of here at all.
  const [frameEl, setFrameEl] = createSignal<Element | null>(null, { ownedWrite: true });
  onSettled(() => {
    setFrameEl(document.querySelector(".scr.app"));
    soon();
  });
  createEffect(
    () => (on() ? frameEl() : null),
    (el) => {
      if (!el) return;
      const mo = new MutationObserver((records) => void (!records.every(inTerminal) && soon()));
      mo.observe(el, { childList: true, subtree: true });
      const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(soon);
      ro?.observe(el);
      return () => {
        mo.disconnect();
        ro?.disconnect();
      };
    },
  );
  if (typeof window !== "undefined") {
    window.addEventListener("resize", soon);
    onCleanup(() => {
      gone = true;
      window.removeEventListener("resize", soon);
      if (frame) cancelAnimationFrame(frame);
      clearTimeout(later);
      node?.remove();
      node = null;
    });
  }
  return null;
}
