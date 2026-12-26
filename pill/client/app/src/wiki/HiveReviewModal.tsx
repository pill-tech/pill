// Hive Review (UNIFIED_SPEC 7.9, "Hive Review"; section 1.5, R16; slice Wiki 9): the wiki's own control and its sheet.
// The kit's sheet, titled "Hive Review", with no foot and no Save: what a review does; "Start" and the way to the
// review's thread; one line for what became of a start, which keeps its room while it says nothing; then "Run on
// schedule", the two rows a project's page has for "Wiki review": "How often" (the ledger's choice) and "Disable when
// inactive" with its help mark, left out while the schedule is Off and on a hub whose command does not take the field
// (gap G35). A choice is sent as it is made; one the hub refuses goes back to what is saved and a toast says "Not
// saved". Leaving the sheet takes no start back: a toast then tells its outcome. Mounted once, in the app's frame.

import { For, Show, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { Sheet } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { Select } from "../Select";
import { openThread } from "../route";
import { send, status, useRow } from "../sync";
import { Ic, str } from "../ui";
import { Help } from "../settings/Form";
import { WORDS, onUnlessOff, takes } from "../settings/projectPage";
import { useSettings } from "../settings/Settings";
import { CADENCES, START_WORDS, cadenceOf, scheduleTitle, startOutcome, startToast } from "./words";
import type { StartSaid } from "./words";

const [isOpen, setOpen] = createSignal<string | null>(null, { ownedWrite: true });

/**
 * "How often"'s choices, made once: the same list on every read, so the select is never handed a new one (and never
 * drawn again over the member's pick) while a choice is on its way.
 */
const CADENCE_OPTIONS = CADENCES.map(([value, name]) => ({ value, name }));

/** Opens Hive Review for a project. The kit's sheet gives the focus back to what opened it. */
export function openHiveReview(project: string): void {
  setOpen(project);
}

/** What a review does: four lines, each after a small check. */
export const DOES = [
  "Reviews stale and flagged docs, and outcomes closed lately",
  "Merges duplicates and removes facts that no longer hold",
  "Archives docs nobody needs",
  "Checks what the docs say against Recall and current work",
] as const;

/** The control in the Wiki's bar: one button, a loop before its words and how often in its title while scheduled. */
export function HiveReviewButton(props: { project: string; class?: string; onOpen?: () => void }): JSX.Element {
  const schedule = useRow("wiki_review_schedule", () => props.project);
  const cadence = () => cadenceOf(schedule()?.cadence);
  const title = () => scheduleTitle(cadence()) || undefined;
  return (
    <button
      type="button"
      class={props.class ?? "wk-btn sec wk-hive"}
      aria-haspopup="dialog"
      title={title()}
      data-scheduled={cadence() !== "off" ? "" : undefined}
      onClick={() => (props.onOpen ? props.onOpen() : openHiveReview(props.project))}
    >
      <Show when={cadence() !== "off"}>
        <Ic i="i-loop" class="ic wk-loop" />
      </Show>
      Hive Review
      <Show when={title()}>
        <span class="sr">, {title()}</span>
      </Show>
    </button>
  );
}

function Review(props: { project: string; close: () => void }): JSX.Element {
  const schedule = useRow("wiki_review_schedule", () => props.project);
  const settings = useSettings();
  const cadence = () => cadenceOf(schedule()?.cadence);
  const online = () => status()?.line === "open";
  // R16 (G35): the switch only where the hub's command takes the field, or its row already carries it.
  const skips = () => takes(settings() ?? [], "wiki.review_schedule_set", "skip_when_inactive") || (!!schedule() && Object.prototype.hasOwnProperty.call(schedule(), "skip_when_inactive"));
  const [said, setSaid] = createSignal<StartSaid>("", { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [thread, setThread] = createSignal("", { ownedWrite: true });
  let starting = false;
  let alive = true;
  onCleanup(() => (alive = false));

  const start = async () => {
    // Held in name and dimmed while the answer is on its way: a second press does nothing (ruling 48).
    if (starting || !online()) return;
    starting = true;
    setWhy("");
    setSaid("starting");
    let out: ReturnType<typeof startOutcome>;
    try {
      out = startOutcome(await send("wiki.review_start", { project: props.project }).answer);
    } catch {
      out = { said: "failed", thread: "", why: START_WORDS.failed };
    }
    starting = false;
    if (!alive) return toast(goneToast(out));
    setSaid(out.said);
    setWhy(out.why);
    if (out.thread) setThread(out.thread);
  };
  /** A start's outcome once the sheet is left: started, with Open thread where the hub named the review's thread. */
  const goneToast = (out: ReturnType<typeof startOutcome>) => {
    if (out.said === "failed") return { text: startToast(out.said), tone: "fault" as const };
    const t = out.thread;
    return {
      text: out.said === "started" ? "Wiki review started" : startToast(out.said),
      actions: t ? [{ label: "Open thread", run: () => openThread(t, props.project, { under: null }) }] : undefined,
    };
  };
  const last = () => thread() || str(schedule()?.last_thread);
  const openLast = () => {
    const t = last();
    if (!t) return;
    props.close();
    openThread(t, props.project);
  };
  /** A choice sent as it is made; refused, the row goes back to what is saved. */
  const set = async (args: Record<string, unknown>, back?: () => void) => {
    try {
      const a = await send("wiki.review_schedule_set", { project: props.project, ...args }).answer;
      if (a.ok) return;
    } catch {
      /* said below */
    }
    back?.();
    toast({ text: "Not saved", tone: "fault" });
  };

  return (
    <div class="wkr">
      <ul class="wkr-does" aria-label="What a review does">
        <For each={DOES}>
          {(line) => (
            <li>
              <Ic i="i-check" class="ic" />
              <span>{line}</span>
            </li>
          )}
        </For>
      </ul>
      <div class="wkr-go">
        <button
          type="button"
          class="wk-btn pri wkr-start"
          aria-disabled={said() === "starting" || !online() ? "true" : undefined}
          aria-describedby="wkr-said"
          onClick={() => void start()}
        >
          Start
        </button>
        <button type="button" class="wk-btn sec wkr-open" aria-disabled={last() ? undefined : "true"} onClick={openLast}>
          {thread() ? "Open the review thread" : "Open the last review"}
        </button>
      </div>
      {/* Keeps its room while it says nothing, so nothing under it moves when it speaks. */}
      <p id="wkr-said" class="wkr-said" data-failed={said() === "failed" ? "" : undefined} role={said() === "failed" ? "alert" : "status"}>
        <Show when={said() === "failed"}>
          <Ic i="i-warn" class="ic wkr-fault" />
        </Show>
        {said() === "failed" ? why() || START_WORDS.failed : said() ? START_WORDS[said() as Exclude<StartSaid, "">] : ""}
      </p>
      <section class="wkr-sch" aria-labelledby="wkr-st">
        <h2 id="wkr-st">Run on schedule</h2>
        <div class="wkr-row">
          <span class="wkr-n" id="wkr-often">
            How often
          </span>
          <Select
            class="wkr-cad"
            aria-labelledby="wkr-often"
            value={cadence()}
            disabled={!online()}
            options={CADENCE_OPTIONS}
            onChange={(v, el) => {
              if (v === cadence()) return;
              // Drawn at once from the device's copy (the command's prediction) until the hub's row comes. Refused, it
              // goes back to what stands now, never a value read before it was sent: a later pick still on its way stays.
              // The answer comes a moment before the copy drops the refused drawing (a microtask later), so `cadence()`
              // may still read it; `Select`'s effect then sets the select to the saved cadence once it moves there.
              void set({ cadence: v }, () => (el.value = cadence()));
            }}
          />
        </div>
        <Show when={skips() && cadence() !== "off"}>
          <div
            class="wkr-row wkr-sw"
            onClick={(e) => {
              // A press anywhere on the row but on the help mark (or the switch, which turns itself) turns the switch.
              const t = e.target as HTMLElement;
              if (!online() || t.closest(".inf, [role=switch], .wkr-tip")) return;
              void set({ skip_when_inactive: !onUnlessOff(schedule()?.skip_when_inactive) });
            }}
          >
            <span class="wkr-n">
              <span id="wkr-skip">Disable when inactive</span>
              <Help id="wkr-skip-h" label="Disable Wiki review when inactive" class={["wkr-inf", "wkr-tip"]}>
                {WORDS.reviewSkip}
              </Help>
            </span>
            <Toggle
              class="u-switch"
              checked={onUnlessOff(schedule()?.skip_when_inactive)}
              disabled={!online()}
              aria-labelledby="wkr-skip"
              onCheckedChange={(on: boolean) => void set({ skip_when_inactive: on })}
            >
              <i />
            </Toggle>
          </div>
        </Show>
      </section>
    </div>
  );
}

/** The sheet itself: mounted once, in the app's frame. */
export function HiveReviewModal(): JSX.Element {
  const close = () => setOpen(null);
  return (
    <Sheet open={!!isOpen()} title="Hive Review" onClose={close} class="wkr-sheet" initialFocus=".wkr-start">
      <Show when={isOpen()} keyed>
        {(project) => <Review project={project} close={close} />}
      </Show>
    </Sheet>
  );
}
