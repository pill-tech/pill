// One terminal on screen (xterm.js 6): its output as its node sends it, what is typed sent back in order, its size
// kept with its pane's. A pane of the Terminal's screen; the same terminal in two panes is one subscription
// (`registry.ts`).
//
// - Drawn by WebGL on a desktop, DOM on iOS and iPadOS (WebKit's WebGL loses its context under memory pressure, and
//   the DOM renderer is the one Safari and the app's web view draw well); a lost WebGL context falls back to the DOM.
//   A browser lets a page have few of those contexts at once: a pane has one only while it is on screen.
// - What is typed: xterm.js's own answers to the host's queries are never sent (`hostReplies.ts`), nor anything it says
//   by itself while output from before is drawn again (`replay.ts`); the rest goes as base64 pieces numbered from 1 by
//   this screen's `viewer_id` (`input.ts`). A program may copy to the clipboard, never read it (`clipboard.ts`), and only
//   from the pane on screen that the keyboard is in.
// - Its size: fitted as the pane's changes (a tab shown, the keyboard up or gone, a turn), in the frame that changes it, then
//   once more when it has held still for `RESIZE_MS`: a drag of its edge is two sizes to the shell, never one a frame. While the
//   Controls deck slides (`moving`) it waits, and is fitted once where that ends: every row drawn again takes longer than
//   the frames of a slide have. Sent only when its columns or rows changed and it can be drawn at all.
// - Kept while another terminal is shown (`shown` false; `TerminalScreen.tsx` keeps the last few, `panes.ts`): still
//   written to, drawn and fitted again only as it is shown, and its shell told this pane's size again then: another
//   device may have given it its own meanwhile. What Find marked in it goes as it does.
// - Under a finger: `touch.ts`; the Controls deck in the keyboard's place (`letters` false) keeps the focus here with no
//   keyboard (`inputmode="none"`).
// - How it stands, as one pill of tokens at its top end (never sentences), the most telling alone: Update needed (its
//   node too old), Catching up (lagged, until watched again), Reconnecting (its machine away), Watch only (remote
//   commands off on its machine: watched and closable, never typed into). Ended, Exited 0 (Closed, where closed elsewhere) with Restart and Close stand
//   at its foot, its output kept to read and copy.
// - Beside another in Split, the one without the keyboard stands on a quieter ground (`theme.ts` `termGround`).

import { Show, createEffect, createMemo, createSignal, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Terminal } from "@xterm/xterm";
import type { ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { SearchAddon } from "@xterm/addon-search";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import "@xterm/xterm/css/xterm.css";
import type { TerminalSessionInfo } from "@pill/sync";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/terminal";
import { the } from "../sync";
import { Ic } from "../ui";
import { takeCopies } from "./clipboard";
import { copyText, readClipboardText } from "../clipboard";
import { blinking, steadySheets } from "./domRows";
import { muteHostQueries, stripHostReplies, typedOnly } from "./hostReplies";
import { NO_MODS, ViewerInput, anyMod, binaryBytes, fromBase64, inputPieces, keyBytes, sizeToSend, textBytes, withModifiers } from "./input";
import type { Mods, NamedKey } from "./input";
import { LateFit, Watch, exitOf, paneAfter, paneOf } from "./pane";
import type { Pane } from "./pane";
import { NODE_TOO_OLD, REMOTE_OFF, isGone, reasonOf, wordOf } from "./reasons";
import { Replay } from "./replay";
import { patchSession, putSession } from "./sessions";
import { findColors, termColors, termFont, termGround, termPx } from "./theme";
import { onTouch } from "./touch";
import { terminals } from "./live";
import type { HeldEvent } from "./registry";
import { paletteKey, terminalPalette } from "../appearance/active";
import { prefsInForce } from "../appearance/store";

/** How long a pane's size is still before it is fitted and sent once more; its first change is in the frame that makes it. */
export const RESIZE_MS = 32;
/** The keyboard still up this long after it was asked away (`inputmode="none"`): the focus is let go for it to go. */
export const KEYS_GONE_MS = 300;
/** The focus let go, then taken again this much later, with no keyboard: sooner, Chrome on Android keeps its keys up. */
export const REFOCUS_MS = 100;

/**
 * A pane out of sight gives its WebGL context up this much later: the pane shown in its place has its own by then (the
 * two share the glyphs already drawn), and xterm.js has seen that this one is not, so it draws nothing of it over.
 */
export const GL_KEPT_MS = 100;

/** A whole reset (`ESC c`), in the line with the output: what was written before it is drawn first, then gone. */
const RESET = Uint8Array.of(0x1b, 0x63);

/** Opens a link of the output in a tab of its own: a web address alone, whatever wrote it. */
export function openLink(uri: string): void {
  let url: URL;
  try {
    url = new URL(uri);
  } catch {
    return;
  }
  if (url.protocol === "http:" || url.protocol === "https:") window.open(url.href, "_blank", "noopener,noreferrer");
}

/** What the screen around a pane can ask of it: find, keys from the touch bar, paste, clear, focus. */
export interface ViewApi {
  /** The keyboard's place taken: the focus, unless it has it already (asked for again, iOS bounces its keys). */
  focus(): void;
  /** The device's keyboard up, for the press this runs in. */
  letters(): void;
  find(q: string, opts: { caseSensitive: boolean; regex: boolean }, back?: boolean): void;
  clearFind(): void;
  /** Text typed by a key of the screen's own, with what is held. */
  send(keys: string, mods?: Mods): void;
  /** A named key, as the terminal reads it now (application mode or not). Shift with Page Up or Down moves the view. */
  press(name: NamedKey, mods?: Mods): void;
  /** Inputs sent and not answered yet. */
  waiting(): number;
  paste(): Promise<void>;
  /** Pastes words already in hand. */
  pasteText(text: string): void;
  clear(): void;
  selection(): string;
  selectAll(): void;
  clearSelection(): void;
  /** The rows on screen, as text. */
  screenText(): string;
  /**
   * What goes with the Controls deck: its rows, how far up they stand now and will once it has `by` px less room, in px.
   * `null`: the deck is on its way down, and the pane has all of its room again already.
   */
  slides(by: number | null): Slid | null;
  /** Asked for again now, its machine away. */
  reconnect(): void;
}

/** Rows on their way from where they stand to where they will, in px up. */
export interface Slid {
  x: HTMLElement;
  from: number;
  to: number;
}

/** iOS and iPadOS, the app's web view or Safari (an iPad says it is a Mac, with a touch screen). */
export function isAppleTouch(nav: { userAgent: string; maxTouchPoints?: number } = navigator): boolean {
  return /iPhone|iPad|iPod/.test(nav.userAgent) || (/Macintosh/.test(nav.userAgent) && (nav.maxTouchPoints ?? 0) > 1);
}

/** The terminals on the page. Those WebGL draws in one type and the same colours share one sheet of drawn letters. */
const onPage = new Set<Terminal>();

export function TerminalView(props: {
  session: TerminalSessionInfo;
  /** Its machine lets it be typed into (remote commands on, or a sandbox). */
  canType: boolean;
  mode: "ink" | "paper";
  fontPct: number;
  /** The pane the keyboard is in. */
  active: boolean;
  /** On screen: false while it is kept for a tab gone back to. */
  shown: boolean;
  /** Beside the pane the keyboard is in: on a quieter ground. */
  quiet: boolean;
  /** False while the Controls deck stands in the keyboard's place. */
  letters: boolean;
  /** The Controls deck is on its way up or down: the pane's size is not yet what it will be. */
  moving?: boolean;
  /** The page's Offline bar is up, over some of its room: a shell can't be told of another size until it goes. */
  offline?: boolean;
  /** What the next key typed goes with, from the bar and the deck: spent as it is read. */
  takeMods?: () => Mods;
  onActive?: () => void;
  /** What is selected changed. */
  onSelection?: (text: string) => void;
  /** Paste found nothing to paste, or was refused. */
  onPasteFailed?: (reason: "blocked" | "empty") => void;
  /** How it stands changed. */
  onStands?: (p: Pane) => void;
  /** Its tools, lent (`on`) and taken back. */
  onApi?: (api: ViewApi, on: boolean) => void;
  onFindKey?: () => void;
  onPaletteKey?: () => void;
  onFindResults?: (r: { index: number; count: number }) => void;
  onRestart?: () => void;
  onClose?: () => void;
  onGone?: (reason: string) => void;
  /** Something typed here never reached the shell. */
  onInputLost?: () => void;
  /** Where its machine's remote commands are turned on. */
  onRemoteSettings?: () => void;
  /** Where its machine's Pill Node is updated. */
  onUpdates?: () => void;
  apple: boolean;
}): JSX.Element {
  let host: HTMLDivElement | undefined;
  const node = untrack(() => props.session.node);
  const id = untrack(() => props.session.id);
  // How it stands: `now` as of the last event (a signal written is read back only once it settles), `pane` as drawn.
  let now: Pane = untrack(() => paneOf(props.session));
  const [pane, setPane] = createSignal<Pane>(now, { ownedWrite: true });
  const stand = (p: Pane) => {
    if (p === now) return;
    setPane((now = p));
    props.onStands?.(p);
  };
  const watchOnly = () => !props.canType || pane().refusedOff;
  const mayType = () => !now.exited && now.gone === null && !now.refusedOff && untrack(() => props.canType);

  let term: Terminal | null = null;
  let fit: FitAddon | null = null;
  let search: SearchAddon | null = null;
  const viewer = new ViewerInput();
  const replay = new Replay();
  let sent: { cols: number; rows: number } | null = null;
  // Watched (`on`): a resize the hub takes (it refuses one from a line that has not subscribed yet).
  const watch = new Watch((reason) => {
    fitting.allow();
    fitNow();
    props.onGone?.(reason);
  });

  let unanswered = 0;
  /** Bytes typed into the terminal, in pieces, numbered in order. */
  const submit = (bytes: Uint8Array) => {
    if (!bytes.length || !mayType()) return;
    for (const dataB64 of inputPieces(bytes)) {
      unanswered++;
      the()
        .terminalInput({ node, terminalId: id, viewerId: viewer.id, seq: viewer.next(), dataB64 })
        .catch((err: unknown) => {
          const reason = reasonOf(err);
          if (!term || now.exited || isGone(reason)) return;
          if (reason.includes(REMOTE_OFF)) stand({ ...now, refusedOff: true });
          else props.onInputLost?.();
        })
        .finally(() => unanswered--);
    }
  };
  // A key goes at once. What else is typed before the page's turn ends (an input method's several events, a mouse's
  // reports) goes behind it as one, in its order.
  let burst: Uint8Array[] | null = null;
  const flushBurst = () => {
    const rest = burst;
    burst = null;
    if (!rest?.length) return;
    const all = new Uint8Array(rest.reduce((n, b) => n + b.length, 0));
    let at = 0;
    for (const b of rest) (all.set(b, at), (at += b.length));
    submit(all);
  };
  const type = (bytes: Uint8Array) => {
    if (!bytes.length) return;
    if (burst) return void burst.push(bytes);
    burst = [];
    submit(bytes);
    queueMicrotask(flushBurst);
  };

  // What its node kept is drawn first at the size it was written for, and only then fitted to this pane, so xterm.js
  // wraps its lines again itself. Written straight into a narrower pane, a prompt the shell had drawn over in place
  // (each time its window changed) wrapped onto a second row and was left behind, once for each redraw.
  const fitting = new LateFit();
  /** The room it was last fitted to, on which screen: the same again, and its cells no other, there is nothing to measure. */
  let fitted = "";
  /** Its cells may be another size (its type, what draws it): measured again, whatever its room. */
  const refit = () => (fitted = "");
  /**
   * Offline, it keeps its size. Its shell would never hear of another, nor, given its own again once the line is back,
   * have anything to draw again: the lines xterm.js had dropped as it shrank, a full-screen program's last ones, would
   * be missing until its next resize. Only a shell's lines wrap to another width all the same.
   */
  const holding = () => !!term && !!untrack(() => props.offline) && (term.buffer.active.type === "alternate" || fit?.proposeDimensions()?.cols === term.cols);
  /** How far up its rows stand in a pane that has less room than they take. */
  let lifted = 0;
  /** How far up they stand in `room` px: whole rows, as many as bring the last one written, or the cursor's, into it. */
  const liftFor = (room: number): number => {
    const el = host?.querySelector<HTMLElement>(".xterm-screen");
    if (!term || !el) return 0;
    const b = term.buffer.active;
    const tall = el.clientHeight / term.rows;
    let last = term.rows - 1;
    // Empty rows under a shell's last line are what is let go of first; a full-screen program's rows are all its own.
    if (b.type === "normal") while (last > b.baseY + b.cursorY - b.viewportY && !b.getLine(b.viewportY + last)?.translateToString(true)) last--;
    return Math.max(0, Math.ceil((el.offsetTop + (last + 1) * tall - room) / tall - 0.01)) * tall;
  };
  const place = () => {
    if ((!lifted && !untrack(() => props.offline)) || !term?.element || !host?.clientHeight) return;
    const to = holding() ? liftFor(host.clientHeight) : 0;
    if (to === lifted) return;
    lifted = to;
    term.element.style.translate = to ? `0 ${-to}px` : "";
  };
  /** The pane fitted, and its size sent when it changed. */
  const fitNow = () => {
    if (!fitting.may || untrack(() => props.moving)) return;
    if (!term || !fit || !host || host.clientWidth === 0 || host.clientHeight === 0) return;
    place();
    if (holding()) return;
    const room = `${host.clientWidth} ${host.clientHeight} ${window.devicePixelRatio}`;
    if (room !== fitted) {
      const { cols, rows } = term;
      const on = finding ? term.getSelectionPosition() : undefined;
      try {
        fit.fit();
      } catch {
        return;
      }
      fitted = room;
      // xterm.js lets the selection go when the rows change, and Find, looking again from none, would go to the last match.
      if (on && term.rows !== rows && term.cols === cols) term.select(on.start.x, on.start.y, (on.end.y - on.start.y) * cols + on.end.x - on.start.x);
    }
    const want = sizeToSend(sent, { cols: term.cols, rows: term.rows });
    if (!want || !watch.on || !mayType()) return;
    sent = want;
    patchSession(node, id, want);
    void the().terminalResize({ node, terminalId: id, cols: want.cols, rows: want.rows }).catch(() => undefined);
  };
  let fitTimer: ReturnType<typeof setTimeout> | undefined;
  let fitFrame = 0;
  /** Fitted since its room began to change. */
  let first = false;
  const fitFirst = () => {
    cancelAnimationFrame(fitFrame);
    if (first) return;
    first = true;
    fitNow();
  };
  /**
   * At the first change, then once it has held still; once the deck stands still, while it slides. `laidOut`: the page
   * says so having laid itself out, and it is measured there and then (a new shell waits for its size). Else on the next
   * frame, unless that has been said by then: asked for sooner, the page is laid out once more for it.
   */
  const fitSoon = (laidOut = false) => {
    if (untrack(() => props.moving)) return;
    if (fitTimer !== undefined) clearTimeout(fitTimer);
    else {
      first = false;
      if (!laidOut) fitFrame = requestAnimationFrame(fitFirst);
    }
    if (laidOut) fitFirst();
    fitTimer = setTimeout(() => ((fitTimer = undefined), fitNow()), RESIZE_MS);
  };

  // Fitted once the typeface has loaded: measured before, its cells would be the fallback's.
  const takeFont = () => {
    const family = termFont();
    const face = `${termPx(100)}px ${family.split(",")[0]}`;
    // Here already (every terminal but the page's first): measured right as it opened, so nothing is measured again.
    if (term && document.fonts?.check?.(face, "0→")) {
      if (term.options.fontFamily === family) return;
      term.options.fontFamily = family;
      refit();
      return fitNow();
    }
    const again = () => {
      if (!term || termFont() !== family) return;
      // Measured again: xterm.js passes over an option set to what it already is, so it is set away and back.
      term.options.fontFamily = "monospace";
      term.options.fontFamily = family;
      // A sheet another pane still holds is come back to with the old letters on it. Emptied, it leaves what each pane
      // has on screen pointing at nothing, and xterm.js draws again only the one it was asked of: so all of them are.
      for (const t of onPage) t.clearTextureAtlas();
      refit();
      fitNow();
    };
    // As its letters come, and once more as its arrows do, a file of their own (design/fonts.css): xterm.js keeps each
    // letter as it first drew or measured it, so an arrow that came later would stay the system's, or push the rest of
    // its row off its columns.
    for (const c of ["0", "0→"]) void document.fonts?.load?.(face, c).then(again, () => undefined);
  };

  // Find marks the match it is on with the selection, which xterm.js paints over the match's own colour; the keyboard is
  // in the find bar then, or back in the shell. Blue while finding, or it reads as any other match, its word in the
  // ground's colour: the shell's own on that blue is hard to read.
  let finding = false;
  // Kept out of sight, it keeps the ground it had: Split put away and asked for again draws nothing over.
  const quiet = createMemo<boolean>((was) => (props.shown ? props.quiet : was === true));
  const colors = (): ITheme => {
    const t = termColors(props.mode, quiet(), terminalPalette());
    // Ended, nothing is typed into it: no cursor waits there.
    const on = findColors(props.mode, terminalPalette()).active;
    return { ...t, ...(finding ? { selectionBackground: on, selectionInactiveBackground: on, selectionForeground: t.background } : {}), ...(pane().exited ? { cursor: t.background } : {}) };
  };
  const markFinding = (on: boolean) => {
    if (finding === on || !term) return;
    finding = on;
    term.options.theme = colors();
  };

  type Mark = { marker: { isDisposed: boolean }; options: { backgroundColor?: string } };
  const markOf = (t: Terminal) => [...(t as unknown as { _core: { _decorationService: { decorations: Iterable<Mark> } } })._core._decorationService.decorations].filter((d) => !d.marker.isDisposed);
  /** What Find last looked for here, and its options as the add-on has them, in the colours of now. */
  let sought: { q: string; opts: Parameters<ViewApi["find"]>[1] } | null = null;
  const findOptions = (opts: Parameters<ViewApi["find"]>[1]) => {
    const marks = findColors(props.mode, terminalPalette());
    return {
      caseSensitive: opts.caseSensitive,
      regex: opts.regex,
      decorations: {
        matchBackground: marks.match,
        activeMatchBackground: marks.active,
        matchOverviewRuler: marks.lane,
        activeMatchColorOverviewRuler: marks.activeLane,
      },
    };
  };
  /** The matches marked again in the colours of now, on the one it was on and with nothing scrolled, as the add-on does
   *  it itself after a resize (its third argument is left out of its types). */
  const markAgain = () => {
    if (!finding || !search || !sought) return;
    search.clearDecorations();
    (search.findPrevious as (q: string, o: object, how: { noScroll: boolean }) => boolean).call(search, sought.q, { ...findOptions(sought.opts), incremental: true }, { noScroll: true });
  };

  /** The focus let go for the keyboard to go, and to be taken again in a moment (`allowLetters`). */
  let refocusing = false;
  const focus = () => {
    const ta = term?.textarea;
    // Taken again sooner, Chrome on Android never sees it let go, and its keys stay up over the deck.
    if (!ta || document.activeElement === ta || refocusing) return;
    // The page never scrolls to it: the shell stands where it stands.
    ta.focus({ preventScroll: true });
  };
  let keysGone: ReturnType<typeof setTimeout> | undefined;
  /** The keyboard kept away with the focus still here (`on` false), or let come again. */
  const allowLetters = (on: boolean) => {
    if (keysGone !== undefined) clearTimeout(keysGone);
    keysGone = undefined;
    refocusing = false;
    const ta = term?.textarea;
    if (!term || !ta) return;
    // With no keyboard to say so, the cursor still says where the keys go.
    const style = on ? "outline" : "bar";
    if (term.options.cursorInactiveStyle !== style) term.options.cursorInactiveStyle = style;
    if (on) return ta.removeAttribute("inputmode");
    ta.inputMode = "none";
    const letGo = () => {
      keysGone = undefined;
      if (document.activeElement !== ta) return;
      refocusing = true;
      ta.blur();
      keysGone = setTimeout(() => {
        keysGone = undefined;
        refocusing = false;
        // Its own still: nothing else was given the focus meanwhile.
        if (term?.textarea === ta && ta.inputMode === "none" && (document.activeElement === document.body || !document.activeElement)) ta.focus({ preventScroll: true });
      }, REFOCUS_MS);
    };
    // iOS sends its keys away for the attribute alone, the focus kept; Chrome on Android never does (both seen on
    // devices, 2026-12-27), and any other that does not is found out a moment later.
    if (/Android/.test(navigator.userAgent)) return letGo();
    keysGone = setTimeout(() => document.documentElement.dataset.uKb !== undefined && letGo(), KEYS_GONE_MS);
  };
  let touch: ReturnType<typeof onTouch> | null = null;
  let gl: WebglAddon | null = null;
  let glGone: ReturnType<typeof setTimeout> | undefined;
  /**
   * Runs `end`, which takes what WebGL drew with away, and gives its context up at once: left to be collected, it counts
   * against the few a page may have, and the browser takes the oldest, which may be one on screen.
   */
  const withoutGl = (end: () => void) => {
    const drawn = gl ? [...(host?.querySelectorAll<HTMLCanvasElement>(".xterm-screen canvas") ?? [])] : [];
    gl = null;
    end();
    // The layer links are drawn on is a canvas too, with a context of another kind (null here).
    for (const c of drawn) c.getContext("webgl2")?.getExtension("WEBGL_lose_context")?.loseContext();
  };
  /** What the page draws it with was made out of sight, and has not been shown since. */
  let unmeasured = untrack(() => !props.shown);
  /** Drawn by the page from here on: by sheets of its own, in cells of another width than WebGL's. */
  const byPage = () => {
    if (!term) return;
    if (host) steadySheets(host);
    refit();
    if (untrack(() => props.shown)) fitSoon();
    else unmeasured = true;
  };
  /** WebGL on a desktop; WebKit's touch devices keep the DOM renderer, as does a pane whose context was lost. */
  const drawByGl = (on: boolean) => {
    if (!term || on === !!gl || isAppleTouch()) return;
    const was = gl;
    if (!on) {
      withoutGl(() => was?.dispose());
      return byPage();
    }
    try {
      const made = new WebglAddon();
      made.onContextLoss(() => {
        if (gl === made) gl = null;
        made.dispose();
        byPage();
      });
      term.loadAddon(made);
      gl = made;
    } catch {
      // No WebGL2 here: the DOM renderer draws it. Made while the pane was out of sight it measured every letter as
      // nothing: measured again, the first time it is shown.
      if (!unmeasured) return;
      unmeasured = false;
      const family = term.options.fontFamily;
      term.options.fontFamily = "monospace";
      term.options.fontFamily = family;
    }
  };
  const rowsText = (): string => {
    if (!term) return "";
    const b = term.buffer.active;
    let out = "";
    for (let i = 0; i < term.rows; i++) {
      const l = b.getLine(b.viewportY + i);
      if (!l) break;
      if (i > 0 && !l.isWrapped) out += "\n";
      out += l.translateToString(!b.getLine(b.viewportY + i + 1)?.isWrapped);
    }
    return out.replace(/\s+$/, "");
  };

  /** Words being pasted: a single character of them is no key, and takes no modifier held for one. */
  let pasting = false;
  const pasteWords = (text: string) => {
    pasting = true;
    try {
      term?.paste(text);
    } finally {
      pasting = false;
    }
  };
  /** A key of the screen's own: the line it is typed on is in sight, as xterm.js has it for one of its own keys. */
  const typeKeys = (keys: string) => {
    if (mayType()) (touch?.stop(), term?.scrollToBottom());
    type(textBytes(keys));
  };

  const api: ViewApi = {
    focus,
    letters: () => {
      allowLetters(true);
      const ta = term?.textarea;
      // Android brings no keys for the attribute alone: the focus let go and taken again, inside the press.
      ta?.blur();
      ta?.focus({ preventScroll: true });
    },
    find(q, opts, back) {
      if (!search) return;
      const o = findOptions(opts);
      sought = { q, opts };
      if (!q) return void (search.clearDecorations(), markFinding(false));
      // Its colours given only where there is a match to show in them: another theme has every row drawn again.
      markFinding(back ? search.findPrevious(q, o) : search.findNext(q, o));
    },
    clearFind: () => ((sought = null), search?.clearDecorations(), markFinding(false)),
    send: (keys, mods = NO_MODS) => typeKeys(withModifiers(keys, mods)),
    press(name, mods = NO_MODS) {
      if (mods.shift && (name === "PgUp" || name === "PgDn")) return term?.scrollPages(name === "PgUp" ? -1 : 1);
      typeKeys(keyBytes(name, !!term?.modes.applicationCursorKeysMode, mods));
    },
    waiting: () => unanswered,
    async paste() {
      const got = await readClipboardText();
      if (!got.ok) props.onPasteFailed?.(got.reason);
      else pasteWords(got.text);
      if (untrack(() => props.letters)) focus();
    },
    pasteText: pasteWords,
    clear: () => term?.clear(),
    selection: () => term?.getSelection() ?? "",
    selectAll: () => term?.selectAll(),
    // None: xterm.js would draw every row again all the same.
    clearSelection: () => void (term?.hasSelection() && term.clearSelection()),
    screenText: rowsText,
    slides(by) {
      const el = host?.querySelector<HTMLElement>(".xterm-screen");
      if (!term?.element || !host || !el) return null;
      const room = host.clientHeight - (by ?? 0);
      const at = { x: term.element, from: lifted };
      if (holding()) return { ...at, to: liftFor(room) };
      const b = term.buffer.active;
      const tall = el.clientHeight / term.rows;
      // Up: only as far as the line the cursor is on needs.
      if (by !== null) return { ...at, to: Math.max(0, Math.min(by, el.offsetTop + (b.baseY + b.cursorY + 1 - b.viewportY) * tall - room)) };
      // Down: its shell on the last of its rows, it takes back as many from its scrollback as there is room for.
      if (b.cursorY !== term.rows - 1 || !fitting.may) return { ...at, to: 0 };
      const more = (fit?.proposeDimensions()?.rows ?? 0) - term.rows;
      return { ...at, to: -Math.max(0, Math.min(more, b.viewportY)) * tall };
    },
    reconnect: () => the().terminalRetry({ node, terminalId: id }),
  };

  /** xterm.js's own field, as a screen reader names it. */
  const inputSays = () => t("terminal.view.input");
  const nameInput = (says: string) => term?.textarea?.setAttribute("aria-label", says);

  onSettled(() => {
    if (!host) return;
    const t = new Terminal({
      allowProposedApi: true,
      fontFamily: termFont(),
      fontSize: termPx(untrack(() => props.fontPct)),
      lineHeight: 1.2,
      letterSpacing: 0,
      cursorBlink: true,
      cursorStyle: "bar",
      cursorInactiveStyle: "outline",
      scrollback: 10_000,
      macOptionIsMeta: true,
      rightClickSelectsWord: true,
      drawBoldTextInBrightColors: false,
      // Kept on the DOM renderer too: left out, a scrolled frame took as long (27 to 32ms either way, a processor slowed
      // four times; `test/terminal-v3-bench.mjs`), and a program's own colours would be as faint as it asked.
      minimumContrastRatio: 4.5,
      theme: untrack(colors),
      // A link a program names (OSC 8) may read as another address than its own: its own is said while it is pointed at.
      linkHandler: {
        activate: (_e, uri) => openLink(uri),
        hover: (_e, uri) => void (host && (host.title = uri)),
        leave: () => void host?.removeAttribute("title"),
      },
    });
    term = t;
    fit = new FitAddon();
    search = new SearchAddon();
    t.loadAddon(fit);
    t.loadAddon(search);
    t.loadAddon(new WebLinksAddon((_e, uri) => openLink(uri)));
    const uni = new Unicode11Addon();
    t.loadAddon(uni);
    t.unicode.activeVersion = "11";
    search.onDidChangeResults((r) => {
      // Looked for again as it says more: the first match may come only then, or the last one go.
      if (sought?.q) markFinding(r.resultCount > 0);
      props.onFindResults?.({ index: r.resultIndex, count: r.resultCount });
    });
    t.open(host);
    onPage.add(t);
    steadySheets(host);
    const blink = blinking(host, () => !gl && untrack(() => props.shown));
    const drew = t.onRender(blink.drawn);
    if (untrack(() => props.shown)) drawByGl(true);
    const unmute = muteHostQueries(t.parser);
    const uncopy = takeCopies(
      t.parser,
      // Never from a pane kept out of sight, or beside the one in use: what it copied would be found by surprise.
      () => untrack(() => props.shown && props.active) && !replay.running && mayType(),
      (words) => void copyText(words, true),
    );
    // The keys the screen takes (find, the palette, copy and paste off Apple); every other key is the shell's.
    t.attachCustomKeyEventHandler((e) => {
      if (e.type !== "keydown") return true;
      const mod = props.apple ? e.metaKey && !e.ctrlKey : e.ctrlKey && e.shiftKey && !e.metaKey;
      const k = e.key.toLowerCase();
      if (mod && !e.altKey && k === "f" && (props.apple ? !e.shiftKey : true)) {
        e.preventDefault();
        props.onFindKey?.();
        return false;
      }
      if (!props.apple && mod && k === "k") {
        e.preventDefault();
        props.onPaletteKey?.();
        return false;
      }
      if (!props.apple && mod && k === "c") {
        const sel = t.getSelection();
        if (sel) void copyText(sel);
        e.preventDefault();
        return false;
      }
      if (!props.apple && mod && k === "v") {
        e.preventDefault();
        void api.paste();
        return false;
      }
      // ⌘ chords are the app's on an Apple device (⌘K, ⌘1–9, ⌘[): xterm.js sends none of them.
      return true;
    });
    const typed = t.onData((d) => {
      let data = replay.running ? typedOnly(d) : stripHostReplies(d);
      if (!data) return;
      // One key's worth: words an input method hands over whole, and a paste, are typed as they are.
      if (props.takeMods && !pasting && [...data].length === 1) {
        const held = props.takeMods();
        if (anyMod(held)) data = withModifiers(data, held);
      }
      type(textBytes(data));
    });
    // The browser's own Paste (a key, a menu): xterm.js hears it after this, in the same turn.
    const pasted = () => {
      pasting = true;
      setTimeout(() => (pasting = false));
    };
    host.addEventListener("paste", pasted, true);
    const selected = t.onSelectionChange(() => props.onSelection?.(t.getSelection()));
    const typedBytes = t.onBinary((d) => type(binaryBytes(d)));
    nameInput(untrack(inputSays));
    if (!untrack(() => props.letters)) allowLetters(false);

    const wrote = untrack(() => ({ cols: props.session.cols, rows: props.session.rows }));
    if (wrote.cols > 1 && wrote.rows > 0) t.resize(wrote.cols, wrote.rows);
    // xterm.js refuses more once 50 MB wait to be drawn (a hidden tab draws slowly): what it refused is missed, so once
    // it has caught up its screen is drawn again from what is kept.
    let missed = false;
    const write = (data: Uint8Array | string, drawn?: () => void) => {
      try {
        t.write(data, drawn);
      } catch {
        missed = true;
      }
    };
    // Being watched again after the line or its machine was away: what comes was said meanwhile, not now.
    let resuming = false;
    /** Output from before is all given: once it is drawn, what comes is said now, and the pane may be fitted. */
    const endReplay = () => replay.end((drawn) => write("", drawn), () => (fitting.allow(), fitNow()));
    /** Output from before is held up: fitted without it, as a pane that stayed is. What comes is from before all the same. */
    const fitLate = () => write("", () => (fitting.allow(), fitNow()));
    const heard = (k: HeldEvent) => {
      if (k.kind === "over") {
        // Ended and let go of: all it said is given, and no `resubscribed` follows.
        resuming = false;
        if (now.catching) stand({ ...now, catching: false });
        return endReplay();
      }
      stand(paneAfter(now, k));
      fitting.heard(k.kind, fitLate);
      if (k.kind === "data") write(fromBase64(k.data_b64));
      else if (k.kind === "output") write(k.bytes);
      else if (k.kind === "exit") patchSession(node, id, { exited: true, busy: false, exit_code: k.exit_code });
      else if (k.kind === "status") {
        // A status is how it stands now, whole: no foreground program said is none (the shell's own name again).
        patchSession(node, id, { busy: k.busy, exited: k.exited, program: k.program, ...(k.cwd ? { cwd: k.cwd } : {}), title: k.title });
      } else if (k.kind === "lagged") {
        // The node's whole window comes again from the start, on a screen reset in turn: at once, what xterm.js has not
        // drawn yet would be drawn over it.
        replay.begin();
        write(RESET);
      } else if (k.kind === "resubscribing") {
        resuming = true;
        replay.begin();
      } else if (k.kind === "resubscribed") {
        resuming = false;
        watch.on = true;
        putSession(k.session);
        endReplay();
        // Watched again from another size, maybe: said again.
        sent = null;
        fitSoon();
      } else if (k.kind === "input_refused") {
        if (k.viewer_id === viewer.id && !k.reason.includes(REMOTE_OFF) && !now.exited) props.onInputLost?.();
      } else if (k.kind === "gone") watch.over(k.reason);
    };
    const hold = terminals().hold(node, id, heard);
    resuming ||= hold.resuming;
    // Put back while what it missed is still to come: that is waited for, as any output from before is, but not for as
    // long as its machine may be away.
    fitting.held(hold, fitLate);
    if (hold.catchingUp || hold.waiting) stand({ ...now, catching: hold.catchingUp, offline: hold.waiting });
    const caughtUp = t.onWriteParsed(() => {
      if (!missed) return;
      missed = false;
      replay.begin();
      write(RESET);
      hold.again();
      if (!now.catching && !resuming) endReplay();
    });
    hold.ready.then(
      (info) => {
        if (!term) return;
        watch.on = true;
        // Its size as its node has it: sent again only when this pane's is another. Held already by another screen (or
        // a moment ago), what that subscribe said is old: the list has it as it stands, and this pane says its own size.
        if (hold.first) {
          sent = { cols: info.cols, rows: info.rows };
          putSession(info);
        }
        if (info.exited && !now.exited) stand({ ...now, exited: { code: info.exit_code ?? null } });
        // Lagging or being watched again, more of it is still to come: `resubscribed` ends it.
        if (!now.catching && !resuming) endReplay();
      },
      (err: unknown) => {
        if (!term) return;
        const reason = reasonOf(err);
        stand(watch.refused(now, reason));
        if (isGone(reason)) return watch.over(reason);
        // For now: the client asks again on its own, and says `resubscribed`.
        fitting.allow();
        fitNow();
      },
    );

    // Not on screen it has no size, and none is asked for: fitted as it is shown.
    const ro = new ResizeObserver(() => void ((host?.clientWidth ?? 0) > 0 && (place(), fitSoon(true))));
    ro.observe(host);
    takeFont();
    fitNow();
    props.onApi?.(api, true);
    // The tests' window on what it shows, whichever renderer drew it (`__PILL_TEST__` alone): its lines, and the ANSI
    // colour a word was drawn in.
    const testing = (globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__ === true;
    const tkey = `${node}/${id}`;
    if (testing) {
      const g = globalThis as unknown as { __pillTerminals?: Record<string, unknown> };
      const lines = () => {
        const b = t.buffer.active;
        const out: string[] = [];
        for (let i = 0; i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? "");
        return out;
      };
      (g.__pillTerminals ??= {})[tkey] = {
        lines,
        text: () => lines().join("\n"),
        /** The first line on screen, and the last it can scroll to. */
        scroll: () => ({ at: t.buffer.active.viewportY, end: t.buffer.active.baseY }),
        // Its screen's own canvas: the glyphs' scratch one, which every pane drawn by WebGL shares, stands in whichever drew last.
        renderer: () => (host?.querySelector(".xterm-screen canvas") ? "webgl" : "dom"),
        size: () => {
          const r = host?.getBoundingClientRect();
          const cell = (t as unknown as { _core?: { _renderService?: { dimensions?: { css?: { cell?: { width?: number; height?: number } } } } } })._core?._renderService?.dimensions?.css?.cell;
          return { cols: t.cols, rows: t.rows, w: Math.round(r?.width ?? 0), h: Math.round(r?.height ?? 0), cellW: cell?.width ?? 0, cellH: cell?.height ?? 0, sent, subscribed: watch.on, font: t.options.fontFamily };
        },
        viewer: () => ({ id: viewer.id, last: viewer.last() }),
        replaying: () => replay.running,
        /** What Find marked in it, on screen or not; xterm.js may keep one let go of in its list (on no line, never drawn). */
        marks: () => markOf(t).length,
        /** The colours those marks are in. */
        markColors: () => [...new Set(markOf(t).map((d) => d.options.backgroundColor))],
        /** What is selected, and the colours it is drawn in. */
        selected: () => ({ text: t.getSelection(), ground: t.options.theme?.selectionInactiveBackground, focused: t.options.theme?.selectionBackground, word: t.options.theme?.selectionForeground }),
        fgOf: (word: string) => {
          // From the bottom: the newest the word was drawn (its command line, typed above, is in the default colour).
          const b = t.buffer.active;
          for (let i = b.length - 1; i >= 0; i--) {
            const line = b.getLine(i);
            const at = line?.translateToString(true).indexOf(word) ?? -1;
            if (line && at >= 0) {
              const cell = line.getCell(at);
              return cell ? { mode: cell.isFgPalette() ? "palette" : cell.isFgRGB() ? "rgb" : "default", color: cell.getFgColor() } : null;
            }
          }
          return null;
        },
      };
    }

    const el = host;
    const finger = (touch = onTouch(t, el));

    return () => {
      if (testing) delete (globalThis as unknown as { __pillTerminals?: Record<string, unknown> }).__pillTerminals?.[tkey];
      props.onApi?.(api, false);
      flushBurst();
      finger.dispose();
      touch = null;
      drew.dispose();
      blink.stop();
      el.removeEventListener("paste", pasted, true);
      if (glGone !== undefined) clearTimeout(glGone);
      selected.dispose();
      if (keysGone !== undefined) clearTimeout(keysGone);
      if (fitTimer !== undefined) clearTimeout(fitTimer);
      cancelAnimationFrame(fitFrame);
      fitting.clearLate();
      ro.disconnect();
      hold.release();
      typed.dispose();
      typedBytes.dispose();
      unmute();
      uncopy();
      caughtUp.dispose();
      watch.leave();
      term = null;
      fit = null;
      search = null;
      onPage.delete(t);
      withoutGl(() => t.dispose());
    };
  });

  /**
   * Runs `fn` as `value` changes, never for the same one again. An effect of Solid 2 runs each time anything it read is
   * written, the same or not, and what is read here follows the list of terminals, written at every resize and status:
   * the focus was taken again, and a phone's keyboard with it, each time the shell was told a size.
   */
  const onChange = <T,>(value: () => T, fn: (now: T) => void, opts?: { defer: true }) => createEffect(createMemo(value), (now) => fn(now), opts);
  // The page's mode, the pane the keyboard is in, whether it ended, and the member's type size, as they change.
  onChange(
    () => `${props.mode} ${quiet()} ${!!pane().exited} ${terminalPalette().id} ${paletteKey()}`,
    () => {
      if (term) term.options.theme = untrack(colors);
    },
  );
  onChange(
    () => `${props.mode} ${terminalPalette().id} ${paletteKey()}`,
    () => untrack(markAgain),
    { defer: true },
  );
  // Remote commands turned on again: what its machine refused before is no word on now, and its size is said again.
  onChange(
    () => props.canType,
    (can) => {
      if (!can) return;
      stand({ ...now, refusedOff: false });
      sent = null;
      fitSoon();
    },
  );
  onChange(
    () => props.fontPct,
    (pct) => {
      if (!term) return;
      term.options.fontSize = termPx(pct);
      refit();
      fitSoon();
    },
  );
  onChange(inputSays, nameInput, { defer: true });
  // Another typeface for code: its cells may be another width (the system's own is).
  onChange(
    () => prefsInForce().code_font,
    () => takeFont(),
    { defer: true },
  );
  // Shown again: its rows as they stand and its size now, with nothing written again; then the keyboard's. Its size is
  // said whatever was said before: another device that showed it since has given its shell its own.
  onChange(
    () => props.shown,
    (on) => {
      if (glGone !== undefined) clearTimeout(glGone);
      glGone = undefined;
      if (on) {
        drawByGl(true);
        sent = null;
        refit();
        return fitSoon();
      }
      touch?.stop();
      // Left looking, it would be searched again at each word it says, unseen, and be marked as a match came, Find long
      // closed. The match it was on is a selection.
      const marked = finding;
      if (sought?.q) api.clearFind();
      if (marked) api.clearSelection();
      glGone = setTimeout(() => ((glGone = undefined), drawByGl(false)), GL_KEPT_MS);
    },
    { defer: true },
  );
  onChange(
    () => props.active && props.shown,
    (on) => {
      if (on) requestAnimationFrame(focus);
    },
  );
  // The deck where it was going: fitted to the room that leaves, in the frame that lets go of what slid (`Foot.tsx`), or
  // its rows stood where they were before for one.
  onChange(
    () => !!props.moving,
    (on) => void (on || (place(), fitSoon(true))),
    { defer: true },
  );
  // The line back, and the bar gone with it: the room it had, and its size said again (`resubscribed`).
  onChange(
    () => !!props.offline,
    () => (place(), fitSoon(true)),
    { defer: true },
  );
  onChange(
    () => props.letters,
    (on) => allowLetters(on),
    { defer: true },
  );

  const exit = () => {
    const x = pane().exited;
    return x ? exitOf(x) : null;
  };
  /** How it stands now, the one thing that matters most: its token, a quieter one beside it, and what to do. */
  const stands = (): { icon: string; tone?: "fault" | "busy"; word: string; more?: string; act?: { word: string; run?: () => void } } | null => {
    const p = pane();
    // Ended, its foot says how; its machine, or its place there, going away since changes nothing of it.
    if (p.exited) return null;
    if (p.gone !== null) return { icon: "i-fault", tone: "fault", word: wordOf(p.gone, t("terminal.reason.unavailable")), ...(p.gone.includes(NODE_TOO_OLD) ? { act: { word: t("terminal.screen.updates"), run: props.onUpdates } } : {}) };
    if (p.catching) return { icon: "i-loop", tone: "busy", word: t("terminal.view.catchingUp") };
    if (p.offline) return { icon: "i-pulse", tone: "busy", word: t("terminal.view.reconnecting") };
    if (watchOnly()) return { icon: "i-lock", word: t("terminal.view.watchOnly"), more: t("terminal.reason.remoteOff"), act: { word: t("terminal.screen.turnOn"), run: props.onRemoteSettings } };
    return null;
  };
  return (
    <div
      class="tm-view"
      style={{ "--tm-ground": termGround(props.mode, quiet(), terminalPalette()) }}
      data-active={props.active ? "" : undefined}
      data-node={node}
      data-terminal={id}
      onPointerDown={() => props.onActive?.()}
      onFocusIn={() => props.onActive?.()}
    >
      <div class="tm-x" ref={(el) => (host = el)} />
      <Show when={stands()}>
        {(s) => (
          <div class="tm-strip" role="status" data-tone={s().tone}>
            <Ic i={s().icon} class="u-ic" />
            <span>{s().word}</span>
            <Show when={s().more}>{(m) => <span class="tm-strip-q">{m()}</span>}</Show>
            <Show when={s().act?.run && s().act}>
              {(a) => (
                <button type="button" class="tm-pill" onClick={() => a().run?.()}>
                  {a().word}
                </button>
              )}
            </Show>
          </div>
        )}
      </Show>
      <Show when={pane().exited}>
        <div class="tm-exit">
          <span class="tm-exit-w" role="status" data-tone={exit()?.clean ? undefined : "fault"}>
            <Ic i={exit()?.icon ?? "i-term"} class="u-ic" />
            <span class="num">{exit()?.word}</span>
          </span>
          <button type="button" class="tm-pill" data-pri="" onClick={() => props.onRestart?.()}>
            {t("terminal.screen.restart")}
          </button>
          <button type="button" class="tm-pill" onClick={() => props.onClose?.()}>
            {t("terminal.screen.close")}
          </button>
        </div>
      </Show>
    </div>
  );
}
