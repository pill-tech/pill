// Add models: one sheet for choosing what may run, wherever that is chosen. OpenCode and Pi open it over every source
// they run on, pill-router over the models it serves by API key. Search, a filter with its counts, and ticks changed
// together: nothing is sent until Apply (`addModels.ts` says what). A row ticked is a model on.
//
// Where the hub searches models.dev (`provider_model_picker`), a model no row answers is looked for there, and one typed
// by its ID is a row too: ticked, either is added to its provider as it is applied. In the setup guide and as a provider
// is added (`setup`), it waits for the provider's list, and Done closes it.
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
import { the } from "../sync";
import { Ic, str } from "../ui";
import { readAccounts } from "./Auth";
import { Why, uid, useAct } from "./Form";
import { EntryMeta } from "./EntryMeta";
import { PROVIDER_MOST, applyCommands, asksFor, changedOf, filtersOf, hasModel, overMost, sheetRows, shownEntries, tickedOf, withTicks } from "./addModels";
import type { AddEntry, Draft, KnownModel, NamedOn } from "./addModels";
import { harnessId } from "./harnessAuth";
import { providerWords } from "../thread/modelHarnesses";
import "../design/add-models.css";

/** Rows drawn at first, and more as the end nears: a router lists hundreds. */
const PAGE = 120;
/** How long a provider may take to list its models before that is said to have failed. */
const LIST_MS = 20_000;
/** models.dev is searched once typing stops this long. */
const TYPED_MS = 200;
const coarse = () => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

/** How a provider's own list came the last time it was asked for. */
export interface Listed {
  at: number;
  ok: boolean;
  found: number;
}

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
  /** Sources a model may be named on, found at models.dev or typed; in Custom ID's place, where the hub searches there. */
  named?: readonly NamedOn[];
  /**
   * Opened in the setup guide, or as a provider is added: for which harness, by its name, and how the list stands (null:
   * not in yet). `source`: the one source it is for, by its key and name; "" over several.
   */
  setup?: { label: string; source: string; from: string; listed: Listed | null };
  /** Opened anywhere else over API providers: the harness, and how their lists stand, for what is said where no model is. */
  lists?: { label: string; listed: Listed | null };
  returnTo?: () => HTMLElement | null;
}): JSX.Element {
  const [q, setQ] = createSignal("");
  const [filter, setFilter] = createSignal("all");
  const [draft, setDraft] = createSignal<Draft>(new Map());
  const [most, setMost] = createSignal(PAGE);
  const [applying, setApplying] = createSignal(false);
  const [looking, setLooking] = createSignal(false);
  const [lookWhy, setLookWhy] = createSignal("");
  /** Models named by their ID and ticked, by row: they stay in the list whatever is searched for next. */
  const [fresh, setFresh] = createSignal<ReadonlyMap<string, AddEntry>>(new Map());
  const [known, setKnown] = createSignal<{ q: string; models: readonly KnownModel[] | null } | null>(null);
  /** The list waited for: the time of the one before it, null for a first. */
  const [since, setSince] = createSignal<{ at: number | null } | null>(null);
  const [late, setLate] = createSignal(false);
  const { why, act, setWhy } = useAct("Not changed", (r) => plainWords(r, ""));
  const list = createListboxController<string, true>();
  const ids = { body: uid("am") };
  let field: HTMLInputElement | undefined;
  let scroller: HTMLDivElement | undefined;

  // A row keeps the place it had as the sheet opened: one turned on elsewhere, or by a batch half taken, never jumps.
  const isOpen = createMemo(() => props.open);
  const lists = () => props.setup ?? props.lists;
  const places = createMemo(() => (isOpen(), new Map<string, number>()));
  createEffect(isOpen, (o) => {
    if (!o) return;
    setQ("");
    setFilter(props.setup?.source ? `source:${props.setup.source}` : "all");
    setFresh(new Map());
    setKnown(null);
    setLate(false);
    // In Settings a list still to come is waited for only where there is nothing else to show.
    setSince(lists() && !lists()!.listed && (props.setup || !props.entries.length) ? { at: null } : null);
    setDraft(new Map());
    setMost(PAGE);
    setWhy("");
    setLookWhy("");
  });
  const waits = createMemo(() => isOpen() && !!since() && !!lists() && (lists()!.listed?.at ?? null) === since()!.at);
  createEffect(waits, (on) => {
    setLate(false);
    if (!on) return;
    const t = setTimeout(() => setLate(true), LIST_MS);
    return () => clearTimeout(t);
  });
  const looks = () => looking() || (waits() && !late());
  const failed = () => !looks() && !!lists() && (late() || lists()!.listed?.ok === false);
  const listed = createMemo(() => {
    if (!isOpen()) return [];
    const at = places();
    for (const e of props.entries) if (!at.has(e.key)) at.set(e.key, at.size);
    return [...props.entries].sort((a, b) => at.get(a.key)! - at.get(b.key)!);
  });
  const rows = createMemo(() => {
    const has = new Set(listed().map((e) => e.key));
    return [...listed(), ...[...fresh().values()].filter((e) => !has.has(e.key))];
  });
  const filters = createMemo(() => filtersOf(rows(), props.by, props.harness === null, props.setup));
  // A filter whose source or ability went (a provider removed) shows everything again.
  const at = () => (filters().some((f) => f.id === filter()) ? filter() : "all");
  const found = createMemo(() => shownEntries(listed(), at(), q()));
  // Where a model is named: the source filtered to, or the only one there is.
  const naming = createMemo((): readonly NamedOn[] => {
    const all = props.harness === null ? [] : (props.named ?? []);
    return at().startsWith("source:") ? all.filter((n) => at() === `source:${n.source}`) : all;
  });
  const words = () => q().trim();
  const asks = createMemo(() => (isOpen() ? asksFor(q(), naming(), found().length) : ""));
  createEffect(asks, (typed) => {
    if (!typed || known()?.q === typed) return;
    let here = true;
    const t = setTimeout(() => {
      const say = (models: readonly KnownModel[] | null) => here && setKnown({ q: typed, models });
      try {
        the()
          .read<{ models?: KnownModel[] }>("models.search", { q: typed, limit: 50 })
          .then((got) => say(got.models ?? []))
          .catch(() => say(null));
      } catch {
        say(null);
      }
    }, TYPED_MS);
    return () => {
      here = false;
      clearTimeout(t);
    };
  });
  const answer = () => (asks() && known()?.q === asks() ? known() : null);
  // What answers what was typed, in its three parts, then what is ticked and answers none of it.
  const parts = createMemo(() => sheetRows({ typed: q(), filter: at(), harness: props.harness ?? "", listed: listed(), fresh: [...fresh().values()].filter((e) => !listed().some((x) => x.key === e.key)), naming: naming(), found: answer()?.models ?? [], draft: draft() }));
  const answers = () => [...parts().matches, ...parts().known, ...parts().typed];
  const shown = createMemo(() => [...answers(), ...parts().selected]);
  const drawn = createMemo(() => shown().slice(0, most()));
  // One way every row is paid for is the list's, not a row's: said on none.
  const tiers = createMemo(() => new Set(rows().flatMap((e) => e.origins)).size > 1);
  const several = () => new Set(rows().map((e) => e.source)).size > 1;
  const ticked = createMemo(() => rows().filter((e) => tickedOf(e, draft())).length);
  const changes = createMemo(() => changedOf(rows(), draft()).length);
  const over = createMemo(() => overMost(rows(), draft()));
  const can = () => !applying() && !over() && (props.setup ? ticked() > 0 : changes() > 0);

  const tick = (ticks: ReadonlyArray<readonly [string, boolean]>) => {
    const all = [...new Map([...rows(), ...shown()].map((e) => [e.key, e] as const)).values()];
    const want = new Set(ticks.filter(([, on]) => on).map(([key]) => key));
    const added = all.filter((e) => e.fresh && want.has(e.key));
    if (added.length) setFresh((was) => new Map([...was, ...added.map((e) => [e.key, e] as const)]));
    setDraft((d) => withTicks(all, d, ticks));
  };
  // Ticked together: the sources' own that answer, never all that models.dev found. Cleared: whatever is in sight.
  const tickShown = (on: boolean) => tick((on ? parts().matches : shown()).map((e) => [e.key, on] as const));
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
    if (sending || !can()) return;
    if (!changes()) return props.onClose();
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
      const before = lists()?.listed?.at ?? null;
      const why = await props.onRefresh();
      setLookWhy(why);
      // Asked for: the list itself comes a moment after.
      if (!why && lists()) setSince({ at: before });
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
      // Nothing of the sources' own answers: there is none to tick, and "all ticked" would clear the rest.
      const all = parts().matches;
      if (all.length) tickShown(!all.every((x) => tickedOf(x, draft())));
    }
  };

  /** Whether the filter has a row at all, whatever is typed: a source just added has none until its list is in. */
  const here = createMemo(() => shownEntries(rows(), at(), "").length > 0);
  // Said where nothing answers, over whatever else is ticked.
  const none = () => {
    if (asks() && !answer()) return "Searching models.dev";
    if (looks() && !here()) return "Looking for models";
    if (words()) return `No model called ${words()}`;
    if (failed() && !here()) return "Couldn't list models";
    if (here()) return "No model here";
    return lists()?.listed?.found ? `No models ${lists()!.label} can run` : "No models listed yet";
  };
  // What is under the rows there are: models.dev away, and in the setup guide a list still coming or not come.
  const note = () => (answer()?.models === null ? "models.dev unreachable" : words() || !drawn().length || !props.setup ? "" : looks() ? "Looking for models" : failed() ? "Couldn't list models" : "");
  return (
    <Sheet
      open={props.open}
      wide
      class="am-sh"
      title="Add models"
      onClose={close}
      onAway={props.onClose}
      canDrag={() => !sending}
      // Under a finger the search would bring the keys up over the list: Close has the focus there.
      initialFocus={props.setup && coarse() ? undefined : ".am-q"}
      returnTo={props.returnTo}
      foot={
        <>
          <Show when={!props.setup}>
            <Btn disabled={applying()} onClick={close}>
              Cancel
            </Btn>
          </Show>
          <Btn kind="pri" aria-disabled={can() ? undefined : "true"} aria-busy={applying() ? "true" : undefined} onClick={() => void apply()}>
            {props.setup ? "Done" : applying() ? "Applying" : "Apply"}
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
          <IconBtn icon="i-loop" class={looks() ? "am-look on" : "am-look"} label={looks() ? "Refreshing models" : "Refresh models"} disabled={looks()} onClick={() => void refresh()} />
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
            <span class={over() ? "ms-tok fault" : "ms-tok"}>{over() ? `${over()} of ${PROVIDER_MOST}` : `${ticked()} selected`}</span>
            <Show when={!props.setup && changes()}>
              <span class="ms-tok am-moved">{changes() === 1 ? "1 change" : `${changes()} changes`}</span>
            </Show>
          </span>
          <span class="am-acts">
            <Btn kind="quiet" disabled={!parts().matches.some((e) => !tickedOf(e, draft()))} onClick={() => tickShown(true)}>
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
          <Show when={!answers().length}>
            <p class="u-set-none am-none" role="status">
              {none()}
            </p>
            <Show when={failed() && !here() && !words()}>
              <Btn icon="i-loop" onClick={() => void refresh()}>
                Refresh models
              </Btn>
            </Show>
          </Show>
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
              {(e, i) => (
                <>
                  <Show when={e().key === parts().known[0]?.key}>
                    <div class="am-sec" role="presentation">
                      <span class="am-sec-n">models.dev</span>
                      <Show when={naming()[0]?.lists}>
                        <span class="ms-tok">{`Not listed by ${naming()[0]!.from}`}</span>
                      </Show>
                    </div>
                  </Show>
                  <Show when={e().key === parts().selected[0]?.key}>
                    <div class="am-sec" role="presentation">
                      <span class="am-sec-n">Selected</span>
                    </div>
                  </Show>
                  <Line e={e()} first={i() === 0} from={several() || naming().length > 1} tier={tiers()} add={parts().typed.some((x) => x.key === e().key)} />
                </>
              )}
            </For>
          </Listbox>
          <Show when={note()}>
            <p class="u-set-none am-none am-note" role="status">
              {note()}
            </p>
          </Show>
        </div>
        <Show when={props.harness !== null && !props.named && props.custom?.length}>
          <CustomId harness={props.harness!} providers={props.custom!} />
        </Show>
        <Why why={why() || lookWhy()} />
      </div>
    </Sheet>
  );
}

/** A row's tick: an open circle to fill, then the filled one with the app's check in it. */
function Tick(): JSX.Element {
  return (
    <span class="am-ck" aria-hidden="true">
      <Ic i="i-check" class="u-ic" />
    </span>
  );
}

/**
 * One model on one source: its tick, its name over what it is and can do, and at the row's end where it comes from over
 * how much it holds, so either reads down the list as a column.
 */
function Line(props: { e: AddEntry; first: boolean; from: boolean; /** How it is paid for, where the rows differ in it. */ tier: boolean; /** Typed, and in no list: the row adds it. */ add?: boolean }): JSX.Element {
  const name = () => (props.add ? `Add "${props.e.model}"` : props.e.label);
  // Named by its ID, that exact ID is what is sent: said wherever the row's name is not it.
  const id = () => (props.e.fresh && !props.add && props.e.label !== props.e.model ? props.e.model : "");
  const said = () => [name(), id(), props.from ? props.e.from : "", ...(props.tier ? props.e.origins : []), ...props.e.caps, props.e.context, props.e.available ? "" : "Unavailable"].filter(Boolean).join(", ");
  return (
    <ListboxItem class="am-row" value={props.e.key} label={name()} aria-label={said()} data-first={props.first ? "" : undefined}>
      <Tick />
      <span class={props.e.available ? "am-t" : "am-t am-off"}>
        <span class="am-n" title={props.e.model}>
          {name()}
        </span>
        <Show when={props.from}>
          <span class="am-from">{props.e.from}</span>
        </Show>
        <Show when={props.e.fresh} fallback={<EntryMeta e={props.e} tier={props.tier} context={false} />}>
          <Show when={id() || props.e.caps.length}>
            <span class="am-known">
              <Show when={id()}>
                <code>{id()}</code>
              </Show>
              <EntryMeta e={props.e} tier={false} context={false} />
            </span>
          </Show>
        </Show>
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
