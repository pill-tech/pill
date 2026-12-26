// What a selection offers: Cite it in the next message (with a comment,
// typed or spoken) where there is a message to send, or, for a short
// one-line pick, add it to the dictation vocabulary. In a thread, a
// channel's conversation, and an ask on its own screen with the page it brings.
// Words a finger selects have the system's own Copy and Paste menu beside them:
// in the iOS and Android apps these are in it (`nativeSelectionMenu.ts`), and
// elsewhere stand at the pane's foot, clear of it.

import { Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import { Portal } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { getPlatform } from "../platform";
import { send } from "../sync";
import { Ic } from "../ui";
import { VoiceButton } from "../dictation/VoiceButton";
import { insertAt } from "../dictation/record";
import { VoiceBar, VoiceNotice, dictatingIn, useVoiceHost } from "../dictation/voiceHost";
import { BESIDE, OVERLAY } from "../dictation/escape";
import { toast } from "../kit/Toast";
import { excerptOf } from "../dictation/cite";
import { LONG_PRESS, movedPast } from "../kit/contextMenuModel";
import { termable } from "../dictation/vocab";
import { joinNativeSelection, lastPressWasTouch, nativeSelectionMenu, touchesPart } from "./nativeSelectionMenu";
import { EDGE, docked, dockedInAsk, placed, roomOver, screenRoom, type Dock, type Room } from "./placed";
import { growField } from "./NoteEditCard";
import { useTouchOnlyPointer } from "./composerKeys";
import { samePick, type Span } from "./samePick";
import { shownRect } from "./shownRect";

interface Picked extends Span {
  /** The selection's middle, and its top or foot. */
  mid: number;
  y: number;
  below: boolean;
  /** The words' own top and foot, for the cite box to open where it fits whole. */
  top: number;
  foot: number;
  /** Selected by a finger, so the system's own menu is beside the words; and where the toolbar docks clear of it. */
  touch: boolean;
  dock: Docked;
  /** How far across the screen what is offered may reach: the column these words are read in. */
  room: Room;
}

/** The cite box's width (`.slm.cit`): 400, or the column's where that is narrower (a phone). */
const CITE_MOST = 400;

/** The tallest the cite's comment grows before it scrolls (`.slr textarea`'s `max-height`). */
const CITE_FIELD_MOST = 120;

/** The cite box at its tallest (a three-line quote over its comment grown to `CITE_FIELD_MOST`, what the mic said under
 *  it, and its padding): with less room than this above the words, it opens below them, never past the top of the screen. */
const CITE_TALLEST = 240;

/** The thread, channel chat or ask a selection's words are in. */
const hostOf = (root: HTMLElement) => root.closest<HTMLElement>(".th,.cctr,.akv");
/** What a thread's or channel chat's dock stands in for: the composer's last row, or the chat's foot. */
const chatRow = (host: HTMLElement | null) => {
  const row = host?.querySelector(":scope>.cmp>.comp>.comp-bar,:scope>.ccfoot");
  // A phone's composer at rest has no row of its own (`comp-rest`, composer-next.css): its one line is the whole box.
  return (row?.closest(".comp-rest") ?? row)?.getBoundingClientRect();
};
/** An ask's answer bar, or a secret's own; none anywhere else. */
const askBar = (root: HTMLElement) => {
  const host = hostOf(root);
  return host?.matches(".akv") ? [...host.querySelectorAll<HTMLElement>(".akb,.um-secret-stick>.um-secret-bar")].at(-1) : undefined;
};
/** Whether that bar is docked at the pane's foot, as a tablet's is: a phone's ends the page, and scrolls with it. */
const atFoot = (bar: HTMLElement, pane: DOMRect) => getComputedStyle(bar).position === "sticky" && Math.abs(bar.getBoundingClientRect().bottom - pane.bottom) <= 2;

const drawn = (e: Element) => e.getBoundingClientRect().height > 0;
/** The bar's last row of buttons that is drawn: a secret's has a second, of words, on a phone. So has an approval's there with
 *  Always, in one box: its words alone are the row then. Buttons that wrap are one row still, never half of a choice. */
function lastRow(bar: HTMLElement): HTMLElement | undefined {
  const row = [...bar.querySelectorAll<HTMLElement>(".akb-acts,.um-secret-acts,.um-secret-lks")].filter(drawn).at(-1);
  const words = row?.matches(".akb-acts") ? row.querySelector<HTMLElement>(":scope>.lk") : null;
  const buttons = words && drawn(words) ? [...row!.querySelectorAll(":scope>:is(.btn,.akb-cm)")].filter(drawn) : [];
  return buttons.length && buttons.every((b) => b.getBoundingClientRect().bottom <= words!.getBoundingClientRect().top) ? words! : row;
}

/** Where the toolbar docks, what it is over, which hides for it (dictation.css), and whether it is all on an ask's tray, or
 *  where the ask's title starts (`mid` is that edge then). */
interface Docked extends Dock {
  over: HTMLElement | null;
  tray: boolean;
  title: boolean;
}
function dockOf(root: HTMLElement, words: DOMRect): Docked {
  const host = hostOf(root);
  const across = root.getBoundingClientRect();
  if (!host?.matches(".akv")) return { ...docked(across, chatRow(host)), over: host, tray: false, title: false };
  const bar = askBar(root);
  const at = bar?.getBoundingClientRect();
  const row = bar && lastRow(bar);
  const title = [...host.querySelectorAll<HTMLElement>(".akv-t")].find(drawn);
  const named = title?.getBoundingClientRect();
  const { top, over } = dockedInAsk(host.getBoundingClientRect(), words, bar && at?.height ? { top: at.top, bottom: at.bottom, row: row?.getBoundingClientRect() ?? null, live: dictatingIn(bar) } : null, named);
  const start = over === "title" && title && named ? (getComputedStyle(title).direction === "rtl" ? named.right : named.left) : undefined;
  return { mid: Math.round(start ?? docked(across).mid), top, over: (over === "row" ? row : over === "bar" ? bar : over === "title" ? title : null) ?? null, tray: over === "row", title: over === "title" };
}

/** A reason a vocabulary term was not added, as the member reads it. */
function notAdded(a: { ok: boolean; output?: unknown; reason?: unknown }): string {
  const said = JSON.stringify(a.output ?? a.reason ?? "").toLowerCase();
  if (said.includes("already") || said.includes("exists")) return "Already in vocabulary";
  if (said.includes("at most")) return "The vocabulary is full";
  if (said.includes("members only") || said.includes("not allowed")) return "Only a member can add terms";
  return "Not added";
}

/**
 * Whether a selection is in words being written, not read: in an editor, or in the field that has the focus (its range is
 * told as standing beside the field, never in it, while its words read as the field's).
 */
function inField(range: Range): boolean {
  const at = range.commonAncestorContainer;
  const el = at instanceof Element ? at : at.parentElement;
  if (el?.closest('input, textarea, [contenteditable]:not([contenteditable="false"])')) return true;
  const typing = document.activeElement;
  return !!typing?.matches("input, textarea") && range.intersectsNode(typing);
}

/**
 * Watches selections inside `within()` and offers Cite (when `onCite` takes
 * the quote and its comment) and Add to vocabulary beside them. Never on
 * words in a field, nor in a part matching `except`, whose selections are its
 * own (a pinned file's, noted on in place).
 */
export function SelectionMenu(props: { onCite?: (excerpt: string, comment: string) => void; within: () => HTMLElement | undefined; except?: string }): JSX.Element {
  const [picked, setPicked] = createSignal<Picked | null>(null);
  const [citing, setCiting] = createSignal<Picked | null>(null);
  const [said, setSaid] = createSignal("");
  const [left, setLeft] = createSignal<number | null>(null);
  /** Goes up whenever the selection becomes another (or none): a re-read of the same one leaves it. */
  let turn = 0;
  const pick = (next: Picked | null) => {
    if (!samePick(picked(), next)) (turn++, setSaid(""));
    setPicked(next);
  };
  let box: HTMLDivElement | undefined;
  let field: HTMLTextAreaElement | undefined;
  let done: ReturnType<typeof setTimeout> | undefined;
  // The comment spoken: the bar takes the comment's row, the quote staying above it.
  const voice = useVoiceHost();
  const touchOnly = useTouchOnlyPointer();
  // Words that land while the field is hidden under the bar are measured once it is back.
  createEffect(voice.on, (on) => {
    if (!on && field) growField(field, CITE_FIELD_MOST);
  });
  /** The ask's answer bar is being dictated into: what stops the recording is in it, so nothing here hides or covers it. */
  const live = createMemo(() => {
    const root = props.within();
    // Asked with no bar too: the recording is what it follows.
    return dictatingIn(root && askBar(root));
  });
  /** How far over the keys the cite box stands, to clear that bar. */
  const lift = () => {
    const root = citing() && live() ? props.within() : undefined;
    const bar = root && askBar(root);
    const pane = root && hostOf(root)?.getBoundingClientRect();
    return bar && pane && atFoot(bar, pane) ? Math.round(pane.bottom - bar.getBoundingClientRect().top) : 0;
  };
  // The pane a cite's comment is being written on says so: with the keys up the box stands where that pane's own foot is
  // docked, and the foot steps aside for it (dictation.css). A `:has()` on the frame would say it too, but is re-tested on
  // every change in the app (css-has-perf.test.mjs).
  // Not while a mic in an ask's bar is on: its controls stay in sight, and the box stands over them (`lift`). A thread's
  // composer that records is left out there instead.
  createEffect(
    () => !!citing() && !live(),
    (on) => {
      const pane = on ? props.within()?.closest<HTMLElement>(".main, .th") : undefined;
      if (!pane) return;
      pane.dataset.citing = "";
      return () => void delete pane.dataset.citing;
    },
  );
  /** The turn a term is being added for, while its answer is on its way. */
  let adding: number | undefined;
  /** Goes up as the window changes size (turned, a split view dragged, Android's keys): the cite box is placed again. */
  const [sized, setSized] = createSignal(0);
  /** The thread's composer, whose place the cite box takes over the keys. */
  const composer = () => props.within()?.closest(".th")?.querySelector<HTMLElement>(":scope > .cmp > .comp") ?? null;
  // The comment measured again as its line gets another width: the keys coming or going (the box takes the composer's
  // width over them, and iOS says no window resize), the window turned or narrowed. A height alone is the comment's own
  // growing. In the next frame: a height set while its observer is told is a loop to the browser.
  // And the box placed again as its pane or the composer is sized (a sidebar folded, a split dragged). The pane by its
  // border: on a wide one the column in it keeps its 768px and only moves. What moves glides there from its old place
  // (kit/motion.ts `glidePanes`), begun by the time this is told: read again as each glide ends, or is cut short.
  createEffect(
    () => !!citing(),
    (on) => {
      const line = on ? field?.parentElement : null;
      if (!line || typeof ResizeObserver === "undefined") return;
      let wide = 0;
      let frame = 0;
      const ro = new ResizeObserver(() => {
        const w = line.getBoundingClientRect().width;
        // Hidden under the bar while it records: measured as it is back.
        if (!w || Math.abs(w - wide) < 0.5) return;
        wide = w;
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(() => field && growField(field, CITE_FIELD_MOST));
      });
      ro.observe(line);
      const pane = props.within();
      const comp = composer();
      let open = true;
      const again = () => void (open && setSized((n) => n + 1));
      const rooms = new ResizeObserver(() => {
        again();
        for (const el of [pane, comp?.parentElement]) for (const glide of el?.getAnimations?.() ?? []) glide.finished.then(again, again);
      });
      if (pane) rooms.observe(pane, { box: "border-box" });
      if (comp) rooms.observe(comp);
      return () => ((open = false), cancelAnimationFrame(frame), ro.disconnect(), rooms.disconnect());
    },
  );
  /** The toolbar kept in its column at its own width, once drawn. */
  const fit = () =>
    requestAnimationFrame(() => {
      const p = picked();
      if (!box || !p || citing() || docks(p)) return;
      setLeft(placed(p.mid, box.getBoundingClientRect().width, p.room));
    });

  /** At the pane's foot: a finger's selection where the system's menu has no room for these. The desktop app never. */
  const docks = (p: Picked) => p.touch && getPlatform().kind !== "desktop";
  /** What is drawn: the cite box, or the toolbar where it has something to offer and the system's menu does not. */
  const at = () => {
    const p = picked();
    if (citing() || !p) return citing();
    if (p.touch && nativeSelectionMenu()) return null;
    return props.onCite || termable(p.text) || said() ? p : null;
  };
  const dock = (p: Picked) => !citing() && docks(p);

  const pickOf = (range: Range, text: string, root: HTMLElement): Picked => {
    // The words it shows: never a hidden word a screen reader is told, held at its box's start edge (shownRect.ts).
    const r = shownRect(range);
    const below = r.top < 72;
    return { text, from: range.startContainer, fromAt: range.startOffset, to: range.endContainer, toAt: range.endOffset, mid: r.left + r.width / 2, y: below ? r.bottom + 8 : r.top - 8, below, top: r.top, foot: r.bottom, room: roomOver(root, window.innerWidth), touch: touchOnly() || lastPressWasTouch(), dock: dockOf(root, r) };
  };
  const read = () => {
    if (citing()) return;
    const sel = document.getSelection();
    const root = props.within();
    if (!sel || sel.isCollapsed || !sel.rangeCount || !root) return pick(null);
    const range = sel.getRangeAt(0);
    if (!root.contains(range.commonAncestorContainer) || inField(range)) return pick(null);
    if (touchesPart(range, props.except)) return pick(null);
    const text = sel.toString().trim();
    if (!text) return pick(null);
    setLeft(null);
    pick(pickOf(range, text, root));
    fit();
  };
  onSettled(() => {
    let t: ReturnType<typeof setTimeout> | undefined;
    const soon = () => (clearTimeout(t), (t = setTimeout(read, 120)));
    /** A press on the page beside the menu: not in it, nor in what stands over the page (a toast, the mic's set-up, a menu). */
    const beside = (at: EventTarget | null) => {
      if (!(at instanceof Element) || box?.contains(at)) return false;
      const over = at.closest(`${OVERLAY}, ${BESIDE}`);
      return !over || (!!box && over.contains(box));
    };
    /** The one press going on, where and when it began, had it begun beside the box. */
    let press: { id: number; x: number; y: number; at: number } | null = null;
    const pressed = (e: PointerEvent) => void (press = e.isPrimary && e.button === 0 && beside(e.target) ? { id: e.pointerId, x: e.clientX, y: e.clientY, at: e.timeStamp } : null);
    /** A tap beside the box: begun and ended there, on the spot and short. Never a drag (words selected to copy into the
     *  comment, or in it), a right click, a second finger, or a press held for a message's menu. */
    const tapped = (e: PointerEvent) => {
      const p = press;
      press = null;
      return !!p && p.id === e.pointerId && e.button === 0 && !movedPast(e.clientX - p.x, e.clientY - p.y) && e.timeStamp - p.at < LONG_PRESS.COMMIT_MS && beside(e.target);
    };
    const away = (e: PointerEvent) => {
      if (box?.contains(e.target as Node)) return;
      if (citing()) {
        // A tap beside it lets an empty cite go; a comment begun goes by its × or Escape alone, and a recording by its
        // bar. A scroll is no tap: the browser takes the pointer (`pointercancel`).
        if (!tapped(e) || voice.on() || field?.value.trim()) return;
        cancel();
      }
      soon();
    };
    const resized = () => setSized((n) => n + 1);
    // Taken: the screen under it (an ask, whose Escape goes back to the Inbox) leaves this one alone. The comment's own
    // Escape is its field's; one pressed on the box's buttons closes it here. With nothing drawn it is the screen's, and
    // one that ends a word being composed closes nothing.
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || e.isComposing || voice.on() || !at()) return;
      e.preventDefault();
      cancel();
    };
    document.addEventListener("selectionchange", soon);
    document.addEventListener("pointerdown", pressed, true);
    document.addEventListener("pointerup", away);
    window.addEventListener("resize", resized);
    document.addEventListener("keydown", esc);
    const leave = joinNativeSelection({
      within: () => props.within(),
      except: () => props.except,
      offers: (text) => (citing() ? { cite: false, vocab: false } : { cite: !!props.onCite, vocab: termable(text) }),
      act: (action, held) => {
        const root = props.within();
        if (!root || citing()) return;
        const p = pickOf(held.range, held.text, root);
        pick(p);
        if (action === "cite") cite(p);
        else void toVocab(p, true);
      },
    });
    return () => {
      clearTimeout(t);
      leave();
      document.removeEventListener("selectionchange", soon);
      document.removeEventListener("pointerdown", pressed, true);
      document.removeEventListener("pointerup", away);
      window.removeEventListener("resize", resized);
      document.removeEventListener("keydown", esc);
    };
  });
  // Kept as memos: an effect runs again each time what it reads is written, its answer the same or not. Each read of the
  // selection is a pick of its own, so one that watches the pane's size, which tells its size at once, read again on every
  // frame for as long as the toolbar was docked.
  const isDocked = createMemo(() => {
    const p = at();
    return !!p && dock(p);
  });
  const over = createMemo(() => {
    const p = at();
    return p && dock(p) ? p.dock.over : null;
  });
  // Docked, it follows the row it stands in for, which moves as the pane is sized (the keyboard going down under it).
  createEffect(isDocked, (on) => {
    const root = on ? props.within() : undefined;
    if (!root || typeof ResizeObserver === "undefined") return;
    let t: ReturnType<typeof setTimeout> | undefined;
    // Read once more after the pane's own slide (viewport.ts), which moves it without another size.
    const moved = () => (clearTimeout(t), (t = setTimeout(read, 320)));
    const sizes = new ResizeObserver(() => (read(), moved()));
    sizes.observe(root);
    // An ask's words are in a page that keeps its own length: it is the pane round it that is sized.
    const host = hostOf(root);
    if (host) sizes.observe(host);
    return () => {
      clearTimeout(t);
      sizes.disconnect();
    };
  });
  // In an ask it is also placed by where the words and the bar have scrolled to, and by a recording in the bar that ends.
  createEffect(isDocked, (on) => {
    const root = on ? props.within() : undefined;
    if (!root || !hostOf(root)?.matches(".akv")) return;
    let frame = 0;
    const again = () => (cancelAnimationFrame(frame), (frame = requestAnimationFrame(read)));
    document.addEventListener("scroll", again, { capture: true, passive: true });
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener("scroll", again, { capture: true });
    };
  });
  createEffect(live, (_, was) => {
    if (was !== undefined) read();
  });
  // What it stands over is hidden meanwhile (dictation.css). An ask's bar may draw another row in its place (answered on
  // another device): its size goes then, and the new one is found.
  createEffect(over, (el) => {
    if (!el) return;
    el.dataset.selDock = "";
    const gone = el.closest(".akv") && typeof ResizeObserver !== "undefined" ? new ResizeObserver(read) : undefined;
    gone?.observe(el);
    return () => {
      gone?.disconnect();
      delete el.dataset.selDock;
    };
  });
  // Gone: an answer still on its way is no longer this menu's, nor the selection on the next screen.
  onCleanup(() => (turn++, clearTimeout(done), setCiting(null)));

  /** Below the words: where the toolbar is, or the cite box with too little room above them for its whole height. */
  const down = (p: Picked) => p.below || (!!citing() && p.top - 8 < CITE_TALLEST + EDGE);
  /** The cite box's top when it opens below: under the words, held up so its whole height stays on the screen (a tall
   *  selection that ends near the bottom covers its own foot rather than push the box off the screen). */
  const citeTop = (p: Picked) => Math.max(EDGE, Math.min(p.below ? p.y : p.foot + 8, window.innerHeight - EDGE - CITE_TALLEST));
  const cite = (p: Picked | null) => {
    if (!p) return;
    setCiting(p);
    // One line at first, as tall as the buttons beside it, measured as it is drawn: from the toolbar and the system's menu.
    queueMicrotask(() => {
      if (!field) return;
      growField(field, CITE_FIELD_MOST);
      field.focus();
    });
  };
  const attach = () => {
    const p = citing();
    // While the mic records or writes down, Enter belongs to the bar (Done): nothing is cited from under it.
    if (!p || voice.on()) return;
    props.onCite?.(excerptOf(p.text), field?.value.trim() ?? "");
    setCiting(null);
    pick(null);
    document.getSelection()?.removeAllRanges();
  };
  const cancel = () => (setCiting(null), pick(null));
  const toVocab = async (p: Picked | null, aloud = !!p && docks(p)) => {
    if (!p || adding === turn) return;
    const mine = (adding = turn);
    let added = false;
    let words = "Not added";
    try {
      const a = (await send("dictation.vocab_add", { term: p.text.trim() }).answer) as { ok: boolean; output?: { kind?: string }; reason?: unknown };
      added = a.ok && a.output?.kind !== "skipped";
      words = added ? "Added to vocabulary" : notAdded(a);
    } catch {
      // Not sent: "Not added".
    }
    if (adding === mine) adding = undefined;
    // The system's menu is closed by now, and the dock has no room for words: said in a toast.
    if (aloud) toast({ id: "vocab-add", text: words, tone: added ? "ok" : "neutral" });
    // Another selection since: the answer is not its to show.
    if (turn !== mine) return;
    if (!aloud) {
      setSaid(words);
      fit();
    }
    if (!added) return;
    const go = () => {
      // The selection as it is now, not as last read: one made since is not this one.
      read();
      if (turn !== mine || citing()) return;
      pick(null);
      document.getSelection()?.removeAllRanges();
    };
    clearTimeout(done);
    // Added: it goes, the selection with it, once that has been read.
    if (aloud) go();
    else done = setTimeout(go, 1200);
  };
  /** How far across the cite box may reach, as the window is now: in an ask the column its words are read in, level with
   *  them; elsewhere the pane they are read in, never over the sidebar beside it. A pane narrower than the box (a phone, a
   *  split) gives it the window. */
  const citeRoom = (): Room => {
    const root = props.within();
    if (root && hostOf(root)?.matches(".akv")) return roomOver(root, window.innerWidth);
    const pane = root?.getBoundingClientRect();
    const from = Math.max(0, pane?.left ?? 0);
    const to = Math.min(window.innerWidth, pane?.right ?? 0);
    return to - from >= CITE_MOST + 2 * EDGE ? { left: from + EDGE, right: to - EDGE } : screenRoom(window.innerWidth);
  };
  /** The composer's own place, the cite box's over the keys (`data-cite-slot`, dictation.css): it stands in for the
   *  composer it hides. None with no composer, or with one that stays in sight as it records, a file's comment over its
   *  words included: the box keeps its own. */
  const slot = () => {
    sized();
    const comp = citing() ? composer() : null;
    if (!comp || dictatingIn(comp.parentElement)) return null;
    const r = comp.getBoundingClientRect();
    return r.width ? { "--cite-l": `${r.left}px`, "--cite-w": `${r.width}px` } : null;
  };
  /** Where the menu stands: the selection's middle and edge, the cite box held whole on the window as it is now, clear of
   *  the status bar and of a bar of the keys' at its foot. */
  const place = (p: Picked) => {
    sized();
    // The toolbar docked: in the place of the row at the pane's foot, or at the screen's foot with none.
    if (dock(p)) return { left: `${p.dock.mid}px`, ...(p.dock.top === null ? { top: "auto" } : { top: `${p.dock.top}px`, bottom: "auto" }), "max-width": `calc(100vw - ${2 * EDGE}px)` };
    if (!citing()) return { left: `${left() ?? placed(p.mid, 240, p.room)}px`, top: `${p.y}px`, "max-width": `${p.room.right - p.room.left}px` };
    const room = citeRoom();
    const under = down(p);
    const y = under ? citeTop(p) : Math.min(p.y, window.innerHeight - EDGE);
    const highest = under ? EDGE : EDGE + CITE_TALLEST;
    const lowest = under ? EDGE + CITE_TALLEST : EDGE;
    return {
      left: `${placed(p.mid, CITE_MOST, room)}px`,
      top: `max(calc(${highest}px + var(--u-safe-t, 0px)), min(${y}px, calc(100dvh - var(--kb, 0px) - ${lowest}px)))`,
      "max-width": `${room.right - room.left}px`,
      "--slm-lift": `${lift()}px`,
      ...slot(),
    };
  };
  // Pressing a button keeps the selection it acts on.
  const keep = (e: PointerEvent) => !(e.target as Element).closest("input, textarea") && e.preventDefault();
  // Drawn outside what it reads (a thread's column sizes its own container and paints under the sidebar's rows): in the
  // overlay it reads inside (a sheet, a dialog), so it is never behind it; else in the app's frame,
  // where its fixed place is the window's and nothing of the screen is over it.
  const mountAt = (): HTMLElement => {
    const root = props.within();
    return root?.closest<HTMLElement>('[role="dialog"], dialog, [popover], .sheet') ?? root?.closest<HTMLElement>(".app") ?? document.body;
  };

  return (
    <Show when={at()}>
      {(p) => (
        <Portal mount={mountAt()}>
        <div
          class={{ slm: true, "slm-below": down(p()), cit: !!citing(), "slm-dock": dock(p()), "slm-tray": dock(p()) && p().dock.tray, "slm-title": dock(p()) && p().dock.title }}
          ref={(el) => (box = el)}
          data-cite-slot={slot() ? "" : undefined}
          style={place(p())}
          onPointerDown={keep}
        >
          <Show
            when={citing()}
            fallback={
              <div class="slb" role="toolbar" aria-label="Selection">
                <Show when={props.onCite}>
                  <button type="button" class="btn ton" onClick={() => cite(picked())}>
                    <Ic i="i-words" class="ic s" />
                    Cite
                  </button>
                </Show>
                <Show when={termable(p().text)}>
                  <button type="button" class="btn ton" onClick={() => void toVocab(picked())}>
                    <Ic i="i-book" class="ic s" />
                    Add to vocabulary
                  </button>
                </Show>
                <Show when={said()}>
                  <span class="q" role="status">
                    {said()}
                  </span>
                </Show>
              </div>
            }
          >
            <form
              class="slc"
              aria-label="Cite"
              onSubmit={(e) => {
                e.preventDefault();
                attach();
              }}
              onKeyDown={(e) => {
                // While it records, Escape is the recording's; the next one closes the popover, from its field or a button.
                if (e.key === "Escape" && !e.isComposing && !voice.on()) (e.preventDefault(), e.stopPropagation(), cancel());
              }}
            >
              <div class="slq">
                <q class="ctq">{excerptOf(p().text)}</q>
                {/* While it records, the bar's own Cancel is the only one. */}
                <button type="button" class="ib slx" aria-label="Cancel" title="Cancel" disabled={voice.on()} onClick={cancel}>
                  <Ic i="i-x" class="ic s" />
                </button>
              </div>
              <div class={{ slr: true, "vcb-rec": voice.on() }} data-voice-phase={voice.on() ? voice.phase() : undefined}>
                <label class="fld">
                  <span class="sr">Comment</span>
                  <textarea
                    ref={(el) => (field = el)}
                    rows="1"
                    placeholder="Comment"
                    autocomplete="off"
                    onInput={(e) => (growField(e.currentTarget, CITE_FIELD_MOST), voice.clearNotice())}
                    onKeyDown={(e) => {
                      // Enter attaches (Shift+Enter a new line), as the field was one line; under a finger, the ✓ does.
                      if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.keyCode !== 229 && !e.altKey && (!touchOnly() || e.metaKey || e.ctrlKey)) (e.preventDefault(), attach());
                    }}
                  />
                </label>
                <VoiceButton id={voice.mic} quiet onText={(w) => field && (insertAt(field, w), growField(field, CITE_FIELD_MOST), field.focus())} />
                <button type="submit" class="ib fil" aria-label="Attach">
                  <Ic i="i-check" />
                </button>
                <VoiceBar host={voice} field={() => field} />
              </div>
              <VoiceNotice host={voice} />
            </form>
          </Show>
        </div>
        </Portal>
      )}
    </Show>
  );
}
