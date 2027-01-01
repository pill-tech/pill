// How a sign-in's return stands (`oauthCapture.ts`), as an account's panel and an integration's sheet both draw it: quiet
// words while it works, a chip only for what stands in its way, "Not working?" once it takes too long, and what that
// opens: how to paste the link instead. The sheet round it is each one's own. Drawn by design/oauth-capture.css, which comes
// with the first later screen (`design/late.ts`): no first screen draws any of this.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isImeComposing } from "../kit/ime";
import { Btn, Chip } from "../kit/Button";
import { Field } from "../kit/Field";
import { chipOf, isRemoteWebOrigin } from "./oauthCapture";
import type { CaptureView } from "./oauthCapture";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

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
        <span class="u-sr">{t("settingsInline.captureStatus.gettingReady")}</span>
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
 * read), so nothing moves as it comes. `dialog`: it opens one, rather than turn the sheet it stands in. That one is an
 * account's, which always says how to paste the link, so on a page from another machine, where it stands from the start,
 * it is called by that. An integration's sheet may turn to opening the page again instead, and keeps its name.
 */
export function NotWorking(props: { shown: boolean; dialog?: boolean; onClick: () => void }): JSX.Element {
  return (
    <span class="oac-late" data-on={props.shown ? "" : undefined}>
      <Btn aria-haspopup={props.dialog ? "dialog" : undefined} onClick={() => props.onClick()}>
        {props.dialog && isRemoteWebOrigin() ? t("settingsInline.captureStatus.pasteLinkInstead") : t("settingsInline.captureStatus.notWorking")}
      </Btn>
    </span>
  );
}

/** What it opens, by whether the return can be pasted at all. */
export const helpTitle = (bounce: boolean): string => (bounce ? t("settingsInline.captureStatus.openPageAgain") : t("settingsInline.captureStatus.pasteLinkInstead"));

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
  /** Handed the press, for when it was made. */
  onOpen: (e?: MouseEvent) => void;
  /** What the button that opens the page says; left out, "Open the page again". */
  openLabel?: string;
  /** Handed the press too. */
  onFinish: (e?: KeyboardEvent) => void;
  field?: (el: HTMLElement) => void;
}): JSX.Element {
  return (
    <Show when={!props.bounce} fallback={<p class="oac-only">{t("settingsInline.captureStatus.approveBrowserStartedPillCant")}</p>}>
      <ol class="um-int-steps">
        <li>
          <div>
            <span>{t("settingsInline.captureStatus.approveSignBrowser")}</span>
            <Btn icon="i-open" onClick={(e?: MouseEvent) => props.onOpen(e)}>
              {props.openLabel ?? t("settingsInline.captureStatus.openPageAgain")}
            </Btn>
          </div>
        </li>
        <li>
          <div>
            <span>{t("settingsInline.captureStatus.copyLinkAddressBarPage")}</span>
            <span class="oac-calm">{t("settingsInline.captureStatus.unreachableFine")}</span>
          </div>
        </li>
        <li>
          <div
            ref={(el: HTMLElement) => props.field?.(el)}
            onKeyDown={(ev: KeyboardEvent) => {
              if (ev.key !== "Enter" || isImeComposing(ev)) return;
              ev.preventDefault();
              props.onFinish(ev);
            }}
          >
            <span>{t("settingsInline.captureStatus.pasteHere")}</span>
            <Field label={t("settingsInline.captureStatus.linkLanded")} labelHidden type="url" mono value={props.value} onInput={(v) => props.onInput(v)} placeholder={props.site ? t("settingsInline.captureStatus.starts", { site: props.site }) : undefined} error={props.error || undefined} disabled={props.busy} />
          </div>
        </li>
      </ol>
    </Show>
  );
}
