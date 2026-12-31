// A metered session's screenshots (NI-P4), in the thread's one side region: 320px beside the pane from 900px of host,
// over its end under that, a sheet from the foot on a phone (as Find's linked results stand, `sidePanel.ts`). Read once
// from the hub (`integration.session_frames`, the newest 40) and followed live (`integration_pip`): the newest is
// selected while the member has not picked another, and `Jump to latest` follows again. The selected frame stands on
// the stage; `Expand` lays it over the pane; the filmstrip lists every frame, newest last, by number, step and time.
// ArrowUp and ArrowDown move along the strip; Escape closes the enlarged frame, then the panel where it lies over.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { composing } from "../shell/inlineRename";
import { PANEL_WIDTH } from "./lineage";
import { searchMode } from "./sidePanel";
import { STRIP_MOST, clockOf, frameNo, isDevice, sessionName, stepSelection } from "./liveSession";
import type { SessionRow } from "./liveSession";
import { hydrateFrames, useFramesOnWake, useSessionFrames } from "./sessionStore";
import { paneOwnsKey } from "./paneScope";
import { stepSaid } from "./CuaPreview";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import "./session-strip.css";

export interface SessionScreenshotStripProps {
  session: SessionRow;
  host: Accessor<number>;
  phone: boolean;
  onClose: () => void;
}

/** Where the strip stands for a host this wide: the one side region's rule. */
export const stripMode = searchMode;

export function SessionScreenshotStrip(props: SessionScreenshotStripProps): JSX.Element {
  // The row is replaced at every heartbeat: keyed on its id alone (an effect never compares), the history is read
  // once a session, never again at each update.
  const id = createMemo(() => props.session.id);
  const frames = useSessionFrames(id);
  // Opened: the frames taken while the member was away are read (once a view, never at a heartbeat).
  createEffect(id, (s) => void hydrateFrames(s, STRIP_MOST, true));
  // Open while the line dropped or the page was away: the frames missed are read again as it comes back.
  useFramesOnWake(id);
  // -1: follow the newest. Else the index the member picked.
  const [pickedSeq, setPickedSeq] = createSignal<number | null>(null, { ownedWrite: true });
  const [big, setBig] = createSignal(false, { ownedWrite: true });
  const following = () => pickedSeq() === null;
  const at = createMemo(() => {
    const list = frames();
    if (!list.length) return -1;
    if (following()) return list.length - 1;
    const i = list.findIndex((f) => f.seq === pickedSeq());
    return i < 0 ? list.length - 1 : i;
  });
  const selected = () => frames()[at()] ?? null;
  // A picked frame that rolled out of the window: follow the newest again (no Jump to latest for a frame not there).
  createEffect(
    () => pickedSeq() !== null && !frames().some((f) => f.seq === pickedSeq()),
    (gone) => void (gone && setPickedSeq(null)),
  );
  const mode = () => stripMode(props.host(), props.phone);
  const name = () => sessionName(props.session);
  let filmEl: HTMLOListElement | undefined;
  let expandEl: HTMLButtonElement | undefined;
  let bigEl: HTMLDivElement | undefined;
  // The strip's own root: which split pane (Wave N12) a document-level Escape is meant for.
  let box: HTMLDivElement | undefined;
  /** Brings a row of the filmstrip into sight within the filmstrip alone: the stage above it never scrolls away. */
  const reveal = (i: number) => {
    const row = filmEl?.children[i] as HTMLElement | undefined;
    if (!filmEl || !row) return;
    const top = row.offsetTop - filmEl.offsetTop;
    if (top < filmEl.scrollTop) filmEl.scrollTop = top;
    else if (top + row.offsetHeight > filmEl.scrollTop + filmEl.clientHeight) filmEl.scrollTop = top + row.offsetHeight - filmEl.clientHeight;
  };
  // Following, the newest frame stays in sight at the strip's end.
  createEffect(
    () => [following(), frames().length] as const,
    ([f, n]) => void (f && n && queueMicrotask(() => reveal(n - 1))),
  );
  const pick = (i: number) => {
    const list = frames();
    const f = list[i];
    if (!f) return;
    setPickedSeq(i === list.length - 1 ? null : f.seq);
    queueMicrotask(() => reveal(i));
  };
  const onFilmKey = (e: KeyboardEvent) => {
    if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)) return;
    e.preventDefault();
    pick(stepSelection(at(), frames().length, e.key));
    queueMicrotask(() => (filmEl?.querySelector('[aria-selected="true"]') as HTMLElement | null)?.focus({ preventScroll: true }));
  };
  const openBig = () => {
    setBig(true);
    queueMicrotask(() => bigEl?.querySelector<HTMLElement>(".ssp-big-x")?.focus({ preventScroll: true }));
  };
  const closeBig = () => {
    setBig(false);
    queueMicrotask(() => expandEl?.isConnected && expandEl.focus({ preventScroll: true }));
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
    // Two threads side by side: only the pane the key is meant for closes its enlarged frame or its strip.
    if (!paneOwnsKey(box, e)) return;
    if (big()) {
      e.preventDefault();
      closeBig();
      return;
    }
    if (mode() === "beside") return;
    if (document.querySelector('[role="menu"]:not([data-closed]), [role="dialog"][aria-modal="true"]:not([data-closed]), dialog[open]')) return;
    e.preventDefault();
    props.onClose();
  };
  if (typeof document !== "undefined") {
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  }
  return (
    <>
      <Show when={mode() !== "beside"}>
        <div class="lnp-scrim ssp-scrim" aria-hidden="true" onClick={() => props.onClose()} />
      </Show>
      <div class="lnp ssp" ref={(el) => (box = el)} id={`ssp-${id()}`} data-mode={mode()} role="complementary" aria-label={t("thread.live.screenshots")} style={mode() === "sheet" ? undefined : { width: `${PANEL_WIDTH}px` }}>
        <div class="ssp-hd">
          <h2 class="ssp-t one">{t("thread.live.screenshots")}</h2>
          <span class="ssp-n num q">{frames().length}</span>
          <button type="button" class="ib ssp-x" aria-label={t("thread.live.closeScreenshots")} title={t("thread.live.closeScreenshots")} onClick={() => props.onClose()}>
            <Ic i="i-x" class="ic s" />
          </button>
        </div>
        <div class="ssp-bd">
          <Show when={selected()} fallback={<p class="ssp-none q">{t("thread.live.noScreenshots")}</p>}>
            {(f) => (
              <div class="ssp-stage">
                <div class="ssp-pic" data-device={isDevice(props.session.kind) ? "" : undefined}>
                  <img src={f().src} width={f().width} height={f().height} alt={`${name()} ${frameNo(selected()?.seq ?? 0)}`} draggable="false" />
                </div>
                <div class="ssp-meta">
                  <span class="ssp-no num">{frameNo(selected()?.seq ?? 0)}</span>
                  <span class="ssp-lb one" title={stepSaid(f().label)}>
                    {stepSaid(f().label) || name()}
                  </span>
                  <span class="ssp-at num q">{clockOf(f().at)}</span>
                </div>
                <div class="ssp-acts">
                  <button type="button" class="btn" ref={(el) => (expandEl = el)} aria-haspopup="dialog" aria-expanded={big() ? "true" : "false"} onClick={openBig}>
                    {t("thread.live.expand")}
                  </button>
                  <Show when={!following()}>
                    <button type="button" class="btn ssp-latest" onClick={() => pick(frames().length - 1)}>
                      {t("thread.live.latest")}
                    </button>
                  </Show>
                </div>
              </div>
            )}
          </Show>
          <Show when={frames().length > 0}>
            <ol class="ssp-film" role="listbox" aria-label={t("thread.live.frames")} ref={(el) => (filmEl = el)} onKeyDown={onFilmKey}>
              <For each={frames()} keyed={(f) => f.seq}>
                {(f, i) => (
                  <li
                    class="ssp-f"
                    role="option"
                    aria-selected={i() === at() ? "true" : "false"}
                    tabindex={i() === at() ? 0 : -1}
                    onClick={() => pick(i())}
                  >
                    <span class="ssp-th" data-device={isDevice(props.session.kind) ? "" : undefined}>
                      <img src={f().src} alt="" draggable="false" loading="lazy" />
                    </span>
                    <span class="ssp-fw">
                      <span class="ssp-fn num">{frameNo(f().seq)}</span>
                      <span class="ssp-fl one">{stepSaid(f().label) || name()}</span>
                    </span>
                    <span class="ssp-fa num q">{clockOf(f().at)}</span>
                  </li>
                )}
              </For>
            </ol>
          </Show>
        </div>
      </div>
      <Show when={big() && selected()}>
        {(f) => (
          <div class="ssp-big" role="dialog" aria-modal="false" aria-label={`${name()} ${frameNo(selected()?.seq ?? 0)}`} ref={(el) => (bigEl = el)}>
            <div class="ssp-big-hd">
              <span class="ssp-no num">{frameNo(selected()?.seq ?? 0)}</span>
              <span class="ssp-lb one">{stepSaid(f().label) || name()}</span>
              <span class="ssp-at num q">{clockOf(f().at)}</span>
              <button type="button" class="ib ssp-big-x" aria-label={t("thread.live.closeScreenshot")} title={t("thread.live.closeScreenshot")} onClick={closeBig}>
                <Ic i="i-x" class="ic s" />
              </button>
            </div>
            <div class="ssp-big-pic">
              <img src={f().src} width={f().width} height={f().height} alt={`${name()} ${frameNo(selected()?.seq ?? 0)}`} draggable="false" />
            </div>
          </div>
        )}
      </Show>
    </>
  );
}
