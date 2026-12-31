// History / Revert (Sidebar Pages S4, Surface 3): a View's kept versions as a flat ledger, newest first, the live one
// marked, each older one with Preview (shown read only on the View's own screen, nothing published) and Revert.
// Reverting publishes that version again as a new one (the record keeps every version), so nothing is lost and it needs
// no confirm.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { toast } from "../kit/Toast";
import { fullTime } from "../times";
import { now } from "../ui";
import { revertView } from "./commands";
import { whenWords, type ViewRow, type ViewVersion } from "./model";
import "../i18n/catalogs/en/views";
import { t } from "../i18n/t";

/** What a version is called: its note, else what made it. */
export const versionName = (v: ViewVersion): string => v.note?.trim() || (v.reverted_from ? t("views.history.backTo", { version: String(v.reverted_from) }) : v.version === 1 ? t("views.history.firstVersion") : t("views.history.newVersion"));

export function HistorySheet(props: {
  open: boolean;
  view: ViewRow;
  onClose: () => void;
  /** Opens an earlier version read only; left out on a hub that does not offer it. */
  onPreview?: (version: number) => void;
  /** The version looked at now, if any. */
  previewing?: number | null;
  /** Reverted, with the version that was live before. */
  onReverted?: (was: number) => void;
}): JSX.Element {
  const [busy, setBusy] = createSignal<number | null>(null);
  const versions = () => [...props.view.versions].sort((a, b) => b.version - a.version);
  const revert = async (version: number) => {
    setBusy(version);
    const was = props.view.version;
    const done = await revertView(props.view.id, version);
    setBusy(null);
    toast(done.ok ? t("views.history.revertedToVVersion", { version: String(version) }) : done.why);
    if (!done.ok) return;
    props.onClose();
    props.onReverted?.(was);
  };
  return (
    <Sheet open={props.open} title={t("views.history.history")} onClose={props.onClose} class="vw-sheet vw-history">
      <Show when={versions().length} fallback={<p class="vw-quiet">{t("views.history.noEarlierVersionsAreKept")}</p>}>
        <ul class="u-list vw-ledger" aria-label={t("views.history.versions")}>
          <For each={versions()}>
            {(v) => (
              <li class="vw-lrow">
                <span class="vw-lv num">{`v${v.version}`}</span>
                <span class="vw-lt">
                  <span class="vw-ln">{versionName(v)}</span>
                  <span class="vw-ls" title={fullTime(v.at)}>
                    {whenWords(v.at, now())}
                  </span>
                </span>
                <span class="vw-le">
                  <Show when={v.version !== props.view.version} fallback={<span class="vw-tag">{t("views.history.live")}</span>}>
                    {/* None for a version with Data sources: they are read for the live one alone. */}
                    <Show when={props.onPreview && !v.slots}>
                      <Show when={v.version !== props.previewing} fallback={<span class="vw-tag">{t("views.history.previewing")}</span>}>
                        <Btn kind="quiet" disabled={busy() !== null} aria-label={t("views.history.previewVVersion", { version: String(v.version) })} onClick={() => (props.onClose(), props.onPreview?.(v.version))}>
                          {t("views.draft.preview")}
                        </Btn>
                      </Show>
                    </Show>
                    <Btn kind="quiet" disabled={busy() !== null} aria-busy={busy() === v.version ? "true" : undefined} aria-label={t("views.history.revertToVVersion", { version: String(v.version) })} onClick={() => void revert(v.version)}>
                      {t("views.history.revert")}
                    </Btn>
                  </Show>
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </Sheet>
  );
}
