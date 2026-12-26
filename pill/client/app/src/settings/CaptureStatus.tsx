// How a sign-in's return stands (`oauthCapture.ts`), as an account's panel and an integration's sheet both draw it: quiet
// words while it works, a chip only for what stands in its way, "Not working?" once it takes too long, and what that
// opens: how to paste the link instead. The sheet round it is each one's own.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, Chip } from "../kit/Button";
import { Field } from "../kit/Field";
import { chipOf } from "./oauthCapture";
import type { CaptureView } from "./oauthCapture";
import "../design/oauth-capture.css";

/** How an account's stands, where nothing beside it says so: it turns while it waits, and is read out as it changes. */
export function CaptureStatus(props: { view: CaptureView }): JSX.Element {
  const works = () => props.view.phase === "listening" || props.view.phase === "finishing";
  return (
    <div class="oac-st" role="status">
      <Show when={works() || props.view.phase === "starting"}>
        <span class="u-spin" aria-hidden="true">
          <i />
        </span>
      </Show>
      <Show when={props.view.phase === "starting"}>
        <span class="u-sr">Getting ready</span>
      </Show>
      <Show when={works()}>
        <span class="oac-say">{props.view.word}</span>
      </Show>
      <Show when={chipOf(props.view)}>{(word) => <Chip>{word()}</Chip>}</Show>
    </div>
  );
}

/**
 * The way on where a sign-in takes too long. Its place is kept from the start (`shown` only lets it be seen, pressed and
 * read), so nothing moves as it comes. `dialog`: it opens one, rather than turn the sheet it stands in.
 */
export function NotWorking(props: { shown: boolean; dialog?: boolean; onClick: () => void }): JSX.Element {
  return (
    <span class="oac-late" data-on={props.shown ? "" : undefined}>
      <Btn aria-haspopup={props.dialog ? "dialog" : undefined} onClick={() => props.onClick()}>
        Not working?
      </Btn>
    </span>
  );
}

/** What it opens, by whether the return can be pasted at all. */
export const helpTitle = (bounce: boolean): string => (bounce ? "Open the page again" : "Paste the link instead");

/**
 * What stands under that title. `bounce`: the return came to a page of the app's own, which keeps no link to paste, and
 * only the browser that began can hand it over. Enter in the field finishes, as the foot's button does.
 */
export function PasteHelp(props: {
  bounce?: boolean;
  /** Where the link starts ("localhost:1455"); "" where that is not known. */
  site: string;
  value: string;
  onInput: (v: string) => void;
  error?: string;
  busy?: boolean;
  onOpen: () => void;
  onFinish: () => void;
  field?: (el: HTMLElement) => void;
}): JSX.Element {
  return (
    <Show when={!props.bounce} fallback={<p class="oac-only">Approve in the browser you started in. Pill can't hear back from another one.</p>}>
      <ol class="um-int-steps">
        <li>
          <div>
            <span>Approve the sign-in in your browser.</span>
            <Btn icon="i-open" onClick={() => props.onOpen()}>
              Open the page again
            </Btn>
          </div>
        </li>
        <li>
          <div>
            <span>Copy the link from the address bar of the page you land on. A blank or error page is fine.</span>
          </div>
        </li>
        <li>
          <div
            ref={(el: HTMLElement) => props.field?.(el)}
            onKeyDown={(ev: KeyboardEvent) => {
              if (ev.key !== "Enter" || ev.isComposing) return;
              ev.preventDefault();
              props.onFinish();
            }}
          >
            <span>Paste it here.</span>
            <Field label="Link you landed on" labelHidden type="url" mono value={props.value} onInput={(v) => props.onInput(v)} placeholder={props.site ? `Starts with ${props.site}` : undefined} error={props.error || undefined} disabled={props.busy} />
          </div>
        </li>
      </ol>
    </Show>
  );
}
