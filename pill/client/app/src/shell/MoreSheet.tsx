// "More" on the phone (UNIFIED_SPEC 4.2; slice S3): a sheet from the foot with the destinations the dock does not
// hold, in order: "Overview" (Home's; a project's is in its own list), "Assistant", "Routines", "Files", "Terminal" (where the hub offers it), "Usage", "Views" (Home's All views) and "Settings" (adding a channel is the Assistant's own
// Channels'). The kit's sheet: its grab, its title and Close, and the focus back on More once it closes. A choice closes
// it and opens its place.
//
// Under a rule, what the sidebar's foot holds at desktop width (the phone has no foot): Health, with what is wrong (or
// "All well") at its end, which opens the health panel in the same sheet with a way back to More; and the member, which
// opens Settings as the foot's name does. The sheet opens on its list each time.
//
// What the sidebar's Assistant and Routines rows say at desktop width, which the phone's Home does not draw, is said
// on their rows here: the Assistant's count of senders waiting for approval (a plain number), and Routines' failing
// routines at Home (the outline fault mark and "N failed"). Nothing at zero; each row's name says it in words.

import { For, Show, createEffect, createSignal, flush } from "solid-js";
import type { JSX } from "@solidjs/web";
import { go } from "../route";
import { openSystem } from "../settings/Settings";
import { Sheet } from "../kit/Sheet";
import { Ic } from "../ui";
import { morePlaces, moreRowSignal } from "./dock";
import type { MorePlace, MoreSignals } from "./dock";
import { HealthPanel, openFix } from "./Sidebar";
import type { HealthSummary } from "./Sidebar";

/**
 * `summary`: the dock's own health and member summary (`useHealthSummary`), read once for the dock and its sheet.
 * `signals`: the dock's own count of senders waiting and of Home's failing routines, read once for both too.
 */
export function MoreSheet(props: { open: boolean; onClose: () => void; summary: HealthSummary; signals: () => MoreSignals }): JSX.Element {
  const { health, sync, line, well, faultText, note, memberName: name } = props.summary;
  const [healthView, setHealthView] = createSignal(false, { ownedWrite: true });
  // Closed by any way out (Close, the scrim, Escape, a choice, the address): it opens on its list next time.
  createEffect(
    () => props.open,
    (open) => {
      if (!open) setHealthView(false);
    },
  );
  const pick = (p: MorePlace) => {
    props.onClose();
    if (p.to === "settings") return openSystem();
    go(p.to, { under: null });
  };
  // The view changes under the focused button: the focus goes to the other view's first control, never to the page.
  const view = (showHealth: boolean) => {
    setHealthView(showHealth);
    flush();
    document.querySelector<HTMLElement>(showHealth ? ".u-more .u-more-back" : ".u-more .u-more-health")?.focus();
  };
  const said = () => (!well() ? faultText() || "Needs attention" : (note() ?? "All well"));
  return (
    <Sheet open={props.open} title={healthView() ? "Health" : "More"} onClose={props.onClose} class="u-more" initialFocus=".u-more-b">
      <Show
        when={healthView()}
        fallback={
          <>
            <ul class="u-more-l">
              <For each={morePlaces()}>
                {(p) => {
                  const sig = () => moreRowSignal(p, props.signals());
                  return (
                    <li>
                      <button type="button" class="u-more-b" aria-label={sig()?.name} onClick={() => pick(p)}>
                        <Ic i={p.icon} class="u-ic" />
                        <span>{p.label}</span>
                        <Show when={sig()}>
                          {(g) => (
                            <span class={g().kind === "failed" ? "u-more-sig bad" : "u-more-sig"} aria-hidden="true">
                              <Show when={g().kind === "failed"}>
                                <Ic i="i-fault" class="u-ic" />
                              </Show>
                              <span class="num">{g().text}</span>
                            </span>
                          )}
                        </Show>
                      </button>
                    </li>
                  );
                }}
              </For>
            </ul>
            <ul class="u-more-l u-more-foot">
              <li>
                <button type="button" class={!well() ? "u-more-b u-more-health bad" : "u-more-b u-more-health"} aria-label={`Health, ${said()}`} onClick={() => view(true)}>
                  <Ic i="i-pulse" class={!well() ? "u-ic fi" : "u-ic"} />
                  <span>Health</span>
                  <span class={!well() ? "u-more-v bad" : note() ? "u-more-v num" : "u-more-v"}>{said()}</span>
                  <Ic i="i-chev" class="u-ic u-more-chv" />
                </button>
              </li>
              <li>
                <button
                  type="button"
                  class="u-more-b u-more-who"
                  aria-label={`${name()}, settings`}
                  onClick={() => {
                    props.onClose();
                    openSystem();
                  }}
                >
                  <span class="pic ltr u-more-pic" aria-hidden="true">
                    {name()[0]?.toUpperCase()}
                  </span>
                  <span class="one">{name()}</span>
                </button>
              </li>
            </ul>
          </>
        }
      >
        <button type="button" class="u-more-b u-more-back" onClick={() => view(false)}>
          <Ic i="i-back" class="u-ic" />
          <span>Back to More</span>
        </button>
        <div class="hp u-more-hp">
          <HealthPanel
            h={health()}
            line={line()}
            sync={sync().progress}
            onFix={(d) => {
              props.onClose();
              openFix(d);
            }}
            onReview={props.onClose}
          />
        </div>
      </Show>
    </Sheet>
  );
}
