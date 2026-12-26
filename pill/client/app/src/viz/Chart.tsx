// A reply's chart, drawn natively in SVG with pill.dev's own tones: bar,
// line, area, donut, or a single stat. Hover (or focus) shows each value;
// two series or more get a legend; every chart opens as a table too, so no
// value is read from colour alone. No script, font or picture is fetched.

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { arcs, areaPath, bars, frame, linePath, nearest, readSpec, short, shownLabels, ticks, xs, yScale } from "./geometry";
import type { Spec } from "./geometry";
import { Table } from "./Table";
import { Words } from "../md/Words";

const H = 200;

/** Follows an element's width. */
function useWidth(initial = 560): [() => number, (el: HTMLElement) => void] {
  const [w, setW] = createSignal(initial);
  let ro: ResizeObserver | undefined;
  onCleanup(() => ro?.disconnect());
  return [
    w,
    (el: HTMLElement) => {
      if (typeof ResizeObserver !== "function") return;
      ro = new ResizeObserver(([e]) => e && setW(Math.max(200, Math.round(e.contentRect.width))));
      ro.observe(el);
    },
  ];
}

function Stat(props: { spec: Spec }): JSX.Element {
  const v = () => props.spec.value ?? props.spec.series[0]?.values.at(-1) ?? 0;
  const d = () => props.spec.delta;
  return (
    <figure class="viz vst" role="group" aria-label={props.spec.title ?? "Stat"}>
      <Show when={props.spec.title}>
        <figcaption class="vzt">{props.spec.title}</figcaption>
      </Show>
      <p class="vsv num">{short(v(), props.spec.unit)}</p>
      <Show when={d() !== undefined}>
        <p class={`vsd num ${d()! > 0 ? "rise" : d()! < 0 ? "fall" : ""}`}>
          <Show when={d()}>{(by) => <Ic i={by() > 0 ? "i-up" : "i-arrow-d"} class="ic s" />}</Show>
          {short(Math.abs(d()!), props.spec.unit)}
          <span class="sr">{d()! > 0 ? " up" : d()! < 0 ? " down" : " no change"}</span>
        </p>
      </Show>
    </figure>
  );
}

/** The chart as rows: a label a row, a series a column. */
function asTable(spec: Spec) {
  return {
    columns: [{ key: "label", label: "" }, ...spec.series.map((s, i) => ({ key: `s${i}`, label: s.name || "Value", kind: "number" }))],
    rows: spec.labels.map((l, i) => Object.fromEntries([["label", l], ...spec.series.map((s, k) => [`s${k}`, s.values[i] ?? 0])])),
  };
}

function Plot(props: { spec: Spec; width: number }): JSX.Element {
  const [hover, setHover] = createSignal<number | null>(null);
  const spec = () => props.spec;
  const all = createMemo(() => spec().series.flatMap((s) => s.values));
  const t = createMemo(() => ticks(Math.min(...all()), Math.max(...all())));
  const left = createMemo(() => 12 + Math.max(...t().map((v) => short(v, spec().unit).length)) * 7);
  const f = createMemo(() => frame(props.width, H, left()));
  const y = createMemo(() => yScale(f(), t()));
  const x = createMemo(() => xs(spec(), f()));
  const bs = createMemo(() => (spec().kind === "bar" ? bars(spec(), f(), t()) : []));
  const shown = createMemo(() => shownLabels(spec().labels.length, f().w - f().left - f().right, Math.max(...spec().labels.map((l) => l.length)) * 7 + 8));
  const centreOf = (i: number) => {
    if (spec().kind !== "bar") return x()[i]!;
    const band = (f().w - f().left - f().right) / spec().labels.length;
    return f().left + band * (i + 0.5);
  };
  const move = (e: PointerEvent) => {
    const box = (e.currentTarget as SVGElement).getBoundingClientRect();
    const at = ((e.clientX - box.left) / box.width) * f().w;
    const centres = spec().labels.map((_, i) => centreOf(i));
    setHover(nearest(centres, at));
  };
  const tip = () => {
    const i = hover();
    if (i === null) return null;
    const left = Math.min(Math.max(centreOf(i), 70), f().w - 70);
    return { i, left };
  };
  return (
    <div class="vpw">
      <svg
        class="vp"
        viewBox={`0 0 ${f().w} ${H}`}
        width={f().w}
        height={H}
        role="img"
        aria-label={`${spec().title ?? "Chart"}: ${spec().series.map((s) => s.name).filter(Boolean).join(", ")}`}
        onPointerMove={move}
        onPointerLeave={() => setHover(null)}
      >
        <g class="vzg">
          <For each={t()}>
            {(v) => (
              <>
                <line x1={f().left} x2={f().w - f().right} y1={y()(v)} y2={y()(v)} class={v === 0 ? "v0" : ""} />
                <text x={f().left - 6} y={y()(v) + 4} text-anchor="end">
                  {short(v, spec().unit)}
                </text>
              </>
            )}
          </For>
        </g>
        <g class="vx">
          <For each={shown()}>
            {(i) => (
              <text x={centreOf(i)} y={H - 6} text-anchor="middle">
                {spec().labels[i]}
              </text>
            )}
          </For>
        </g>
        <Show when={spec().kind === "bar"}>
          <For each={bs()}>
            {(b) => <rect class={`vm s${b.series}${hover() === b.index ? " on" : ""}`} x={b.x} y={b.y} width={b.w} height={b.h} rx={Math.min(4, b.w / 2)} />}
          </For>
        </Show>
        <Show when={spec().kind === "area"}>
          <For each={spec().series}>{(s, k) => <path class={`va s${k()}`} d={areaPath(s.values, x(), y())} />}</For>
        </Show>
        <Show when={spec().kind === "line" || spec().kind === "area"}>
          <For each={spec().series}>{(s, k) => <path class={`vzl s${k()}`} d={linePath(s.values, x(), y())} />}</For>
          <Show when={tip()}>
            {(h) => (
              <>
                <line class="vch" x1={centreOf(h().i)} x2={centreOf(h().i)} y1={f().top} y2={H - f().bottom} />
                <For each={spec().series}>{(s, k) => <circle class={`vd s${k()}`} cx={centreOf(h().i)} cy={y()(s.values[h().i] ?? 0)} r="4" />}</For>
              </>
            )}
          </Show>
        </Show>
      </svg>
      <Show when={tip()}>
        {(h) => (
          <div class="vtt" style={{ left: `${(h().left / f().w) * 100}%` }} aria-hidden="true">
            <b>{spec().labels[h().i]}</b>
            <For each={spec().series}>
              {(s, k) => (
                <span class="vtr">
                  <i class={`vk s${k()}`} />
                  <span class="vtn">{s.name}</span>
                  <span class="num">{short(s.values[h().i] ?? 0, spec().unit)}</span>
                </span>
              )}
            </For>
          </div>
        )}
      </Show>
    </div>
  );
}

function Donut(props: { spec: Spec }): JSX.Element {
  const [hover, setHover] = createSignal<number | null>(null);
  const values = () => props.spec.series[0]?.values ?? [];
  const parts = createMemo(() => arcs(values(), 80, 80, 76, 50));
  const total = () => values().reduce((a, b) => a + Math.max(0, b), 0);
  const at = () => (hover() === null ? null : parts().find((p) => p.index === hover()) ?? null);
  return (
    <div class="vdn">
      <svg viewBox="0 0 160 160" width="160" height="160" role="img" aria-label={props.spec.title ?? "Donut"} onPointerLeave={() => setHover(null)}>
        <For each={parts()}>{(p) => <path class={`vm s${p.index % 6}${hover() === p.index ? " on" : ""}`} d={p.d} onPointerEnter={() => setHover(p.index)} />}</For>
        <text x="80" y="78" text-anchor="middle" class="vdc num">
          {short(at()?.value ?? total(), props.spec.unit)}
        </text>
        <text x="80" y="96" text-anchor="middle" class="vdl">
          {at() ? `${Math.round(at()!.share * 100)}%` : ""}
        </text>
      </svg>
      <ul class="vlg">
        <For each={props.spec.labels}>
          {(l, i) => (
            <li onPointerEnter={() => setHover(i())} onPointerLeave={() => setHover(null)}>
              <i class={`vk s${i() % 6}`} />
              <span>{l}</span>
              <span class="num">{short(values()[i()] ?? 0, props.spec.unit)}</span>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}

/** A `chart` block. */
export function Chart(props: { spec: unknown; raw?: string }): JSX.Element {
  const read = createMemo(() => readSpec(props.spec));
  const [width, measure] = useWidth();
  const [table, setTable] = createSignal(false);
  return (
    <Show when={typeof read() !== "string"} fallback={<Words text={props.raw ?? ""} />}>
      <Show when={(read() as Spec).kind !== "stat"} fallback={<Stat spec={read() as Spec} />}>
        <figure class="viz" ref={measure} role="group" aria-label={(read() as Spec).title ?? "Chart"}>
          <div class="vh">
            <Show when={(read() as Spec).title}>
              <figcaption class="vzt">{(read() as Spec).title}</figcaption>
            </Show>
            <button type="button" class="ib vtb" aria-pressed={table() ? "true" : "false"} aria-label={table() ? "Show the chart" : "Show as a table"} title={table() ? "Chart" : "Table"} onClick={() => setTable(!table())}>
              <Ic i={table() ? "i-chart" : "i-tbl"} class="ic s" />
            </button>
          </div>
          <Show when={!table()} fallback={<Table spec={asTable(read() as Spec)} />}>
            <Show when={(read() as Spec).kind === "donut"} fallback={<Plot spec={read() as Spec} width={width()} />}>
              <Donut spec={read() as Spec} />
            </Show>
            <Show when={(read() as Spec).kind !== "donut" && (read() as Spec).series.length > 1}>
              <ul class="vlg row">
                <For each={(read() as Spec).series}>
                  {(s, k) => (
                    <li>
                      <i class={`vk s${k()}`} />
                      <span>{s.name}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </Show>
        </figure>
      </Show>
    </Show>
  );
}
