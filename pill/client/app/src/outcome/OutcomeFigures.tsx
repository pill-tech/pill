// How an outcome's open tasks stand, at the end of its row on a project's Overview: a meter of how many of them are active,
// the count, and what holds it up. Each stands in a column of its row's own; one not known yet keeps its column, so nothing
// beside it moves as it comes.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { fill, flag } from "../glance/model";
import type { Figure } from "./figures";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/outcomes";
import "../i18n/catalogs/en/project";

export function OutcomeFigures(props: { of: Figure }): JSX.Element {
  const known = () => ({ ...props.of, open: props.of.open ?? 0 });
  return (
    <Show when={props.of.open !== 0} fallback={<span class="sr">{t("project.nothingOpen")}</span>}>
      <span class="gl-d" aria-hidden="true" data-known={props.of.open === null ? "no" : undefined}>
        <Show when={props.of.open !== null && fill(known())}>{(w) => <i style={{ width: `${w()}%` }} />}</Show>
      </span>
      <span class="gl-of num">
        {/* Isolated: right to left, the number would else stand on the far side of the words after it. */}
        <bdi>
          <b>{props.of.active}</b> {props.of.open === null ? t("outcomes.ledger.active") : t("project.ofActive", { n: props.of.open })}
        </bdi>
      </span>
      <Show when={flag(known())}>{(says) => (
        <span class="gl-st num">
          <bdi>{says()}</bdi>
        </span>
      )}</Show>
    </Show>
  );
}
