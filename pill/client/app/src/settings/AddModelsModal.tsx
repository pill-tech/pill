// Add models: one sheet for choosing what may run, wherever that is chosen. OpenCode and Pi open it over every source
// they run on, pill-router over the models it serves by API key. Search, a filter with its counts, and ticks changed
// together: nothing is sent until Apply (`addModels.ts` says what). A row ticked is a model on.
//
// The keys: the search has the focus as it opens; Down goes to the list, Up from its first row back; Space ticks,
// Enter applies from either, Escape closes.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Listbox, ListboxItem, createListboxController } from "@ui-sdk/solid/listbox";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Select } from "../Select";
import { Btn, IconBtn } from "../kit/Button";
import { Sheet } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { plainWords } from "../shell/refusals";
import { Ic, str } from "../ui";
import { readAccounts } from "./Auth";
import { Why, uid, useAct } from "./Form";
import { EntryMeta } from "./EntryMeta";
import { applyCommands, changedOf, filtersOf, hasModel, shownEntries, tickedOf, withTicks } from "./addModels";
import type { AddEntry, Draft } from "./addModels";
import { harnessId } from "./harnessAuth";
import { providerWords } from "../thread/modelHarnesses";
import "../design/add-models.css";

/** Rows drawn at first, and more as the end nears: a router lists hundreds. */
const PAGE = 120;

export function AddModelsModal(props: {
  open: boolean;
  onClose: () => void;
  entries: readonly AddEntry[];
  /** The harness the ticks are for; null for pill-router's own switches. */
  harness: string | null;
  /** What the filters narrow by: the harness's sources, or what a model can do. */
  by: "source" | "ability";
  /** Looks at every source again; why one could not be, or "". */
  onRefresh: () => Promise<string>;
  /** Providers a model may be named on by hand (`customIdProviders`); none, no Custom ID. */
  custom?: readonly Row[];
}): JSX.Element {
  const [q, setQ] = createSignal("");
  const [filter, setFilter] = createSignal("all");
  const [draft, setDraft] = createSignal<Draft>(new Map());
  const [most, setMost] = createSignal(PAGE);
  const [applying, setApplying] = createSignal(false);
  const [looking, setLooking] = createSignal(false);
  const [lookWhy, setLookWhy] = createSignal("");
  const { why, act, setWhy } = useAct("Not changed", (r) => plainWords(r, ""));
  const list = createListboxController<string, true>();
  const ids = { body: uid("am") };
  let field: HTMLInputElement | undefined;
  let scroller: HTMLDivElement | undefined;

  // A row keeps the place it had as the sheet opened: one turned on elsewhere, or by a batch half taken, never jumps.
  const isOpen = createMemo(() => props.open);
  const places = createMemo(() => (isOpen(), new Map<string, number>()));
  createEffect(isOpen, (o) => {
    if (!o) return;
    setQ("");
    setFilter("all");
    setDraft(new Map());
    setMost(PAGE);
    setWhy("");
    setLookWhy("");
  });
  const rows = createMemo(() => {
    if (!isOpen()) return [];
    const at = places();
    for (const e of props.entries) if (!at.has(e.key)) at.set(e.key, at.size);
    return [...props.entries].sort((a, b) => at.get(a.key)! - at.get(b.key)!);
  });
  const filters = createMemo(() => filtersOf(rows(), props.by));
  // A filter whose source or ability went (a provider removed) shows everything again.
  const at = () => (filters().some((f) => f.id === filter()) ? filter() : "all");
  const shown = createMemo(() => shownEntries(rows(), at(), q()));
  const drawn = createMemo(() => shown().slice(0, most()));
  const several = () => new Set(rows().map((e) => e.source)).size > 1;
  const ticked = createMemo(() => rows().filter((e) => tickedOf(e, draft())).length);
  const changes = createMemo(() => changedOf(rows(), draft()).length);

  const tick = (ticks: ReadonlyArray<readonly [string, boolean]>) => setDraft((d) => withTicks(rows(), d, ticks));
  const tickShown = (on: boolean) => tick(shown().map((e) => [e.key, on] as const));
  const narrow = (go: () => void) => {
    go();
    setMost(PAGE);
    if (scroller) scroller.scrollTop = 0;
  };
  const more = () => most() < shown().length && setMost((n) => n + PAGE);

  // While a batch is on its way the sheet stays: what the hub refuses is said here.
  let sending = false;
  const close = () => {
    if (!sending) props.onClose();
  };
  const apply = async () => {
    if (sending || !changes()) return;
    sending = true;
    setApplying(true);
    try {
      // One the hub refuses stops the rest: what it took has settled, what it did not stays ticked, with why.
      for (const c of applyCommands(rows(), draft(), props.harness)) if (!(await act(c.name, c.args))) return void readAccounts();
      void readAccounts();
      props.onClose();
    } finally {
      sending = false;
      setApplying(false);
    }
  };
  const refresh = async () => {
    if (looking()) return;
    setLooking(true);
    setLookWhy("");
    try {
      setLookWhy(await props.onRefresh());
    } finally {
      setLooking(false);
    }
  };

  // Heard before the list's own keys: there Enter would tick, and Ctrl+A would take only the rows drawn.
  const keys = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    const inField = e.target === field;
    const option = (e.target as Element | null)?.closest?.<HTMLElement>('[role="option"]') ?? null;
    if (!inField && !option) return;
    const take = () => (e.preventDefault(), e.stopPropagation());
    if (e.key === "Enter") return take(), void apply();
    if (inField && e.key === "ArrowDown") {
      const first = drawn()[0];
      if (!first) return;
      take();
      list.highlight(first.key);
      list.focus();
    } else if (option && e.key === "ArrowUp" && !e.shiftKey && option.dataset.first !== undefined) {
      take();
      field?.focus();
    } else if (option && e.key.toLowerCase() === "a" && (e.metaKey || e.ctrlKey)) {
      take();
      tickShown(!shown().every((x) => tickedOf(x, draft())));
    }
  };

  const none = () => (looking() ? "Looking for models" : q().trim() ? `No model called ${q().trim()}` : rows().length ? "No model here" : "No models listed yet");
  return (
    <Sheet
      open={props.open}
      wide
      class="am-sh"
      title="Add models"
      onClose={close}
      onAway={props.onClose}
      canDrag={() => !sending}
      initialFocus=".am-q"
      foot={
        <>
          <Btn disabled={applying()} onClick={close}>
            Cancel
          </Btn>
          <Btn kind="pri" aria-disabled={changes() && !applying() ? undefined : "true"} aria-busy={applying() ? "true" : undefined} onClick={() => void apply()}>
            {applying() ? "Applying" : "Apply"}
          </Btn>
        </>
      }
    >
      <div class="am" ref={(el) => el.addEventListener("keydown", keys, true)}>
        <div class="am-find">
          <label class="am-field">
            <Ic i="i-search" class="u-ic" />
            <span class="sr">Search models</span>
            <input ref={(el) => (field = el)} class="u-input am-q" type="search" placeholder="Search models" value={q()} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" enterkeyhint="search" onInput={(e) => narrow(() => setQ(e.currentTarget.value))} />
          </label>
          <IconBtn icon="i-loop" class={looking() ? "am-look on" : "am-look"} label={looking() ? "Refreshing models" : "Refresh models"} disabled={looking()} onClick={() => void refresh()} />
        </div>
        <Show when={filters().length > 1}>
          <SegmentedControl class="am-filters" aria-label="Show" value={at()} onValueChange={(v: string | null) => v && narrow(() => setFilter(v))}>
            <For each={filters()} keyed={(f) => f.id}>
              {(f) => (
                <SegmentedControlItem value={f().id}>
                  <span class="am-fn">{f().name}</span>
                  <span class="am-c">{f().n}</span>
                </SegmentedControlItem>
              )}
            </For>
          </SegmentedControl>
        </Show>
        <div class="am-tools">
          <span class="am-counts" role="status">
            <span class="ms-tok">{`${ticked()} selected`}</span>
            <Show when={changes()}>
              <span class="ms-tok am-moved">{changes() === 1 ? "1 change" : `${changes()} changes`}</span>
            </Show>
          </span>
          <span class="am-acts">
            <Btn kind="quiet" disabled={!shown().some((e) => !tickedOf(e, draft()))} onClick={() => tickShown(true)}>
              Select visible
            </Btn>
            <Btn kind="quiet" disabled={!shown().some((e) => tickedOf(e, draft()))} onClick={() => tickShown(false)}>
              Clear
            </Btn>
          </span>
        </div>
        <div
          class="am-list"
          ref={(el) => (scroller = el)}
          onScroll={(e) => {
            const s = e.currentTarget;
            if (s.scrollHeight - s.scrollTop - s.clientHeight < 400) more();
          }}
        >
          <Listbox
            id={ids.body}
            class="am-rows"
            multiple
            loop={false}
            aria-label="Models"
            controller={list}
            value={drawn()
              .filter((e) => tickedOf(e, draft()))
              .map((e) => e.key)}
            onValueChange={(next: string[]) => {
              const want = new Set(next);
              tick(drawn().map((e) => [e.key, want.has(e.key)] as const));
            }}
            onHighlight={(key: string | null) => key !== null && key === drawn().at(-1)?.key && more()}
          >
            <For each={drawn()} keyed={(e) => e.key}>
              {(e, i) => <Line e={e()} first={i() === 0} from={several()} />}
            </For>
          </Listbox>
          <Show when={!shown().length}>
            <p class="u-set-none am-none" role="status">
              {none()}
            </p>
          </Show>
        </div>
        <Show when={props.harness !== null && props.custom?.length}>
          <CustomId harness={props.harness!} providers={props.custom!} />
        </Show>
        <Why why={why() || lookWhy()} />
      </div>
    </Sheet>
  );
}

/** A row's tick, drawn: an open circle to fill, then the filled one with its check. */
function Tick(): JSX.Element {
  return (
    <svg class="am-ck" viewBox="0 0 20 20" aria-hidden="true">
      <circle cx="10" cy="10" r="9.200" />
      <path d="m5.900 10.300 2.800 2.800 5.400-5.900" />
    </svg>
  );
}

/**
 * One model on one source: its tick, its name over what it is and can do, and at the row's end where it comes from over
 * how much it holds, so either reads down the list as a column.
 */
function Line(props: { e: AddEntry; first: boolean; from: boolean }): JSX.Element {
  const said = () => [props.e.label, props.from ? props.e.from : "", ...props.e.origins, ...props.e.caps, props.e.context, props.e.available ? "" : "Unavailable"].filter(Boolean).join(", ");
  return (
    <ListboxItem class="am-row" value={props.e.key} label={props.e.label} aria-label={said()} data-first={props.first ? "" : undefined}>
      <Tick />
      <span class={props.e.available ? "am-t" : "am-t am-off"}>
        <span class="am-n" title={props.e.model}>
          {props.e.label}
        </span>
        <Show when={props.from}>
          <span class="am-from">{props.e.from}</span>
        </Show>
        <EntryMeta e={props.e} context={false} />
        <Show when={props.e.context}>
          <span class="am-ctx">{props.e.context}</span>
        </Show>
      </span>
    </ListboxItem>
  );
}

/**
 * A model named by its ID on a provider that lists none: added there off, then on for this harness alone. One it has
 * already is left as it is there: off, it would go off for every other harness on it.
 */
function CustomId(props: { harness: string; providers: readonly Row[] }): JSX.Element {
  const [picked, setPicked] = createSignal("");
  const [id, setId] = createSignal("");
  const { why, busy, act, setWhy } = useAct("Not added", (r) => plainWords(r, ""));
  const provider = () => props.providers.find((p) => str(p.name) === picked()) ?? props.providers[0]!;
  const add = async () => {
    const model = id().trim();
    if (!model || busy()) return;
    if (/\s/.test(model)) return void setWhy("IDs have no spaces");
    const account = str(provider().name);
    const had = hasModel(provider(), model);
    if (!had && !(await act("account.set_model", { account, model, enabled: false }))) return;
    if (!(await act("harness.set_models", { harness: harnessId(props.harness), source: `api:${account}`, models: { [model]: true } }))) {
      // It is on the provider all the same, off: said, so it is not named there a second time.
      const reason = why();
      setWhy([had ? "Not turned on" : `Added to ${providerWords(provider())}, off`, reason === "Not added" ? "" : reason].filter(Boolean).join(". "));
      return void readAccounts();
    }
    setId("");
    toast(`${model} added`);
    void readAccounts();
  };
  return (
    <details class="am-custom">
      <summary>
        <Ic i="i-chev" class="u-ic" />
        Custom ID
      </summary>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <Show when={props.providers.length > 1}>
          <Select aria-label="Provider" value={str(provider().name)} options={props.providers.map((p) => ({ value: str(p.name), name: providerWords(p) }))} onChange={(v) => setPicked(v)} />
        </Show>
        <input class="u-input mono am-id" type="text" aria-label={`Model ID at ${providerWords(provider())}`} placeholder="Model ID" value={id()} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" onInput={(e) => (setId(e.currentTarget.value), setWhy(""))} />
        <Btn type="submit" disabled={!id().trim() || busy()}>
          Add
        </Btn>
      </form>
      <Why why={why()} />
    </details>
  );
}
