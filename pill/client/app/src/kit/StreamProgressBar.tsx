// The one bar a file's bytes are shown coming in by: a viewer opening a large file, an address read in over the line, a
// picture in a reply, and (its track and readout alone, `StreamTrack`) a download's toast. A capsule track a tone off
// its ground, filled with what is in, its figures under it (`4.2 MB / 13 MB`), then Cancel and Download as pills. No
// words of its own: what is opening is named for a screen reader (`label`). While the whole's size is not known the
// track runs with no end to it, and only what is in is said.

import { Show, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { BAR_DELAY_MS, fractionOf, readoutOf } from "../files/progress";
import type { StreamProgress } from "../files/progress";
import "./stream-progress.css";

/** The track and what is in of it; `label` names it. */
export function StreamTrack(props: { progress: StreamProgress | null; label: string }): JSX.Element {
  const part = () => fractionOf(props.progress);
  return (
    <span
      class="u-stream-track"
      role="progressbar"
      aria-label={props.label}
      aria-valuemin="0"
      aria-valuemax="100"
      aria-valuenow={part() === null ? undefined : String(Math.floor(part()! * 100))}
      aria-valuetext={props.progress ? readoutOf(props.progress) : undefined}
      data-open={part() === null ? "" : undefined}
    >
      <span class="u-stream-fill" style={part() === null ? undefined : { width: `${(part()! * 100).toFixed(2)}%` }} />
    </span>
  );
}

export function StreamProgressBar(props: {
  progress: StreamProgress | null;
  label: string;
  /** What stands in its place until the read has run `delay` ms: nothing, or the view's own wait. */
  fallback?: JSX.Element;
  delay?: number;
  onCancel?: () => void;
  /** Its button's word, where the caller names it (a toast's own action). */
  cancelLabel?: string;
  onDownload?: () => void;
  /** That Download is under way: another press does nothing. */
  downloading?: boolean;
  /** In a line of text or a small tile: the track and its figures alone. */
  compact?: boolean;
  /** Where it stands, the caller's to say. */
  class?: string;
}): JSX.Element {
  const wait = props.delay ?? BAR_DELAY_MS;
  const [shown, setShown] = createSignal(wait <= 0, { ownedWrite: true });
  const timer = wait > 0 ? setTimeout(() => setShown(true), wait) : undefined;
  onCleanup(() => clearTimeout(timer));
  return (
    <Show when={shown()} fallback={props.fallback}>
      <span class={props.class ? `u-stream ${props.class}` : "u-stream"} data-compact={props.compact ? "" : undefined}>
        <StreamTrack progress={props.progress} label={props.label} />
        <span class="u-stream-row">
          <span class="u-stream-n" aria-hidden="true">
            <bdi dir="ltr">{props.progress ? readoutOf(props.progress) : ""}</bdi>
          </span>
          <Show when={!props.compact && (props.onCancel || props.onDownload)}>
            <span class="u-stream-acts">
              <Show when={props.onDownload}>
                <button type="button" class="u-stream-b" data-download="" aria-disabled={props.downloading ? "true" : undefined} onClick={() => !props.downloading && props.onDownload?.()}>
                  Download
                </button>
              </Show>
              <Show when={props.onCancel}>
                <button type="button" class="u-stream-b" data-cancel="" onClick={() => props.onCancel?.()}>
                  {props.cancelLabel ?? "Cancel"}
                </button>
              </Show>
            </span>
          </Show>
        </span>
      </span>
    </Show>
  );
}
