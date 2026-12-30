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
  keptAt,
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
import { ZoneSelect, zoneGroups } from "../settings/zones";
import "../design/settings-fix.css";
import "../design/r5b-accounts-usage.css";
import "../i18n/catalogs/en/usage";
import { t } from "../i18n/t";

const [presetModel, setPresetModel] = createSignal<string | null>(null, { ownedWrite: true });

/** Opens the price editor on a model (the ledger's "Set a price"). */
export function priceFor(model: string): void {
  setPresetModel(model);
}

/** The model prices listed before a search or "Show all". */
const FIRST = 12;

/** The list an open price editor is in: "Unpriced models" or "Model prices". A model can be in both at once. */
type OpenSlot = "unpriced" | "listed";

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
        <DecimalIn value={props.value} onInput={props.onInput} placeholder={props.placeholder} label={t("usage.usageSettings.dollarsPerMillionTokens", { label: props.label })} />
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
  const hint = (k: keyof RateSet) => (props.optional ? t("usage.usageSettings.same") : decimalText(props.base?.[k] ?? null));
  return (
    <div class="r5p-grid">
      <RateIn label={t("usage.usageSettings.input")} value={props.rates.in} onInput={set("in")} placeholder={hint("in")} />
      <RateIn label={t("usage.usageSettings.output")} value={props.rates.out} onInput={set("out")} placeholder={hint("out")} />
      <RateIn label={t("usage.usageSettings.cacheRead")} value={props.rates.read} onInput={set("read")} placeholder={hint("read")} />
      <RateIn
        label={props.split ? t("usage.usageSettings.write5Min") : t("usage.usageSettings.cacheWrite")}
        value={props.rates.write5m}
        onInput={(v) => props.onChange(props.split ? { ...props.rates, write5m: v } : { ...props.rates, write5m: v, write1h: v })}
        placeholder={hint("write5m")}
      />
      <Show when={props.split}>
        <RateIn label={t("usage.usageSettings.write1Hour")} value={props.rates.write1h} onInput={set("write1h")} placeholder={hint("write1h")} />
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
            {t("usage.usageSettings.above")}
          </span>
          <span class="fld num">
            <input type="text" inputmode="numeric" autocorrect="off" spellcheck="false" placeholder="200K" value={props.tier.above} aria-label={t("usage.usageSettings.tierAboveHowManyPrompt", { n: props.n })} onInput={(e) => props.onChange({ ...props.tier, above: e.currentTarget.value })} />
          </span>
          <span class="q">{t("usage.usageSettings.tokens")}</span>
        </label>
        <button type="button" class="ib" data-tip={t("usage.usageSettings.remove")} aria-label={t("usage.usageSettings.removeTier", { n: props.n })} onClick={props.onRemove}>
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
  const zones = createMemo(() => zoneGroups(w().tz));
  return (
    <li class="r5p-rule" aria-labelledby={id}>
      <div class="r5p-rh">
        <label class="r5p-f r5p-label">
          <span class="kl" id={id}>
            {t("usage.usageSettings.name")}
          </span>
          <span class="fld">
            <input type="text" maxlength={64} placeholder={t("usage.usageSettings.window", { n: props.n })} value={w().label} aria-label={t("usage.usageSettings.windowName", { n: props.n })} onInput={(e) => put({ label: e.currentTarget.value })} />
          </span>
        </label>
        <button type="button" class="ib" data-tip={t("usage.usageSettings.remove")} aria-label={t("usage.usageSettings.removeWindow", { n: props.n })} onClick={props.onRemove}>
          <Ic i="i-x" class="ic s" />
        </button>
      </div>
      <div class="r5p-days" role="group" aria-label={t("usage.usageSettings.windowDays", { n: props.n })}>
        <For each={DAYS()}>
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
          <span class="kl">{t("usage.usageSettings.from")}</span>
          <span class="fld num">
            <input type="time" value={w().start} aria-label={t("usage.usageSettings.windowStarts", { n: props.n })} onInput={(e) => put({ start: e.currentTarget.value })} />
          </span>
        </label>
        <label class="r5p-f">
          <span class="kl">{t("usage.usageSettings.to")}</span>
          <span class="fld num">
            <input type="time" value={w().end} aria-label={t("usage.usageSettings.windowEnds", { n: props.n })} onInput={(e) => put({ end: e.currentTarget.value })} />
          </span>
        </label>
        <label class="r5p-f r5p-tz">
          <span class="kl">{t("usage.usageSettings.timeZone")}</span>
          <Select
            aria-label={t("usage.usageSettings.windowTimeZone", { n: props.n })}
            value={w().tz}
            groups={zones()}
            onChange={(v) => put({ tz: v })}
          />
        </label>
      </div>
      <SegmentedControl class="seg r5p-mode" aria-label={t("usage.usageSettings.windowPricing", { n: props.n })} value={w().mode} onValueChange={(v: string | null) => v && props.onChange(windowMode(w(), v as WindowDraft["mode"]))}>
        <SegmentedControlItem value="multiplier">{t("usage.usageSettings.multiplier")}</SegmentedControlItem>
        <SegmentedControlItem value="rates">{t("usage.usageSettings.ownRates")}</SegmentedControlItem>
      </SegmentedControl>
      <Show
        when={w().mode === "multiplier"}
        fallback={<Rates rates={w().rates} split={props.split} optional onChange={(rates) => put({ rates })} />}
      >
        <label class="r5p-f r5p-mul">
          <span class="kl">{t("usage.usageSettings.multiplier")}</span>
          <span class="fld num">
            <DecimalIn value={w().multiplier} onInput={(multiplier) => put({ multiplier })} label={t("usage.usageSettings.windowMultiplier", { n: props.n })} />
          </span>
          <span class="q">{t("usage.usageSettings.x")}</span>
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
  // Not while a write is out: the new start day is in `owns` before the old one is dropped, and would read as another's.
  const shown = () => (tried() && !props.busy ? problem() : null);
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
              {t("usage.usageSettings.starts")}
            </span>
            <span class="fld num">
              <input type="date" value={d().from} aria-labelledby={ids.from} onInput={(e) => put({ from: e.currentTarget.value })} />
            </span>
          </label>
          <span class="r5p-split">
            <span class="kl" id={ids.split}>
              {t("usage.usageSettings.separate1HourCacheWrite")}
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
              <span>{t("usage.usageSettings.datedPrices")}</span>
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
                          {t("usage.usageSettings.out", { rateWords: rateWords(p().usdIn), rateWords2: rateWords(p().usdOut) })}
                        </bdi>
                      </span>
                      <Show when={d().own?.from !== p().from}>
                        <Btn kind="quiet" class="r5p-open" aria-label={t("usage.usageSettings.openPrice", { from: p().from })} disabled={props.busy} onClick={() => props.onOpenAt(p().from)}>
                          {t("usage.usageSettings.open")}
                        </Btn>
                      </Show>
                      <button type="button" class="ib" data-tip={t("usage.usageSettings.remove")} aria-label={t("usage.usageSettings.removePrice", { from: p().from })} disabled={props.busy} onClick={() => props.onDropAt(p().from)}>
                        <Ic i="i-x" class="ic s" />
                      </button>
                    </li>
                  )}
                </For>
              </ul>
              <Show when={d().own}>
                <button type="button" class="btn ton r5p-add" disabled={props.busy} onClick={() => props.onOpenAt("new")}>
                  {t("usage.usageSettings.addDatedPrice")}
                </button>
              </Show>
            </div>
          </details>
        </Show>

        <details class="r5p-more" open={d().tiers.length > 0}>
          <summary>
            <Ic i="i-chev" class="ic s" />
            <span>{t("usage.usageSettings.contextLengthTiers")}</span>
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
                {t("usage.usageSettings.addTier")}
              </button>
            </Show>
          </div>
        </details>

        <details class="r5p-more" open={d().windows.length > 0}>
          <summary>
            <Ic i="i-chev" class="ic s" />
            <span>{t("usage.usageSettings.peakOffPeakHours")}</span>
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
                {t("usage.usageSettings.addWindow")}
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
              {t("usage.usageSettings.resetDefault")}
            </button>
          </Show>
          <button type="button" class="btn ton" onClick={props.onCancel}>
            {t("usage.usageSettings.cancel")}
          </button>
          <button type="submit" class="btn pri" disabled={props.busy}>
            {t("usage.usageSettings.save")}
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
      setFailed(t("usage.usageSettings.notRead"));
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
      return plainWords(err, t("usage.usageSettings.notSaved"));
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
  /** Busy from the start of `run` to its end, however many writes it makes: never let go between two of them. */
  let writing = 0;
  const whileBusy = async <T,>(run: () => Promise<T>): Promise<T> => {
    writing++;
    setBusy(true);
    try {
      return await run();
    } finally {
      setBusy(--writing > 0);
    }
  };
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
  /** The words of the last write refused, for an editor opened again on them. */
  let refused = "";
  /** `same`: whether the editor a price write came from is still the one open. Where it is not, `why` is another's. */
  const change = (c?: UsageChange, words?: string, same?: () => boolean) => (c ? whileBusy(() => ask(c, words, same)) : ask());
  const ask = async (c?: UsageChange, words = t("usage.usageSettings.notSaved"), same = () => true) => {
    const n = ++asked;
    if (c && c.op !== "tz" && same()) setWhy("");
    try {
      const next = (await the().usageSettings(c)) as Got;
      if (n > shownAt) (shownAt = n, setGot(next), setReadWhy(""));
      if (c) readUsageAgain();
      void readPricing();
      return true;
    } catch (err) {
      if (c?.op === "tz") setReadWhy(plainWords(err, words));
      else if (c) {
        refused = priceRefusal(err, words);
        if (same()) setWhy(refused);
      } else if (n > shownAt) setReadWhy(plainWords(err, t("usage.usageSettings.couldntReadUsageSettings")));
      return false;
    }
  };
  createEffect(link, () => void change());
  // Another device changed the zone or a price, or new turns came: read them again.
  onCleanup(the().onUsageTick((tick) => tick.changed && void change()));

  const unpriced = (): Unpriced[] => unpricedOf(pricing(), got()?.unpriced ?? []);
  const rows = createMemo(() => priceRows(got()));

  // The model whose price is open, by its id (its name where it is unpriced), the one list its editor is in, and what
  // that list calls it.
  const [open, setOpen] = createSignal("");
  const [openIn, setOpenIn] = createSignal<OpenSlot>("listed");
  const [openName, setOpenName] = createSignal("");
  const isOpen = (m: string, slot: OpenSlot) => open() === m && openIn() === slot;
  const [draftKey, setDraftKey] = createSignal(0);
  // Which of the open model's own prices the editor is on (by the day it starts), "new" for another, or null for the
  // one in force.
  const [at, setAt] = createSignal<string | null>(null);
  /** A model asked for from elsewhere, until the settings are in: only they say which list it is in. */
  const [wanted, setWanted] = createSignal<string | null>(null);
  const openOn = (m: string, slot: OpenSlot, name: string, on: string | null = null) => (setOpen(m), setOpenIn(slot), setOpenName(name), setAt(on), setWhy(""), setWanted(null), setDraftKey(draftKey() + 1));
  /** The open editor made anew where it is, on another of the model's prices. */
  const reopen = (on: string | null = null) => openOn(open(), openIn(), openName(), on);
  createEffect(presetModel, (m) => {
    if (!m) return;
    setWanted(m);
    setPresetModel(null);
  });
  createEffect(() => (got() ? wanted() : null), (m) => {
    if (!m) return;
    const row = rowOf(m);
    if (row) openOn(row.id, "listed", row.name);
    else openOn(m, "unpriced", m);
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
  /**
   * The unpriced models, and the one open among them until it is closed: one asked for from the ledger may not be in the
   * list yet, and a save still out when its editor was left takes the model off the list under the one opened since. It
   * stays where it was (`last`: what was shown before), whatever comes or goes around it.
   */
  const shownUnpriced = createMemo<Unpriced[]>((last = []) => {
    const list = unpriced();
    const m = openIn() === "unpriced" ? open() : "";
    if (!m) return list;
    const row = list.find((u) => u.name === m);
    if (row && !last.some((u) => u.name === m)) return list;
    return keptAt(list, row ?? { key: m, name: m }, last, (u) => u.name);
  });

  const [q, setQ] = createSignal("");
  const [all, setAll] = createSignal(false);
  const found = createMemo(() => searchRows(rows(), q()));
  /**
   * The first rows, and the open one wherever it sorts: a price set on another model never takes its editor away. Nor
   * does its own price set or dropped by another device, or by a write from an editor left since: it sorts elsewhere, or
   * nowhere where that was its last price, but its row stays where it was (`last`: what was listed before) until closed.
   * Only in the same `view`: what another search listed says nothing of where it was, so there it is where it sorts.
   */
  const listing = createMemo<{ rows: PriceRow[]; view: string; open: string }>((last = { rows: [], view: "", open: "" }) => {
    const short = !q().trim() && !all();
    const head = short ? found().slice(0, FIRST) : found();
    const m = openIn() === "listed" ? open() : "";
    const view = `${all() ? 1 : 0}:${q().trim()}`;
    const same = last.view === view && last.open === m;
    const kept = (row: PriceRow) => keptAt(head, row, last.rows, (r) => r.id);
    const drawn = (): PriceRow[] => {
      if (!m) return head;
      const inHead = head.find((r) => r.id === m);
      if (inHead) return same && last.rows.some((r) => r.id === m) ? kept(inHead) : head;
      const row = rows().find((r) => r.id === m);
      if (row) return short ? (same ? kept(row) : [...head, row]) : head;
      const gone: PriceRow = { id: m, name: openName() || m, provider: "", rates: null, rules: { contextTiers: [], peakWindows: [] }, own: null, owns: [] };
      return searchRows([gone], q()).length ? kept(gone) : head;
    };
    return { rows: drawn(), view, open: m };
  });
  const listed = () => listing().rows;
  /** Whether a model found is not listed: the open row whose price is gone is listed, but is none of those found. */
  const more = () => found().some((r) => !listed().some((l) => l.id === r.id));

  const ownsOf = (m: string) => rowOf(m)?.owns ?? [];
  /**
   * Whether the editor open now is still the one open later. Cancel and the other rows stay usable while a write is out,
   * so what it does to the editor once answered is only for the editor it came from, never one opened since.
   */
  const sameEditor = () => {
    const [m, shownKey] = [open(), draftKey()];
    return () => open() === m && draftKey() === shownKey;
  };
  /**
   * Saved; a price whose start moved then lets go of the row at its old start. Where that is refused, the price is saved
   * all the same: the editor, if still the one open, opens again on its new day with why, so Save works from there.
   */
  const save = (d: PriceDraft) =>
    whileBusy(async () => {
      const same = sameEditor();
      if (!(await change(changeOf(d), undefined, same))) return;
      const old = movedOf(d);
      if (old && !(await change(old, t("usage.usageSettings.savedPriceStillThere", { from: old.from }), same))) {
        if (same()) (reopen(d.from), setWhy(refused));
        return;
      }
      if (same()) close();
    });
  /** Every own price of the model dropped, one by one: the built-in price applies again. */
  const reset = (d: PriceDraft) =>
    whileBusy(async () => {
      const same = sameEditor();
      for (const drop of resetOf({ ...d, own: null, owns: ownsOf(d.model).map((p) => p.from) })) if (!(await change(drop, t("usage.usageSettings.notReset"), same))) return;
      if (same()) close();
    });
  const dropOne = async (m: string, from: string) => {
    const [was, same] = [draftOf(m, rowOf(m), at()).own?.from, sameEditor()];
    if (!(await change(dropAt(rowOf(m)?.id ?? m, from), t("usage.usageSettings.notRemoved"), same))) return;
    if (!same()) return;
    if (!ownsOf(m).length) return close();
    if (was === from) reopen();
  };
  /**
   * A row's price, open in place. A component, never a call in the row's JSX: each read that lands gives a kept row a new
   * object, and a call reading it there would run again, remaking the form and dropping its focus and what is typed.
   */
  const EditorAt = (row: { slot: OpenSlot; model: string; name: string }): JSX.Element => (
    <Show when={isOpen(row.model, row.slot) ? draftKey() : 0} keyed>
      {(_shown: number) => (
      <PriceEditor
        name={row.name}
        draft={draftOf(row.model, rowOf(row.model), at())}
        owns={ownsOf(row.model)}
        busy={busy()}
        why={why()}
        onCancel={close}
        onSave={(d) => void save(d)}
        onReset={(d) => void reset(d)}
        onOpenAt={reopen}
        onDropAt={(from) => void dropOne(row.model, from)}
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
        <Sec title={t("usage.usageSettings.timeZone")} id={ids.tz} class="u-set-sec">
          <ul class="u-list" aria-labelledby={ids.tz}>
            <li class="u-set-choice">
              <LRow
                name={<span id={`${ids.tz}-v`}>{t("usage.usage.daysBegin")}</span>}
                second={t("usage.usageSettings.whereDayBeginsDaysWeeks")}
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

      <Show when={shownUnpriced().length > 0}>
        <Sec title={t("usage.usageSettings.unpricedModels")} id={ids.np} class="u-set-sec uzp">
          <p class="u-set-lead">{t("usage.usageSettings.theirUsageLeftOutTotals")}</p>
          <ul class="u-list r5p-list" aria-labelledby={ids.np}>
            <For each={shownUnpriced()} keyed={(u) => u.key}>
              {(u) => (
                <li class="r5p-row">
                  <LRow
                    name={u().name}
                    trail={
                      <Btn aria-label={t("usage.usageSettings.setPrice", { name: u().name })} onClick={() => openOn(u().name, "unpriced", u().name)}>
                        {t("usage.usageSettings.setPrice2")}
                      </Btn>
                    }
                  />
                  <EditorAt slot="unpriced" model={u().name} name={u().name} />
                </li>
              )}
            </For>
          </ul>
        </Sec>
      </Show>

      {/* Kept while a listed model's price is open, even one a search leaves out: the search box is in it. */}
      <Show when={rows().length || (open() && openIn() === "listed")}>
        <Sec title={t("usage.usage.modelPrices")} id={ids.mp} class="u-set-sec r5p">
          <p class="u-set-lead">{t("usage.usageSettings.perMillionTokensOwnPrice")}</p>
          <div class="u-set-bar">
            <label class="u-set-find r5p-q">
              <span class="sr" id={ids.s}>
                {t("usage.usageSettings.searchModels")}
              </span>
              <input class="u-input" type="search" placeholder={t("usage.usageSettings.searchModels")} aria-labelledby={ids.s} value={q()} autocorrect="off" spellcheck="false" onInput={(e) => setQ(e.currentTarget.value)} />
            </label>
          </div>
          <ul class="u-list r5p-list" aria-labelledby={ids.mp}>
            <For each={listed()} keyed={(r) => r.id}>
              {(r) => (
                <li class="r5p-row">
                  {/* The row opens its price in place: one button over the row, its name over what sets its price apart
                      (its own, tiers, peak hours, a later one), what it costs at its end. */}
                  <button type="button" class="u-row r5p-pick" aria-expanded={isOpen(r().id, "listed") ? "true" : "false"} aria-label={t("usage.usageSettings.price", { name: r().name })} onClick={() => (isOpen(r().id, "listed") ? close() : openOn(r().id, "listed", r().name))}>
                    <span class="u-row-t">
                      <span class="u-row-n r5p-name">
                        <span class="one">{r().name}</span>
                      </span>
                      <Show when={r().own || hasTiers(r()) || hasWindows(r()) || scheduled(r())}>
                        <span class="u-row-s r5p-tags">
                          <Show when={r().own}>
                            <span class="tag r5p-own">{t("usage.usageSettings.custom")}</span>
                          </Show>
                          <Show when={hasTiers(r())}>
                            <span class="tag">{t("usage.usageSettings.tiers")}</span>
                          </Show>
                          <Show when={hasWindows(r())}>
                            <span class="tag">{t("usage.usageSettings.peakHours")}</span>
                          </Show>
                          <Show when={scheduled(r())}>
                            <span class="tag">{t("usage.usageSettings.scheduled")}</span>
                          </Show>
                        </span>
                      </Show>
                    </span>
                    <span class="u-row-e r5p-sum num">
                      <span class="u-set-v num">
                        <bdi>
                          {rowSummary(r())}
                          <Show when={r().own}>{" "}{t("usage.usageSettings.ownFrom", { from: r().own!.from })}</Show>
                        </bdi>
                      </span>
                    </span>
                  </button>
                  <EditorAt slot="listed" model={r().id} name={r().name} />
                </li>
              )}
            </For>
          </ul>
          <Show when={!q().trim() && !all() && more()}>
            <div class="u-set-foot">
              <Btn class="r5p-all" onClick={() => setAll(true)}>
                {t("usage.usageSettings.showAll", { n: found().length })}
              </Btn>
            </div>
          </Show>
          <Show when={q().trim() && !listed().length}>
            <p class="u-set-none">{t("usage.usageSettings.noModelMatches")}</p>
          </Show>
        </Sec>
      </Show>
    </div>
  );
}
