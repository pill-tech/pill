// Settings, Usage: the usage time zone, the used models the hub found no
// price for, and every model's price per million tokens, bundled or the
// member's own. A price opens simple (input, output, cache read and write,
// and the day it starts), with context-length tiers and peak windows each
// behind a disclosure. Saved as one R4A `{op: "price"}` change; an own price
// can be reset to the bundled one (`drop_price`).

import { For, Show, createContext, createEffect, createMemo, createSignal, onCleanup, untrack, useContext } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { PriceView, UsageChange, UsageSettings as Settings, WeekDay } from "@pill/sync";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { SwitchIn, uid } from "../settings/Form";
import { plainWords } from "../shell/refusals";
import { link, the } from "../sync";
import { Select } from "../Select";
import { Ic } from "../ui";
import { Btn } from "../kit/Button";
import { Row as LRow, Sec } from "../kit/Row";
import { readUsageAgain } from "./usageStore";
import {
  DAYS,
  MAX_TIERS,
  MAX_WINDOWS,
  changeOf,
  checkDraft,
  daysWords,
  decimalText,
  draftOf,
  dropAt,
  hasTiers,
  hasWindows,
  newTier,
  newWindow,
  parseDecimal,
  priceRefusal,
  movedOf,
  priceRows,
  rateWords,
  resetOf,
  rowSummary,
  sameDecimal,
  scheduled,
  searchRows,
  splitDraft,
  unpricedOf,
  windowMode,
} from "./pricing";
import type { CatalogPlan, PriceDraft, PriceRow, PricingRead, RateSet, TierDraft, Unpriced, WindowDraft } from "./pricing";
import { ZoneSelect, systemZone, zoneOptions } from "../settings/zones";
import "../design/settings-fix.css";
import "../design/r5b-accounts-usage.css";

const [presetModel, setPresetModel] = createSignal<string | null>(null, { ownedWrite: true });

/** Opens the price editor on a model (the ledger's "Set a price"). */
export function priceFor(model: string): void {
  setPresetModel(model);
}

/** The model prices listed before a search or "Show all". */
const FIRST = 12;

/** What `usage_settings` answers, with the built-in plans it also carries. */
type Got = Settings & { planCatalog?: CatalogPlan[] };

/** Whether the open price editor has tried to save: from then on, a field whose text is not a number is marked so. */
const Tried = createContext<() => boolean>(() => false);

/**
 * A decimal typed as text, kept as typed: `0.`, `.5` or `2.50` stay on screen while the draft holds their number (a
 * number field reads `0.` as empty, and a number written back drops the dot). The text follows the draft only when
 * the draft's number differs from what the text says.
 */
function DecimalIn(props: { value: number | null; onInput: (v: number | null) => void; label: string; placeholder?: string }): JSX.Element {
  const [text, setText] = createSignal(untrack(() => decimalText(props.value)), { ownedWrite: true });
  const tried = useContext(Tried);
  createEffect(
    () => props.value,
    (v) => {
      if (!sameDecimal(v, parseDecimal(untrack(text)))) setText(decimalText(v));
    },
  );
  return (
    <input
      type="text"
      inputmode="decimal"
      autocomplete="off"
      autocorrect="off"
      spellcheck="false"
      placeholder={props.placeholder ?? ""}
      value={text()}
      aria-label={props.label}
      aria-invalid={tried() && props.value !== null && Number.isNaN(props.value) ? "true" : undefined}
      onInput={(e) => {
        const raw = e.currentTarget.value;
        setText(raw);
        props.onInput(parseDecimal(raw));
      }}
    />
  );
}

/** A rate per million tokens: dollars, cents and below allowed. Empty is not given. */
function RateIn(props: { label: string; value: number | null; onInput: (v: number | null) => void; placeholder?: string }): JSX.Element {
  return (
    <label class="r5p-f">
      <span class="kl">{props.label}</span>
      <span class="fld num r5p-in">
        <span class="r5p-cur" aria-hidden="true">
          $
        </span>
        <DecimalIn value={props.value} onInput={props.onInput} placeholder={props.placeholder} label={`${props.label}, dollars per million tokens`} />
      </span>
    </label>
  );
}

/**
 * Input, output, cache read and cache write: one write rate, or 5-minute and 1-hour apart. The first write field stays
 * put when they split or join (only its label and what it sets change), so what is typed in it is kept.
 */
function Rates(props: { rates: RateSet; split: boolean; onChange: (r: RateSet) => void; optional?: boolean; base?: RateSet }): JSX.Element {
  const set = (k: keyof RateSet) => (v: number | null) => props.onChange({ ...props.rates, [k]: v });
  const hint = (k: keyof RateSet) => (props.optional ? "Same" : decimalText(props.base?.[k] ?? null));
  return (
    <div class="r5p-grid">
      <RateIn label="Input" value={props.rates.in} onInput={set("in")} placeholder={hint("in")} />
      <RateIn label="Output" value={props.rates.out} onInput={set("out")} placeholder={hint("out")} />
      <RateIn label="Cache read" value={props.rates.read} onInput={set("read")} placeholder={hint("read")} />
      <RateIn
        label={props.split ? "Write 5 min" : "Cache write"}
        value={props.rates.write5m}
        onInput={(v) => props.onChange(props.split ? { ...props.rates, write5m: v } : { ...props.rates, write5m: v, write1h: v })}
        placeholder={hint("write5m")}
      />
      <Show when={props.split}>
        <RateIn label="Write 1 hour" value={props.rates.write1h} onInput={set("write1h")} placeholder={hint("write1h")} />
      </Show>
    </div>
  );
}

function TierRow(props: { tier: TierDraft; split: boolean; bad: string; onChange: (t: TierDraft) => void; onRemove: () => void; n: number }): JSX.Element {
  const id = uid("tr");
  return (
    <li class="r5p-rule" aria-labelledby={id}>
      <div class="r5p-rh">
        <label class="r5p-f r5p-above">
          <span class="kl" id={id}>
            Above
          </span>
          <span class="fld num">
            <input type="text" inputmode="numeric" autocorrect="off" spellcheck="false" placeholder="200K" value={props.tier.above} aria-label={`Tier ${props.n}, above how many prompt tokens`} onInput={(e) => props.onChange({ ...props.tier, above: e.currentTarget.value })} />
          </span>
          <span class="q">tokens</span>
        </label>
        <button type="button" class="ib" aria-label={`Remove tier ${props.n}`} onClick={props.onRemove}>
          <Ic i="i-x" class="ic s" />
        </button>
      </div>
      <Rates rates={props.tier.rates} split={props.split} onChange={(rates) => props.onChange({ ...props.tier, rates })} />
      <Show when={props.bad}>
        <p class="why" role="alert">
          {props.bad}
        </p>
      </Show>
    </li>
  );
}

function WindowRow(props: { win: WindowDraft; split: boolean; bad: string; onChange: (w: WindowDraft) => void; onRemove: () => void; n: number }): JSX.Element {
  const w = () => props.win;
  const id = uid("pw");
  const put = (patch: Partial<WindowDraft>) => props.onChange({ ...w(), ...patch });
  const flip = (d: WeekDay) => put({ days: w().days.includes(d) ? w().days.filter((x) => x !== d) : [...w().days, d] });
  const zones = createMemo(() => zoneOptions(w().tz, undefined, "UTC").map((o) => (o.value === "auto" ? { value: systemZone(), name: `This device (${systemZone()})` } : o)));
  return (
    <li class="r5p-rule" aria-labelledby={id}>
      <div class="r5p-rh">
        <label class="r5p-f r5p-label">
          <span class="kl" id={id}>
            Name
          </span>
          <span class="fld">
            <input type="text" maxlength={64} placeholder={`Window ${props.n}`} value={w().label} aria-label={`Window ${props.n} name`} onInput={(e) => put({ label: e.currentTarget.value })} />
          </span>
        </label>
        <button type="button" class="ib" aria-label={`Remove window ${props.n}`} onClick={props.onRemove}>
          <Ic i="i-x" class="ic s" />
        </button>
      </div>
      <div class="r5p-days" role="group" aria-label={`Window ${props.n} days`}>
        <For each={DAYS}>
          {([d, short, long]) => (
            <button type="button" class="r5p-day" aria-pressed={w().days.includes(d) ? "true" : "false"} aria-label={long} title={long} onClick={() => flip(d)}>
              {short}
            </button>
          )}
        </For>
        <span class="q r5p-dw">{daysWords(w().days)}</span>
      </div>
      <div class="r5p-when">
        <label class="r5p-f">
          <span class="kl">From</span>
          <span class="fld num">
            <input type="time" value={w().start} aria-label={`Window ${props.n} starts`} onInput={(e) => put({ start: e.currentTarget.value })} />
          </span>
        </label>
        <label class="r5p-f">
          <span class="kl">To</span>
          <span class="fld num">
            <input type="time" value={w().end} aria-label={`Window ${props.n} ends`} onInput={(e) => put({ end: e.currentTarget.value })} />
          </span>
        </label>
        <label class="r5p-f r5p-tz">
          <span class="kl">Time zone</span>
          <Select
            aria-label={`Window ${props.n} time zone`}
            value={w().tz}
            options={zones()}
            onChange={(v) => put({ tz: v })}
          />
        </label>
      </div>
      <SegmentedControl class="seg r5p-mode" aria-label={`Window ${props.n} pricing`} value={w().mode} onValueChange={(v: string | null) => v && props.onChange(windowMode(w(), v as WindowDraft["mode"]))}>
        <SegmentedControlItem value="multiplier">Multiplier</SegmentedControlItem>
        <SegmentedControlItem value="rates">Own rates</SegmentedControlItem>
      </SegmentedControl>
      <Show
        when={w().mode === "multiplier"}
        fallback={<Rates rates={w().rates} split={props.split} optional onChange={(rates) => put({ rates })} />}
      >
        <label class="r5p-f r5p-mul">
          <span class="kl">Multiplier</span>
          <span class="fld num">
            <DecimalIn value={w().multiplier} onInput={(multiplier) => put({ multiplier })} label={`Window ${props.n} multiplier`} />
          </span>
          <span class="q">x</span>
        </label>
      </Show>
      <Show when={props.bad}>
        <p class="why" role="alert">
          {props.bad}
        </p>
      </Show>
    </li>
  );
}

/**
 * One model's price, simple first: tiers and windows open on demand. A model with own prices lists them by the day
 * each starts (`owns`), to open, remove or add another.
 */
function PriceEditor(props: {
  name: string;
  draft: PriceDraft;
  owns: PriceView[];
  busy: boolean;
  why: string;
  onSave: (d: PriceDraft) => void;
  onReset: (d: PriceDraft) => void;
  onCancel: () => void;
  onOpenAt: (at: string) => void;
  onDropAt: (from: string) => void;
}): JSX.Element {
  const [d, setD] = createSignal<PriceDraft>(props.draft, { ownedWrite: true });
  const [tried, setTried] = createSignal(false);
  const problem = createMemo(() => checkDraft(d(), props.owns.map((p) => p.from)));
  const shown = () => (tried() ? problem() : null);
  const badAt = (at: string) => (shown()?.at === at ? shown()!.words : "");
  const put = (patch: Partial<PriceDraft>) => setD((x) => ({ ...x, ...patch }));
  const ids = { h: uid("pe"), from: uid("pf"), split: uid("ps") };
  return (
    <form
      class="stf r5p-ed"
      aria-labelledby={ids.h}
      onSubmit={(e) => {
        e.preventDefault();
        setTried(true);
        if (!problem() && !props.busy) props.onSave(d());
      }}
    >
      <Tried value={tried}>
        <h3 id={ids.h}>{props.name}</h3>
        <Rates rates={d().base} split={d().split} onChange={(base) => put({ base })} />
        <Show when={badAt("base")}>
          <p class="why" role="alert">
            {badAt("base")}
          </p>
        </Show>
        <div class="r5p-opts">
          <label class="r5p-f r5p-from">
            <span class="kl" id={ids.from}>
              Starts
            </span>
            <span class="fld num">
              <input type="date" value={d().from} aria-labelledby={ids.from} onInput={(e) => put({ from: e.currentTarget.value })} />
            </span>
          </label>
          <span class="r5p-split">
            <span class="kl" id={ids.split}>
              Separate 1 hour cache write
            </span>
            <SwitchIn id={ids.split} checked={d().split} onChange={(on) => setD((x) => splitDraft(x, on))} />
          </span>
        </div>
        <Show when={badAt("from")}>
          <p class="why" role="alert">
            {badAt("from")}
          </p>
        </Show>

        <Show when={props.owns.length}>
          <details class="r5p-more" open={props.owns.length > 1 || !d().own}>
            <summary>
              <Ic i="i-chev" class="ic s" />
              <span>Dated prices</span>
              <span class="num q">{props.owns.length}</span>
            </summary>
            <div class="r5p-body">
              <ul class="r5p-dated">
                <For each={props.owns} keyed={(p) => p.from}>
                  {(p) => (
                    <li aria-current={d().own?.from === p().from ? "true" : undefined}>
                      <span class="num r5p-dd">{p().from}</span>
                      <span class="q num r5p-dr">
                        <bdi>
                          {rateWords(p().usdIn)} in, {rateWords(p().usdOut)} out
                        </bdi>
                      </span>
                      <Show when={d().own?.from !== p().from}>
                        <Btn kind="quiet" class="r5p-open" aria-label={`Open the price from ${p().from}`} disabled={props.busy} onClick={() => props.onOpenAt(p().from)}>
                          Open
                        </Btn>
                      </Show>
                      <button type="button" class="ib" aria-label={`Remove the price from ${p().from}`} disabled={props.busy} onClick={() => props.onDropAt(p().from)}>
                        <Ic i="i-x" class="ic s" />
                      </button>
                    </li>
                  )}
                </For>
              </ul>
              <Show when={d().own}>
                <button type="button" class="btn ton r5p-add" disabled={props.busy} onClick={() => props.onOpenAt("new")}>
                  Add a dated price
                </button>
              </Show>
            </div>
          </details>
        </Show>

        <details class="r5p-more" open={d().tiers.length > 0}>
          <summary>
            <Ic i="i-chev" class="ic s" />
            <span>Context-length tiers</span>
            <Show when={d().tiers.length}>
              <span class="num q">{d().tiers.length}</span>
            </Show>
          </summary>
          <div class="r5p-body">
            <ul class="r5p-rules">
              <For each={d().tiers} keyed={(t) => t.key}>
                {(t, i) => (
                  <TierRow
                    tier={t()}
                    n={i() + 1}
                    split={d().split}
                    bad={badAt(t().key)}
                    onChange={(next) => put({ tiers: d().tiers.map((x) => (x.key === next.key ? next : x)) })}
                    onRemove={() => put({ tiers: d().tiers.filter((x) => x.key !== t().key) })}
                  />
                )}
              </For>
            </ul>
            <Show when={d().tiers.length < MAX_TIERS}>
              <button type="button" class="btn ton r5p-add" onClick={() => put({ tiers: [...d().tiers, newTier(d().tiers.length ? "" : "200K")] })}>
                Add tier
              </button>
            </Show>
          </div>
        </details>

        <details class="r5p-more" open={d().windows.length > 0}>
          <summary>
            <Ic i="i-chev" class="ic s" />
            <span>Peak and off-peak hours</span>
            <Show when={d().windows.length}>
              <span class="num q">{d().windows.length}</span>
            </Show>
          </summary>
          <div class="r5p-body">
            <ul class="r5p-rules">
              <For each={d().windows} keyed={(w) => w.key}>
                {(w, i) => (
                  <WindowRow
                    win={w()}
                    n={i() + 1}
                    split={d().split}
                    bad={badAt(w().key)}
                    onChange={(next) => put({ windows: d().windows.map((x) => (x.key === next.key ? next : x)) })}
                    onRemove={() => put({ windows: d().windows.filter((x) => x.key !== w().key) })}
                  />
                )}
              </For>
            </ul>
            <Show when={d().windows.length < MAX_WINDOWS}>
              <button type="button" class="btn ton r5p-add" onClick={() => put({ windows: [...d().windows, newWindow("UTC")] })}>
                Add window
              </button>
            </Show>
          </div>
        </details>

        <Show when={props.why}>
          <p class="why" role="alert">
            {props.why}
          </p>
        </Show>
        <div class="set stfa r5p-acts">
          <Show when={props.owns.length}>
            <button type="button" class="btn ton r5p-reset" disabled={props.busy} onClick={() => props.onReset(d())}>
              Reset to default
            </button>
          </Show>
          <button type="button" class="btn ton" onClick={props.onCancel}>
            Cancel
          </button>
          <button type="submit" class="btn pri" disabled={props.busy}>
            Save
          </button>
        </div>
      </Tried>
    </form>
  );
}

/**
 * Settings 6 (UNIFIED_SPEC 9, "Usage, a pointer"): the Usage tab's two settings move to their areas. "Days begin in"
 * is a row of General (`useDaysBeginIn`, below) and the prices are Models' page "Model prices" (`ModelPricesPart`,
 * which Models mounts). Usage's figures stay on the Usage screen. Until Settings 1 retires the window's tabs, the
 * Usage tab draws both as it did (`UsageSettingsPart`).
 */
export function ModelPricesPart(): JSX.Element {
  return <UsageSettingsPart only="prices" />;
}

/**
 * Where Usage's day begins, for General's row "Days begin in": the zone saved for Usage (empty: the hub's own), the
 * hub's zone, what could not be read, and the write (`usage_settings {op: "tz"}`). A refusal is answered in its words.
 */
export function useDaysBeginIn() {
  const [got, setGot] = createSignal<{ tz: string; machineTz: string } | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal("");
  const keep = (g: Got) => setGot({ tz: String(g.tz ?? ""), machineTz: String(g.machineTz ?? "") });
  const read = async () => {
    try {
      keep((await the().usageSettings()) as Got);
      setFailed("");
    } catch {
      setFailed("Not read");
    }
  };
  createEffect(link, () => void read());
  onCleanup(the().onUsageTick((tick) => tick.changed && void read()));
  const set = async (tz: string): Promise<boolean | string> => {
    try {
      keep((await the().usageSettings({ op: "tz", tz })) as Got);
      readUsageAgain();
      return true;
    } catch (err) {
      return plainWords(err, "Not saved");
    }
  };
  return { got, failed, read, set };
}

export function UsageSettingsPart(props: { only?: "prices" } = {}): JSX.Element {
  const [got, setGot] = createSignal<Got | null>(null, { ownedWrite: true });
  const [pricing, setPricingRead] = createSignal<PricingRead | null>(null, { ownedWrite: true });
  /** A save or reset refused: said in the open editor. */
  const [why, setWhy] = createSignal("");
  /** The settings not read, or the time zone not saved: said in the time zone's section, never in an editor. */
  const [readWhy, setReadWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  /** The usage read's pricing parts, over all of the usage: which used models have no price detected. */
  const readPricing = async () => {
    try {
      setPricingRead(await the().read<PricingRead>("usage.dashboard", { range: "all", group_by: "model" }));
    } catch {
      // The settings reply's own list stands in.
      setPricingRead(null);
    }
  };
  // Each read or save is numbered: an answer older than the newest one shown never replaces it, so a background
  // re-read that answers late cannot undo a save.
  let asked = 0;
  let shownAt = 0;
  const change = async (c?: UsageChange, words = "Not saved") => {
    const n = ++asked;
    if (c) (setBusy(true), setWhy(""));
    try {
      const next = (await the().usageSettings(c)) as Got;
      if (n > shownAt) (shownAt = n, setGot(next), setReadWhy(""));
      if (c) readUsageAgain();
      void readPricing();
      return true;
    } catch (err) {
      if (c?.op === "tz") setReadWhy(plainWords(err, words));
      else if (c) setWhy(priceRefusal(err, words));
      else if (n > shownAt) setReadWhy(plainWords(err, "Couldn't read the usage settings"));
      return false;
    } finally {
      if (c) setBusy(false);
    }
  };
  createEffect(link, () => void change());
  // Another device changed the zone or a price, or new turns came: read them again.
  onCleanup(the().onUsageTick((tick) => tick.changed && void change()));

  const unpriced = (): Unpriced[] => unpricedOf(pricing(), got()?.unpriced ?? []);
  const rows = createMemo(() => priceRows(got()));

  // The model whose price is open, by its id or name.
  const [open, setOpen] = createSignal("");
  const [draftKey, setDraftKey] = createSignal(0);
  // Which of the open model's own prices the editor is on (by the day it starts), "new" for another, or null for the
  // one in force.
  const [at, setAt] = createSignal<string | null>(null);
  const openOn = (m: string, on: string | null = null) => (setOpen(m), setAt(on), setWhy(""), setDraftKey(draftKey() + 1));
  createEffect(presetModel, (m) => {
    if (!m) return;
    openOn(m);
    setPresetModel(null);
    // "Set a price" on the Usage screen: the editor is brought into view and its first field takes the focus, once
    // it is drawn (Settings 6; until Settings 1 routes it to `#/settings/models/prices/<model>`).
    let tries = 40;
    const reach = () => {
      const ed = document.querySelector<HTMLElement>("form.r5p-ed");
      if (!ed) return void (tries-- > 0 && requestAnimationFrame(reach));
      ed.scrollIntoView({ block: "center" });
      ed.querySelector<HTMLElement>("input, select, button")?.focus({ preventScroll: true });
    };
    requestAnimationFrame(reach);
  });
  const close = () => (setOpen(""), setWhy(""));
  const rowOf = (m: string): PriceRow | undefined => rows().find((r) => r.id === m || r.name === m);
  // A model asked for from the ledger may not be in the list yet: it is shown with it.
  const shownUnpriced = (): Unpriced[] => {
    const list = unpriced();
    const m = open();
    return m && !rowOf(m)?.rates && !list.some((u) => u.name === m) ? [...list, { key: m, name: m }] : list;
  };

  const [q, setQ] = createSignal("");
  const [all, setAll] = createSignal(false);
  const found = createMemo(() => searchRows(rows(), q()));
  const listed = () => (q().trim() || all() ? found() : found().slice(0, FIRST));

  const ownsOf = (m: string) => rowOf(m)?.owns ?? [];
  /** Saved; a price whose start moved then lets go of the row at its old start. */
  const save = async (d: PriceDraft) => {
    if (!(await change(changeOf(d)))) return;
    const old = movedOf(d);
    if (old && !(await change(old, `Saved. The price from ${old.from} is still there`))) return;
    close();
  };
  /** Every own price of the model dropped, one by one: the built-in price applies again. */
  const reset = async (d: PriceDraft) => {
    for (const drop of resetOf({ ...d, own: null, owns: ownsOf(d.model).map((p) => p.from) })) if (!(await change(drop, "Not reset"))) return;
    close();
  };
  const dropOne = async (m: string, from: string) => {
    const was = draftOf(m, rowOf(m), at()).own?.from;
    if (!(await change(dropAt(rowOf(m)?.id ?? m, from), "Not removed"))) return;
    if (!ownsOf(m).length) return close();
    if (was === from) openOn(m);
  };
  const editor = (m: string, name: string) => (
    <Show when={open() === m ? draftKey() : 0} keyed>
      {(_shown: number) => (
      <PriceEditor
        name={name}
        draft={draftOf(m, rowOf(m), at())}
        owns={ownsOf(m)}
        busy={busy()}
        why={why()}
        onCancel={close}
        onSave={(d) => void save(d)}
        onReset={(d) => void reset(d)}
        onOpenAt={(on) => openOn(m, on)}
        onDropAt={(from) => void dropOne(m, from)}
      />
      )}
    </Show>
  );

  const ids = { tz: uid("ut"), np: uid("np"), mp: uid("mp"), s: uid("ms") };
  // A ledger like every page of Models (section 7.12, "A page is a ledger"): sections of flat rows with the one
  // hairline between them, a model's price opening in place under its row. Nothing is boxed.
  return (
    <div class="u-set-col u-set-prices">
      {/* Prices alone (Models' page): what could not be read is still said, over the prices. */}
      <Show when={props.only === "prices" && readWhy()}>
        <p class="u-set-fail r5p-rw" role="alert">
          {readWhy()}
        </p>
      </Show>
      <Show when={props.only !== "prices"}>
        <Sec title="Time zone" id={ids.tz} class="u-set-sec">
          <ul class="u-list" aria-labelledby={ids.tz}>
            <li class="u-set-choice">
              <LRow
                name={<span id={`${ids.tz}-v`}>Days begin in</span>}
                second="Where a day begins, for days, weeks and the rhythm."
                trail={<ZoneSelect id={`${ids.tz}-v`} name="usage" value={got()?.tz ?? ""} inUse={got()?.machineTz} hubDefault ready={!!got()} onChange={(tz) => void change({ op: "tz", tz })} />}
              />
            </li>
          </ul>
          <Show when={readWhy()}>
            <p class="u-set-fail r5p-rw" role="alert">
              {readWhy()}
            </p>
          </Show>
        </Sec>
      </Show>

      <Show when={shownUnpriced().length}>
        <Sec title="Unpriced models" id={ids.np} class="u-set-sec uzp">
          <p class="u-set-lead">Their usage is left out of the totals until they have a price.</p>
          <ul class="u-list r5p-list" aria-labelledby={ids.np}>
            <For each={shownUnpriced()} keyed={(u) => u.key}>
              {(u) => (
                <li class="r5p-row">
                  <LRow
                    name={u().name}
                    trail={
                      <Btn aria-label={`Set a price for ${u().name}`} onClick={() => openOn(u().name)}>
                        Set price
                      </Btn>
                    }
                  />
                  {editor(u().name, u().name)}
                </li>
              )}
            </For>
          </ul>
        </Sec>
      </Show>

      <Show when={rows().length}>
        <Sec title="Model prices" id={ids.mp} class="u-set-sec r5p">
          <p class="u-set-lead">Per million tokens. Your own price replaces the built-in one for every day from the day it starts.</p>
          <div class="u-set-bar">
            <label class="u-set-find r5p-q">
              <span class="sr" id={ids.s}>
                Search models
              </span>
              <input class="u-input" type="search" placeholder="Search models" aria-labelledby={ids.s} value={q()} autocorrect="off" spellcheck="false" onInput={(e) => setQ(e.currentTarget.value)} />
            </label>
          </div>
          <ul class="u-list r5p-list" aria-labelledby={ids.mp}>
            <For each={listed()} keyed={(r) => r.id}>
              {(r) => (
                <li class="r5p-row">
                  {/* The row opens its price in place: one button over the row, its name over what sets its price apart
                      (its own, tiers, peak hours, a later one), what it costs at its end. */}
                  <button type="button" class="u-row r5p-pick" aria-expanded={open() === r().id ? "true" : "false"} aria-label={`Price for ${r().name}`} onClick={() => (open() === r().id ? close() : openOn(r().id))}>
                    <span class="u-row-t">
                      <span class="u-row-n r5p-name">
                        <span class="one">{r().name}</span>
                      </span>
                      <Show when={r().own || hasTiers(r()) || hasWindows(r()) || scheduled(r())}>
                        <span class="u-row-s r5p-tags">
                          <Show when={r().own}>
                            <span class="tag r5p-own">Custom</span>
                          </Show>
                          <Show when={hasTiers(r())}>
                            <span class="tag">Tiers</span>
                          </Show>
                          <Show when={hasWindows(r())}>
                            <span class="tag">Peak hours</span>
                          </Show>
                          <Show when={scheduled(r())}>
                            <span class="tag">Scheduled</span>
                          </Show>
                        </span>
                      </Show>
                    </span>
                    <span class="u-row-e r5p-sum num">
                      <span class="u-set-v num">
                        <bdi>
                          {rowSummary(r())}
                          <Show when={r().own}>{` from ${r().own!.from}`}</Show>
                        </bdi>
                      </span>
                    </span>
                  </button>
                  {editor(r().id, r().name)}
                </li>
              )}
            </For>
          </ul>
          <Show when={!q().trim() && !all() && found().length > FIRST}>
            <div class="u-set-foot">
              <Btn class="r5p-all" onClick={() => setAll(true)}>
                {`Show all ${found().length}`}
              </Btn>
            </div>
          </Show>
          <Show when={q().trim() && !found().length}>
            <p class="u-set-none">No model matches</p>
          </Show>
        </Sec>
      </Show>
    </div>
  );
}
