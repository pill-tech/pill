// The form's schedule (Routines 7): the times as pills to type in, one a time; the days as presets and seven pills; an
// interval at a press or typed; and what comes of it, said as it is set: the next runs, how many that is a day, and
// whether the routine's own daily limit would cut it short. `schedule.ts` works it all out.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic, iso } from "../ui";
import { Btn } from "../kit/Button";
import { Seg } from "../kit/Field";
import { DAYS } from "./words";
import { WEEKDAYS } from "./target";
import type { Draft } from "./target";
import { INTERVALS, PRESET_DAYS, daysOn, hhmm, intervalOf, nextRuns, nextTime, overLimit, presetOf, pressDay, runsADay, timeFields, timesText, typedTime } from "./schedule";
import type { DaysPreset } from "./schedule";
import { moment } from "./standing";

/** The times of day, a pill each. A time is read as it is left ("9" is 09:00, "9pm" 21:00); the arrows move it by a quarter of an hour. */
export function Times(props: { id: string; value: string; onInput: (v: string) => void; invalid?: boolean; describedby?: string }): JSX.Element {
  let box: HTMLDivElement | undefined;
  const fields = () => timeFields(props.value);
  const put = (i: number, v: string) => props.onInput(timesText(fields().map((x, n) => (n === i ? v : x))));
  const settle = (i: number) => {
    const t = typedTime(fields()[i] ?? "");
    if (t !== null && hhmm(t) !== fields()[i]) put(i, hhmm(t));
  };
  const add = () => {
    const next = nextTime(fields());
    if (next === null) return;
    props.onInput(timesText([...fields().filter((x) => x), next]));
    // The new one, ready to type over.
    requestAnimationFrame(() => {
      const all = box?.querySelectorAll<HTMLInputElement>("input");
      const last = all?.[all.length - 1];
      last?.focus();
      last?.select();
    });
  };
  const remove = (i: number) => {
    props.onInput(timesText(fields().filter((_, n) => n !== i)));
    requestAnimationFrame(() => box?.querySelectorAll<HTMLInputElement>("input")[Math.max(0, i - 1)]?.focus());
  };
  const key = (e: KeyboardEvent, i: number) => {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    const t = typedTime(fields()[i] ?? "");
    if (t === null) return;
    e.preventDefault();
    const day = 24 * 60;
    put(i, hhmm((t + (e.key === "ArrowUp" ? 15 : -15) + day) % day));
  };
  return (
    <div class="rt-times" ref={(el: HTMLDivElement) => (box = el)}>
      <For each={fields()} keyed={false}>
        {(f, i) => (
          <span class="rt-time" data-more={fields().length > 1 ? "" : undefined} data-bad={props.invalid && typedTime(f()) === null ? "" : undefined}>
            <input
              id={i === 0 ? props.id : undefined}
              class="num"
              type="text"
              value={f()}
              placeholder="09:00"
              aria-label={i === 0 ? undefined : `Time ${i + 1}`}
              aria-invalid={props.invalid && typedTime(f()) === null ? "true" : undefined}
              aria-describedby={props.describedby}
              autocomplete="off"
              autocorrect="off"
              spellcheck="false"
              onInput={(e) => put(i, e.currentTarget.value.replace(/,/g, ""))}
              onBlur={() => settle(i)}
              onKeyDown={(e) => key(e, i)}
            />
            <Show when={fields().length > 1}>
              <button type="button" class="rt-time-x" aria-label={`Remove ${f() || "time"}`} title="Remove" onClick={() => remove(i)}>
                <Ic i="i-x" class="u-ic" />
              </button>
            </Show>
          </span>
        )}
      </For>
      <Show when={nextTime(fields()) !== null}>
        <Btn icon="i-plus" onClick={add}>
          Add time
        </Btn>
      </Show>
    </div>
  );
}

/** The days: three presets, and the seven, every one that it runs on pressed. */
export function Days(props: { value: string[]; onChange: (v: string[]) => void }): JSX.Element {
  const preset = () => presetOf(props.value);
  const options: ReadonlyArray<{ value: DaysPreset; name: string }> = [{ value: "every", name: "Every day" }, { value: "weekdays", name: "Weekdays" }, { value: "weekends", name: "Weekends" }];
  return (
    <div class="rt-dayset">
      <Seg label="Days" value={preset()} options={options} onChange={(v) => v !== "custom" && props.onChange(PRESET_DAYS[v])} />
      <div class="rt-days">
        <For each={[...WEEKDAYS]}>
          {(day) => (
            <button type="button" aria-pressed={daysOn(props.value).includes(day) ? "true" : "false"} aria-label={DAYS[day]} onClick={() => props.onChange(pressDay(props.value, day))}>
              {DAYS[day]!.slice(0, 3)}
            </button>
          )}
        </For>
      </div>
    </div>
  );
}

/** An interval: the usual ones at a press, any other typed. */
export function Interval(props: { id: string; value: string; onInput: (v: string) => void; invalid?: boolean; describedby?: string }): JSX.Element {
  return (
    <div class="rt-every">
      <input
        id={props.id}
        class="u-input num"
        type="text"
        value={props.value}
        placeholder="15 minutes"
        autocomplete="off"
        autocorrect="off"
        spellcheck="false"
        aria-invalid={props.invalid ? "true" : undefined}
        aria-describedby={props.describedby}
        onInput={(e) => props.onInput(e.currentTarget.value)}
      />
      <Seg label="Usual intervals" value={intervalOf(props.value)} options={INTERVALS.map(([value, name]) => ({ value, name }))} onChange={(v) => props.onInput(v)} />
    </div>
  );
}

/** What the schedule comes to, as it is set: the next runs, how many a day, the zone where it is not this device's. */
export function Preview(props: { draft: Draft; zone?: string; setLimit: (n: string) => void }): JSX.Element {
  const next = () => nextRuns(props.draft, Date.now(), props.zone);
  const over = () => overLimit(props.draft);
  const a = () => runsADay(props.draft);
  const here = Intl.DateTimeFormat().resolvedOptions().timeZone;
  return (
    <Show when={next().length}>
      <div class="rt-prev">
        <dl>
          <div>
            <dt>Next runs</dt>
            <dd class="rt-prev-n num">
              <For each={next()}>{(at) => <span>{iso(moment(at, Date.now(), props.zone))}</span>}</For>
            </dd>
          </div>
          {/* Past the limit, the line under these says how many a day, beside the limit. */}
          <Show when={!over() && a()}>
            {(n) => (
              <div>
                <dt>Runs a day</dt>
                <dd class="num">{n()}</dd>
              </div>
            )}
          </Show>
          <Show when={props.zone && props.zone !== here}>
            <div>
              <dt>Time zone</dt>
              <dd>{props.zone!.replace(/_/g, " ")}</dd>
            </div>
          </Show>
        </dl>
        <Show when={over()}>
          {(o) => (
            <div class="rt-prev-o" role="status">
              <Ic i="i-warn" class="u-ic" />
              <span class="num">{iso(`${o().runs} runs a day \u00b7 Limit ${o().limit}`)}</span>
              <Btn onClick={() => props.setLimit(String(o().runs))}>Raise limit to {o().runs}</Btn>
            </div>
          )}
        </Show>
      </div>
    </Show>
  );
}
