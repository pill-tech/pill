// One terminal on screen (xterm.js 6): its output as its node sends it, what is typed sent back in order, its size
// kept with its pane's. A pane of the Terminal's screen; the same terminal in two panes is one subscription
// (`registry.ts`).
//
// - Drawn by WebGL on a desktop, DOM on iOS and iPadOS (WebKit's WebGL loses its context under memory pressure, and
//   the DOM renderer is the one Safari and the app's web view draw well); a lost WebGL context falls back to the DOM.
// - What is typed: xterm.js's own answers to the host's queries are never sent (`hostReplies.ts`), nor anything it says
//   by itself while output from before is drawn again (`replay.ts`); the rest goes as base64 pieces numbered from 1 by
//   this screen's `viewer_id` (`input.ts`). A program may copy to the clipboard, never read it (`clipboard.ts`).
// - Its size: fitted to the pane a moment after the pane stops changing (`RESIZE_MS`), sent only when its columns or
//   rows changed and it can be drawn at all.
// - How it stands, as one pill of tokens at its top end (never sentences), the most telling alone: Update needed (its
//   node too old), Catching up (lagged, until watched again), Reconnecting (its machine away), Watch only (remote
//   commands off on its machine: watched and closable, never typed into). Ended, Exited 0 (Closed, where closed elsewhere) with Restart and Close stand
//   at its foot, its output kept to read and copy.
// - Beside another in Split, the one without the keyboard stands on a quieter ground (`theme.ts` `termGround`).

import { Show, createEffect, createSignal, onSettled, untrack } from "solid-js";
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
import { the } from "../sync";
import { Ic } from "../ui";
import { takeCopies } from "./clipboard";
import { muteHostQueries, stripHostReplies, typedOnly } from "./hostReplies";
import { ViewerInput, arrowKey, binaryBytes, fromBase64, inputPieces, sizeToSend, textBytes, withModifiers } from "./input";
import { Watch, exitOf, paneAfter, paneOf } from "./pane";
import type { Pane } from "./pane";
import { NODE_TOO_OLD, REMOTE_OFF, isGone, reasonOf, wordOf } from "./reasons";
import { Replay } from "./replay";
import { patchSession, putSession } from "./sessions";
import { findColors, termColors, termFont, termGround, termPx } from "./theme";
import { terminals } from "./live";
import type { HeldEvent } from "./registry";
import { paletteKey, terminalPalette } from "../appearance/active";
import { prefsInForce } from "../appearance/store";

/** How long a pane's size is still before it is fitted and sent. */
export const RESIZE_MS = 100;
/** How long a pane put back waits for what its terminal missed before it is fitted without it. */
const MISSED_MS = 1000;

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
  focus(): void;
  find(q: string, opts: { caseSensitive: boolean; regex: boolean }, back?: boolean): void;
  clearFind(): void;
  send(keys: string): void;
  paste(): Promise<void>;
  clear(): void;
  /** The arrows as the terminal reads them now: application mode (`less`, `vim`) or not, with Ctrl or Alt held. */
  arrow(name: "Up" | "Down" | "Left" | "Right", mods: { ctrl: boolean; alt: boolean }): string;
  selection(): string;
}

/** iOS and iPadOS, the app's web view or Safari (an iPad says it is a Mac, with a touch screen). */
export function isAppleTouch(nav: { userAgent: string; maxTouchPoints?: number } = navigator): boolean {
  return /iPhone|iPad|iPod/.test(nav.userAgent) || (/Macintosh/.test(nav.userAgent) && (nav.maxTouchPoints ?? 0) > 1);
}

export function TerminalView(props: {
  session: TerminalSessionInfo;
  /** Its machine lets it be typed into (remote commands on, or a sandbox). */
  canType: boolean;
  mode: "ink" | "paper";
  fontPct: number;
  /** The pane the keyboard is in. */
  active: boolean;
  /** Sticky Ctrl and Alt from the touch bar, taken by the next key typed. */
  sticky?: () => { ctrl: boolean; alt: boolean };
  onStickyUsed?: () => void;
  onActive?: () => void;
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
    if (p !== now) setPane((now = p));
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
    mayFit = true;
    fitNow();
    props.onGone?.(reason);
  });

  /** Bytes typed into the terminal, in pieces, numbered in order. */
  const type = (bytes: Uint8Array) => {
    if (!bytes.length || !mayType()) return;
    for (const dataB64 of inputPieces(bytes)) {
      the()
        .terminalInput({ node, terminalId: id, viewerId: viewer.id, seq: viewer.next(), dataB64 })
        .catch((err: unknown) => {
          const reason = reasonOf(err);
          if (!term || now.exited || isGone(reason)) return;
          if (reason.includes(REMOTE_OFF)) stand({ ...now, refusedOff: true });
          else props.onInputLost?.();
        });
    }
  };

  // What its node kept is drawn first at the size it was written for, and only then fitted to this pane, so xterm.js
  // wraps its lines again itself. Written straight into a narrower pane, a prompt the shell had drawn over in place
  // (each time its window changed) wrapped onto a second row and was left behind, once for each redraw.
  let mayFit = false;
  /** The pane fitted, and its size sent when it changed. */
  const fitNow = () => {
    if (!mayFit) return;
    if (!term || !fit || !host || host.clientWidth === 0 || host.clientHeight === 0) return;
    try {
      fit.fit();
    } catch {
      return;
    }
    const want = sizeToSend(sent, { cols: term.cols, rows: term.rows });
    if (!want || !watch.on || !mayType()) return;
    sent = want;
    patchSession(node, id, want);
    void the().terminalResize({ node, terminalId: id, cols: want.cols, rows: want.rows }).catch(() => undefined);
  };
  let fitTimer: ReturnType<typeof setTimeout> | undefined;
  const fitSoon = () => {
    if (fitTimer !== undefined) clearTimeout(fitTimer);
    fitTimer = setTimeout(() => ((fitTimer = undefined), fitNow()), RESIZE_MS);
  };

  // Fitted once the typeface has loaded: measured before, its cells would be the fallback's.
  const takeFont = () => {
    const family = termFont();
    void document.fonts?.load?.(`${termPx(100)}px ${family.split(",")[0]}`).then(() => {
      if (!term || termFont() !== family) return;
      // Measured again: xterm.js passes over an option set to what it already is, so it is set away and back.
      term.options.fontFamily = "monospace";
      term.options.fontFamily = family;
      fitNow();
    }, () => undefined);
  };

  // Find marks the match it is on with the selection, which xterm.js paints over the match's own colour; the keyboard is
  // in the find bar then, so it is the unfocused selection's colour that shows. Blue while finding, or it reads as any
  // other match.
  let finding = false;
  const colors = (): ITheme => {
    const t = termColors(props.mode, !props.active, terminalPalette());
    // Ended, nothing is typed into it: no cursor waits there.
    return { ...t, ...(finding ? { selectionInactiveBackground: findColors(props.mode, terminalPalette()).active } : {}), ...(pane().exited ? { cursor: t.background } : {}) };
  };
  const markFinding = (on: boolean) => {
    if (finding === on || !term) return;
    finding = on;
    term.options.theme = colors();
  };

  const api: ViewApi = {
    focus: () => term?.focus(),
    find(q, opts, back) {
      if (!search) return;
      markFinding(!!q);
      const marks = findColors(props.mode, terminalPalette());
      const o = {
        caseSensitive: opts.caseSensitive,
        regex: opts.regex,
        decorations: {
          matchBackground: marks.match,
          activeMatchBackground: marks.active,
          matchOverviewRuler: marks.lane,
          activeMatchColorOverviewRuler: marks.activeLane,
        },
      };
      if (!q) return search.clearDecorations();
      if (back) search.findPrevious(q, o);
      else search.findNext(q, o);
    },
    clearFind: () => (search?.clearDecorations(), markFinding(false)),
    send: (keys) => type(textBytes(keys)),
    async paste() {
      try {
        const text = await navigator.clipboard.readText();
        if (text) term?.paste(text);
      } catch {
        // No clipboard here (no permission, an insecure page): nothing pasted.
      }
      term?.focus();
    },
    clear: () => term?.clear(),
    arrow: (name, mods) => arrowKey(name, !!term?.modes.applicationCursorKeysMode, mods),
    selection: () => term?.getSelection() ?? "",
  };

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
    search.onDidChangeResults((r) => props.onFindResults?.({ index: r.resultIndex, count: r.resultCount }));
    t.open(host);
    // WebGL on a desktop; WebKit's touch devices keep the DOM renderer. A lost context goes back to the DOM.
    if (!isAppleTouch()) {
      try {
        const gl = new WebglAddon();
        gl.onContextLoss(() => gl.dispose());
        t.loadAddon(gl);
      } catch {
        // No WebGL2 here: the DOM renderer draws it.
      }
    }
    const unmute = muteHostQueries(t.parser);
    const uncopy = takeCopies(
      t.parser,
      () => !replay.running && mayType(),
      (words) => void navigator.clipboard?.writeText(words).catch(() => undefined),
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
        if (sel) void navigator.clipboard?.writeText(sel).catch(() => undefined);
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
      const s = props.sticky?.();
      if (s && (s.ctrl || s.alt) && data.length === 1) {
        data = withModifiers(data, s);
        props.onStickyUsed?.();
      }
      type(textBytes(data));
    });
    const typedBytes = t.onBinary((d) => type(binaryBytes(d)));
    t.textarea?.setAttribute("aria-label", "Terminal input");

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
    const endReplay = () => replay.end((drawn) => write("", drawn), () => ((mayFit = true), fitNow()));
    const heard = (k: HeldEvent) => {
      if (k.kind === "over") {
        // Ended and let go of: all it said is given, and no `resubscribed` follows.
        resuming = false;
        if (now.catching) stand({ ...now, catching: false });
        return endReplay();
      }
      stand(paneAfter(now, k));
      if (k.kind === "data") write(fromBase64(k.data_b64));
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
    // Put back, what it missed may be still to come, or be asked for again before what was kept is drawn: that is waited
    // for, as any output from before is, but not for as long as its machine may be away. Fitted then as a pane that
    // stayed is; it is drawn as from before all the same.
    const late = !hold.first ? setTimeout(() => !mayFit && write("", () => ((mayFit = true), fitNow())), MISSED_MS) : undefined;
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
        mayFit = true;
        fitNow();
      },
    );

    const ro = new ResizeObserver(() => fitSoon());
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
        renderer: () => (host?.querySelector("canvas") ? "webgl" : "dom"),
        size: () => {
          const r = host?.getBoundingClientRect();
          const cell = (t as unknown as { _core?: { _renderService?: { dimensions?: { css?: { cell?: { width?: number; height?: number } } } } } })._core?._renderService?.dimensions?.css?.cell;
          return { cols: t.cols, rows: t.rows, w: Math.round(r?.width ?? 0), h: Math.round(r?.height ?? 0), cellW: cell?.width ?? 0, cellH: cell?.height ?? 0, sent, subscribed: watch.on, font: t.options.fontFamily };
        },
        viewer: () => ({ id: viewer.id, last: viewer.last() }),
        replaying: () => replay.running,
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

    // A finger's scroll through what scrolled off (DOM renderer on touch screens: its rows, a line at a time).
    let touchY: number | null = null;
    let carry = 0;
    const onTouchStart = (e: TouchEvent) => (touchY = e.touches.length === 1 ? e.touches[0]!.clientY : null);
    const onTouchMove = (e: TouchEvent) => {
      if (touchY === null || e.touches.length !== 1 || t.buffer.active.type === "alternate") return;
      const y = e.touches[0]!.clientY;
      const line = Math.max(8, (host?.clientHeight ?? 0) / Math.max(1, t.rows));
      carry += touchY - y;
      touchY = y;
      const n = Math.trunc(carry / line);
      if (n) {
        carry -= n * line;
        t.scrollLines(n);
      }
      e.preventDefault();
    };
    const onTouchEnd = () => ((touchY = null), (carry = 0));
    host.addEventListener("touchstart", onTouchStart, { passive: true });
    host.addEventListener("touchmove", onTouchMove, { passive: false });
    host.addEventListener("touchend", onTouchEnd, { passive: true });

    return () => {
      if (testing) delete (globalThis as unknown as { __pillTerminals?: Record<string, unknown> }).__pillTerminals?.[tkey];
      props.onApi?.(api, false);
      host?.removeEventListener("touchstart", onTouchStart);
      host?.removeEventListener("touchmove", onTouchMove);
      host?.removeEventListener("touchend", onTouchEnd);
      if (fitTimer !== undefined) clearTimeout(fitTimer);
      if (late !== undefined) clearTimeout(late);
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
      t.dispose();
    };
  });

  // The page's mode, the pane the keyboard is in, whether it ended, and the member's type size, as they change.
  createEffect(
    () => `${props.mode} ${props.active} ${!!pane().exited} ${terminalPalette().id} ${paletteKey()}`,
    () => {
      if (term) term.options.theme = untrack(colors);
    },
  );
  // Remote commands turned on again: what its machine refused before is no word on now, and its size is said again.
  createEffect(
    () => props.canType,
    (can) => {
      if (!can) return;
      stand({ ...now, refusedOff: false });
      sent = null;
      fitSoon();
    },
  );
  createEffect(
    () => props.fontPct,
    (pct) => {
      if (!term) return;
      term.options.fontSize = termPx(pct);
      fitSoon();
    },
  );
  // Another typeface for code: its cells may be another width (the system's own is).
  createEffect(
    () => prefsInForce().code_font,
    () => takeFont(),
    { defer: true },
  );
  createEffect(
    () => props.active,
    (on) => {
      if (on) requestAnimationFrame(() => term?.focus());
    },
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
    if (p.gone !== null) return { icon: "i-fault", tone: "fault", word: wordOf(p.gone, "Unavailable"), ...(p.gone.includes(NODE_TOO_OLD) ? { act: { word: "Updates", run: props.onUpdates } } : {}) };
    if (p.catching) return { icon: "i-loop", tone: "busy", word: "Catching up" };
    if (p.offline) return { icon: "i-pulse", tone: "busy", word: "Reconnecting" };
    if (watchOnly()) return { icon: "i-lock", word: "Watch only", more: "Remote commands off", act: { word: "Turn on", run: props.onRemoteSettings } };
    return null;
  };
  return (
    <div
      class="tm-view"
      style={{ "--tm-ground": termGround(props.mode, !props.active, terminalPalette()) }}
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
            Restart
          </button>
          <button type="button" class="tm-pill" onClick={() => props.onClose?.()}>
            Close
          </button>
        </div>
      </Show>
    </div>
  );
}
