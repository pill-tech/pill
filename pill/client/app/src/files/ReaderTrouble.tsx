// Why a reader shows no file, with a way on (DELIVERABLES_UNIFIED_SPEC 13): "File not found" when it is gone, else what
// went wrong (a machine away, this device offline, a read refused, a line that dropped) and Try again. A file its hub
// refuses for its size is as large the next time: it says which file and how large, with Download and no Try again. The Files reader
// and a deliverable's own page say it the same way.

import type { JSX } from "@solidjs/web";
import { Show } from "solid-js";
import { Btn } from "../kit";
import { Empty } from "../kit/States";
import { bytes, readError, readerTrouble, tooLargeHere } from "./explorer";

let made = 0;

/** The file that did not open, as far as its host knows it. */
export interface TroubleFile {
  /** Left out where the host's own bar names it. */
  name?: string | null;
  /** What it is, in a word (`HTML`). */
  kind?: string | null;
  size?: number | null;
  /** Saves the file, where that is still worth offering (`hubBridge.ts` `troubleDownloads`). */
  onDownload?: () => void;
  /** That save is reading the file now: another press does nothing. */
  busy?: boolean;
}

/**
 * `reason`: what the host knows that the reader's own words would only call the connection (a deliverable's revision
 * read where the hub is reached directly, a snapshot, an address that ran out), said in place of "Check the connection".
 */
export function ReaderTrouble(props: { why: string; machine?: string | null; reason?: string | null; file?: TroubleFile | null; onRetry?: () => void; back?: { label: string; run: () => void } }): JSX.Element {
  const t = () => {
    const said = readerTrouble(props.why, props.machine, props.file);
    return props.reason && !said.gone && readError(props.why, props.machine) === "Can't read this here" ? { ...said, text: props.reason } : said;
  };
  const retry = () => (t().gone || whole() ? undefined : props.onRetry);
  const save = () => (t().gone ? undefined : props.file?.onDownload);
  /** Refused for its size alone: the file itself is what is said, never a fault. */
  const whole = () => tooLargeHere(props.why);
  /** What stands under the title: the file's name, or, where that is the title, its kind. */
  const about = () => (whole() ? (props.file?.name ? props.file.kind : null) : props.file?.name);
  const size = () => (typeof props.file?.size === "number" && props.file.size > 0 ? bytes(props.file.size) : "");
  // A gone file with Back is said in no alert, so the focus on Back is what a screen reader hears: Back is described by
  // what went wrong ("File not found" and its line), or it is only "Back to notes, button". With no Back (a
  // deliverable's bar keeps its own Close), nothing would say it: it is an alert then, which screen readers announce on
  // insertion, where a status inserted with its words is not reliably read (`#18388` M3, Step 3 Minor #2).
  const id = `rt-${++made}`;
  const said = () => (t().gone ? [`${id}-t`, t().text && `${id}-d`].filter(Boolean).join(" ") : undefined);
  const role = () => (t().gone && props.back ? undefined : "alert");
  return (
    <div class="u-col" role={role()} data-reader-trouble="">
      <Empty
        id={id}
        icon={t().gone || whole() ? "i-doc" : "i-fault"}
        title={t().title}
        facts={
          !t().gone && (about() || size()) ? (
            <>
              <Show when={about()}>{(name) => <span dir="auto">{name()}</span>}</Show>
              <Show when={size()}>
                <span>{size()}</span>
              </Show>
            </>
          ) : undefined
        }
        text={t().text || undefined}
        actions={
          retry() || save() || props.back ? (
          <>
            <Show when={retry()}>
              <Btn onClick={() => retry()?.()}>Try again</Btn>
            </Show>
            <Show when={save()}>
              <Btn kind={retry() ? "" : "pri"} icon="i-dl" aria-disabled={props.file?.busy ? "true" : undefined} onClick={() => save()?.()}>
                Download
              </Btn>
            </Show>
            <Show when={props.back}>
              {/* Its words end in an ellipsis on a narrow column (a long folder's name), and its tip says them whole. */}
              <Btn class="rt-back" title={props.back!.label} aria-describedby={said()} onClick={() => props.back!.run()}>
                {props.back!.label}
              </Btn>
            </Show>
          </>
          ) : undefined
        }
      />
    </div>
  );
}
