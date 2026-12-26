// What a selection offers: Cite it in the next message (with a comment,
// typed or spoken) where there is a message to send, or, for a short
// one-line pick, add it to the dictation vocabulary. In a thread, a
// channel's conversation and a page an ask brings. Words a finger selects have
// the system's own Copy and Paste menu beside them: in the iOS and Android apps
// these are in it (`nativeSelectionMenu.ts`), and elsewhere stand at the pane's
// foot, clear of it.

import { Show, createEffect, createSignal, onCleanup, onSettled } from "solid-js";
import { Portal } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { getPlatform } from "../platform";
import { send } from "../sync";
import { Ic } from "../ui";
import { VoiceButton } from "../dictation/VoiceButton";
import { insertAt } from "../dictation/record";
import { VoiceBar, VoiceNotice, useVoiceHost } from "../dictation/voiceHost";
import { toast } from "../kit/Toast";
import { excerptOf } from "../dictation/cite";
import { termable } from "../dictation/vocab";
import { joinNativeSelection, lastPressWasTouch, nativeSelectionMenu } from "./nativeSelectionMenu";
import { EDGE, docked, placed, type Dock } from "./placed";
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
  dock: Dock;
}

/** The cite box's width (`.slm.cit`): 400, or the screen less its edges on a phone (366 at 390). */
const CITE_MOST = 400;

/** The tallest the cite's comment grows before it scrolls (`.slr textarea`'s `max-height`). */
const CITE_FIELD_MOST = 120;

/** The cite box at its tallest (a three-line quote over its comment grown to `CITE_FIELD_MOST`, and its padding):
 *  with less room than this above the words, it opens below them, never past the top of the screen. */
const CITE_TALLEST = 220;

/** The thread or channel chat a selection's words are in, and the row at its foot the dock stands in for. */
const hostOf = (root: HTMLElement) => root.closest<HTMLElement>(".th,.cctr");
const footRow = (root: HTMLElement) => {
  const row = hostOf(root)?.querySelector(":scope>.cmp>.comp>.comp-bar,:scope>.ccfoot");
  // A phone's composer at rest has no row of its own (`comp-rest`, composer-next.css): its one line is the whole box.
  return (row?.closest(".comp-rest") ?? row)?.getBoundingClientRect();
};

/** A reason a vocabulary term was not added, as the member reads it. */
function notAdded(a: { ok: boolean; output?: unknown; reason?: unknown }): string {
  const said = JSON.stringify(a.output ?? a.reason ?? "").toLowerCase();
  if (said.includes("already") || said.includes("exists")) return "Already in vocabulary";
  if (said.includes("at most")) return "The vocabulary is full";
  if (said.includes("members only") || said.includes("not allowed")) return "Only a member can add terms";
  return "Not added";
}

/**
 * Watches selections inside `within()` and offers Cite (when `onCite` takes
 * the quote and its comment) and Add to vocabulary beside them.
 */
export function SelectionMenu(props: { onCite?: (excerpt: string, comment: string) => void; within: () => HTMLElement | undefined }): JSX.Element {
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
  /** The turn a term is being added for, while its answer is on its way. */
  let adding: number | undefined;
  /** The toolbar kept on the screen at its own width, once drawn. */
  const fit = () =>
    requestAnimationFrame(() => {
      const p = picked();
      if (!box || !p || citing() || docks(p)) return;
      setLeft(placed(p.mid, box.getBoundingClientRect().width, window.innerWidth));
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
    return { text, from: range.startContainer, fromAt: range.startOffset, to: range.endContainer, toAt: range.endOffset, mid: r.left + r.width / 2, y: below ? r.bottom + 8 : r.top - 8, below, top: r.top, foot: r.bottom, touch: touchOnly() || lastPressWasTouch(), dock: docked(root.getBoundingClientRect(), footRow(root)) };
  };
  const read = () => {
    if (citing()) return;
    const sel = document.getSelection();
    const root = props.within();
    if (!sel || sel.isCollapsed || !sel.rangeCount || !root) return pick(null);
    const range = sel.getRangeAt(0);
    if (!root.contains(range.commonAncestorContainer)) return pick(null);
    const text = sel.toString().trim();
    if (!text) return pick(null);
    setLeft(null);
    pick(pickOf(range, text, root));
    fit();
  };
  onSettled(() => {
    let t: ReturnType<typeof setTimeout> | undefined;
    const soon = () => (clearTimeout(t), (t = setTimeout(read, 120)));
    const away = (e: PointerEvent) => {
      if (box?.contains(e.target as Node)) return;
      if (citing()) return;
      soon();
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && !voice.on() && picked() && !citing() && pick(null);
    document.addEventListener("selectionchange", soon);
    document.addEventListener("pointerup", away);
    document.addEventListener("keydown", esc);
    const leave = joinNativeSelection({
      within: () => props.within(),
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
      document.removeEventListener("pointerup", away);
      document.removeEventListener("keydown", esc);
    };
  });
  // Docked, it follows the row it stands in for, which moves as the pane is sized (the keyboard going down under it).
  createEffect(
    () => {
      const p = at();
      return !!p && dock(p);
    },
    (on) => {
      const root = on ? props.within() : undefined;
      if (!root || typeof ResizeObserver === "undefined") return;
      let t: ReturnType<typeof setTimeout> | undefined;
      // Read once more after the pane's own slide (viewport.ts), which moves it without another size.
      const moved = () => (clearTimeout(t), (t = setTimeout(read, 320)));
      const sizes = new ResizeObserver(() => (read(), moved()));
      sizes.observe(root);
      return () => {
        clearTimeout(t);
        sizes.disconnect();
      };
    },
  );
  // While it is docked, the row it stands in for is hidden (dictation.css).
  createEffect(
    () => {
      const p = at();
      return !!p && dock(p);
    },
    (on) => {
      const root = on ? props.within() : undefined;
      const host = root && hostOf(root);
      if (!host) return;
      host.dataset.selDock = "";
      return () => void delete host.dataset.selDock;
    },
  );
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
    queueMicrotask(() => field?.focus());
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
  // Pressing a button keeps the selection it acts on.
  const keep = (e: PointerEvent) => !(e.target as Element).closest("input, textarea") && e.preventDefault();
  // Drawn outside what it reads (a thread's column sizes its own container and paints under the sidebar's rows): in the
  // overlay it reads inside (a sheet, a dialog), so it is never behind it; else in the app's frame,
  // where its fixed place is the window's and it stands over the sidebar.
  const mountAt = (): HTMLElement => {
    const root = props.within();
    return root?.closest<HTMLElement>('[role="dialog"], dialog, [popover], .sheet') ?? root?.closest<HTMLElement>(".app") ?? document.body;
  };

  return (
    <Show when={at()}>
      {(p) => (
        <Portal mount={mountAt()}>
        <div
          class={{ slm: true, dn: down(p()), cit: !!citing(), "slm-dock": dock(p()) }}
          ref={(el) => (box = el)}
          style={dock(p()) ? { left: `${p().dock.mid}px`, ...(p().dock.top === null ? { top: "auto" } : { top: `${p().dock.top}px`, bottom: "auto" }), "max-width": `calc(100vw - ${2 * EDGE}px)` } : { left: `${citing() ? placed(p().mid, CITE_MOST, window.innerWidth) : (left() ?? placed(p().mid, 240, window.innerWidth))}px`, top: `${citing() && down(p()) ? citeTop(p()) : p().y}px`, "max-width": `calc(100vw - ${2 * EDGE}px)` }}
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
            >
              <q class="ctq">{excerptOf(p().text)}</q>
              <div class={{ slr: true, "vcb-rec": voice.on() }} data-voice-phase={voice.on() ? voice.phase() : undefined}>
                <label class="fld">
                  <span class="sr">Comment</span>
                  <textarea
                    ref={(el) => (field = el)}
                    rows="2"
                    placeholder="Comment"
                    autocomplete="off"
                    onInput={(e) => (growField(e.currentTarget, CITE_FIELD_MOST), voice.clearNotice())}
                    onKeyDown={(e) => {
                      // While it records, Escape is the recording's; the next one closes the popover.
                      if (e.key === "Escape" && !voice.on()) (e.preventDefault(), e.stopPropagation(), cancel());
                      // Enter attaches (Shift+Enter a new line), as the field was one line; under a finger, the ✓ does.
                      else if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.keyCode !== 229 && !e.altKey && (!touchOnly() || e.metaKey || e.ctrlKey)) (e.preventDefault(), attach());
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
