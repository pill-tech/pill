// What it runs on: the harnesses a connected machine has, or the two to start with, each added and signed in where it
// stands (the app's own rows and panels, HarnessesStep.tsx). pill-router first once it is connected: it needs no
// sign-in of its own. The cap goes on Pill's capsule the moment something can run.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@ui-sdk/solid/collapsible";
import { HARNESS_IDS } from "../data";
import { setProgress } from "../live";
import type { Setup } from "../live";
import { HarnessRow, RouterSection, SUGGESTED, useHarnessList } from "../HarnessesStep";
import type { RowItem } from "../HarnessesStep";
import { I } from "../parts";
import { Pane } from "./parts";
import { onHubsComputer } from "../../shell/link";
import { lessMotion } from "../../appearance/motion";
import { t } from "../../i18n/t";
import "../../i18n/catalogs/en/onboarding";

const rank = (id: string): number => {
  const i = HARNESS_IDS.indexOf(id);
  return i < 0 ? HARNESS_IDS.length : i;
};

/** The harness an API key goes on: Pi, which runs on nothing else. */
export const KEY_HARNESS = "pi";

/** Where what is typed and opened here goes: two facts, always on one line. */
function Privacy(props: { s: Setup }): JSX.Element {
  // From another device it is the hub's computer that has the files, by its name once that is read.
  const files = () => (onHubsComputer() ? t("onboarding.privacy.here") : props.s.machine() ? t("onboarding.privacy.on", { machine: props.s.machine() }) : t("onboarding.privacy.yours"));
  return (
    <div class="onb-priv">
      <ul aria-label={t("onboarding.privacy.label")}>
        <li>{files()}</li>
        <li>{t("onboarding.privacy.sent")}</li>
      </ul>
    </div>
  );
}

/** How long a machine may take to say what it has before the two to start with are offered anyway. */
const LOOK_MS = 1500;

export function Connect(props: { s: Setup; /** On to the step after this one. */ onNext: () => void }): JSX.Element {
  const s = props.s;
  const { items, open, toggle, added } = useHarnessList(s);
  const [more, setMore] = createSignal(false, { ownedWrite: true });
  const ok = () => s.ready().length > 0;
  // A machine that is slow to answer, or never does, is no reason to wait.
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  onSettled(() => {
    const t = setTimeout(() => setLate(true), LOOK_MS);
    return () => clearTimeout(t);
  });
  // One list in one order, whatever is added or answered later: a row that was here stays, never gone from under the hand.
  const here = new Set<string>();
  // Added from under More: it stays there, though its row may be in before the hub's own answer is.
  const under = new Set<string>();
  const lists = createMemo(() => {
    const { mine, suggested, rest } = items();
    const adding = s.busy();
    if (adding && !here.has(adding) && rest.some((h) => h.id === adding)) under.add(adding);
    for (const h of [...mine, ...suggested]) if (!under.has(h.id)) here.add(h.id);
    if (late() && !s.detected()) for (const id of SUGGESTED) if (!under.has(id)) here.add(id);
    const all = [...mine, ...suggested, ...rest].sort((a, b) => rank(a.id) - rank(b.id));
    return { first: all.filter((h) => here.has(h.id)), others: all.filter((h) => !here.has(h.id)) };
  });
  const first = () => lists().first;
  const others = () => lists().others;
  // Signed in where it stands: its row folds to Ready, and a keyboard that was in it goes on to Continue. Never while a
  // provider is being added to it or its models picked: it folds once they are done with, if it came to be ready.
  let was = { id: "", ready: false };
  createEffect(
    () => ({ id: open(), ready: !!open() && s.isReady(open()), held: !!open() && s.api.holds(open()) }),
    (now) => {
      if (now.held && now.id === was.id) return;
      const done = now.ready && !was.ready && now.id === was.id;
      was = { id: now.id, ready: now.ready && !now.held };
      if (!done) return;
      const inside = !!document.activeElement?.closest(".ofl .onb-hx");
      toggle(now.id);
      if (inside) requestAnimationFrame(() => document.querySelector<HTMLElement>(".ofl-acts .onb-btn.pri")?.focus({ preventScroll: true }));
    },
  );
  // An API key, with no harness to choose first: Pi is added where it is not yet, and opens on its providers.
  const bringKey = async () => {
    if (s.busy()) return;
    const folded = under.has(KEY_HARNESS);
    if (folded) setMore(true);
    else here.add(KEY_HARNESS);
    if (!s.rowOf(KEY_HARNESS) && !(await s.addHarness(KEY_HARNESS))) return;
    s.api.setAdding(KEY_HARNESS);
    if (open() !== KEY_HARNESS) toggle(KEY_HARNESS);
    added(KEY_HARNESS, folded);
    // It opens under what was pressed, past the fold on a phone: brought up from its name, so its providers are in sight.
    // Only once they are drawn, and nothing over them is still unfolding (More): sooner, there is too little under it to
    // scroll by. Left alone where that takes over two seconds, or it is folded again.
    const until = performance.now() + 2000;
    let was = NaN;
    const bring = () => {
      const row = document.querySelector<HTMLElement>(`.ofl .onb-hr[data-harness="${KEY_HARNESS}"]`);
      const tall = row?.querySelector(".acx-preset") ? row.getBoundingClientRect().bottom : NaN;
      if (tall === was) return row!.scrollIntoView({ block: "start", behavior: lessMotion() ? "auto" : "smooth" });
      was = tall;
      if (open() === KEY_HARNESS && performance.now() < until) requestAnimationFrame(bring);
    };
    // After the frames `added` puts the focus on it in.
    requestAnimationFrame(() => requestAnimationFrame(bring));
  };
  const Rows = (p: { of: RowItem[]; folded?: boolean }) => (
    <For each={p.of} keyed={(h) => h.id}>
      {(h) => <HarnessRow h={h()} s={s} direct open={open() === h().id} onToggle={() => toggle(h().id)} onAdded={(id) => added(id, !!p.folded)} />}
    </For>
  );
  return (
    <Pane
      h={t("onboarding.harness.title")}
      lede={t("onboarding.harness.lede")}
      acts={
        <>
          <button type="button" class="onb-btn pri" aria-disabled={ok() ? undefined : "true"} aria-describedby={ok() ? undefined : "onb-why"} onClick={() => ok() && props.onNext()}>
            {t("common.continue")}
          </button>
          <Show when={!ok()}>
            <button
              type="button"
              class="onb-btn q"
              onClick={() => {
                setProgress((p) => ({ ...p, skipped: { ...p.skipped, harnesses: true } }));
                props.onNext();
              }}
            >
              {t("onboarding.skip")}
            </button>
            <span class="onb-vh" id="onb-why">
              {t("onboarding.harness.why")}
            </span>
          </Show>
        </>
      }
    >
      <Privacy s={s} />
      <Show when={s.pillRouter()}>
        <div class="ofl-list ofl-router">
          <RouterSection s={s} />
        </div>
      </Show>
      <div class="ofl-list">
        <Show when={first().length} fallback={<p class="onb-note">{t("onboarding.harness.looking")}</p>}>
          <Rows of={first()} />
        </Show>
      </div>
      {/* Open, the row it opens has the ways in: no second one right under it. */}
      <Show when={open() !== KEY_HARNESS}>
        <button type="button" class="onb-btn onb-key" aria-disabled={s.busy() ? "true" : undefined} onClick={() => void bringKey()}>
          {t("onboarding.harness.bringKey")}
        </button>
      </Show>
      <Collapsible class="ofl-list ofl-more" open={more()} onOpenChange={(o: boolean) => setMore(o)}>
        <CollapsibleTrigger class="onb-lk">
          {t("common.more")}
          <I i={more() ? "i-down" : "i-chev"} s />
        </CollapsibleTrigger>
        <CollapsiblePanel>
          <Rows of={others()} folded />
          <Show when={!s.pillRouter()}>
            <RouterSection s={s} />
          </Show>
        </CollapsiblePanel>
      </Collapsible>
    </Pane>
  );
}
