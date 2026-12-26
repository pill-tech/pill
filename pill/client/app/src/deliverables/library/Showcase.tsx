// A file's specimen as its tile draws it: one composition a family, set in the app's own type and tones at the size it
// is read, with nothing scaled down. Words are words, numbers stand in columns, a deck is its slides laid out, a sound is
// its wave. Drawn once from a plain object that never changes, so none of it is reactive.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { sizeWords } from "../adapters/shared";
import { Ic } from "../../ui";
import { ROWS_WHOLE } from "./ledger";
import { clock, measureOf, type CodeLine, type LedgerColumn, type ProseBlock, type Specimen } from "./specimen";
import "./showcase.css";

type Of<K extends Specimen["k"]> = Extract<Specimen, { k: K }>;

const Picture = (props: { src: string; class?: string }): JSX.Element => <img src={props.src} alt="" draggable="false" decoding="async" class={props.class} />;

/** The sheets under the first: how much more there is, felt before it is read. */
function Under(props: { n: number }): JSX.Element {
  return <For each={Array.from({ length: Math.min(2, props.n) }, (_, i) => i + 1)}>{(i) => <span class="sp-under" data-n={i} />}</For>;
}

function Block(props: { b: ProseBlock }): JSX.Element {
  const b = props.b;
  if (b.t === "row")
    return (
      <div class="sp-row" data-head={b.head ? "" : undefined} style={{ "--n": String(b.cells?.length ?? 1) }}>
        <For each={b.cells ?? []}>{(c) => <span>{c}</span>}</For>
      </div>
    );
  if (b.t === "li")
    return (
      <div class="sp-li" data-done={b.done ? "" : undefined}>
        <span class="sp-mark" data-task={b.mark === "task" ? "" : undefined}>
          {b.mark === "task" ? "" : (b.mark ?? "\u2013")}
        </span>
        <span>{b.text}</span>
      </div>
    );
  return <div class={`sp-${b.t}`}>{b.text}</div>;
}

function Prose(props: { s: Of<"prose"> }): JSX.Element {
  const s = props.s;
  // A few words are set large, a page of them at reading size: the sheet is never mostly empty.
  const said = s.blocks.reduce((n, b) => n + b.text.length + (b.cells?.join("").length ?? 0), 0);
  return (
    <div class="sp-prose" data-paper={s.paper} data-few={said < 150 ? "" : undefined} dir={s.rtl ? "rtl" : "ltr"}>
      <Under n={s.words > 1_800 ? 2 : s.words > 500 ? 1 : 0} />
      <div class="sp-sheet">
        <div class="sp-title">{s.title}</div>
        <div class="sp-body">
          <For each={s.blocks}>{(b) => <Block b={b} />}</For>
        </div>
      </div>
    </div>
  );
}

function Ledger(props: { s: Of<"ledger"> }): JSX.Element {
  const s = props.s;
  const rows = Math.max(0, ...s.columns.map((c) => c.cells.length));
  const more = rows > ROWS_WHOLE;
  const others = s.columns.length - 1;
  const lead = s.columns.findIndex((c) => c.bars);
  // In a narrow tile the column that names a row stands beside the one that measures it, and no other.
  const keeps = lead > 0 ? lead : 1;
  return (
    <div class="sp-ledger" data-total={s.total && !more ? "" : undefined} data-more={more ? "" : undefined} data-tall={rows > 2 ? "" : undefined} style={{ "--rows": String(Math.min(rows, ROWS_WHOLE)), "--cols": String(others), "--few": String(Math.min(1, others)) }}>
      <div class="sp-lr sp-lh">
        <For each={s.columns}>{(c, i) => <Cell c={c} text={c.name} late={i() > 0 && i() !== keeps} />}</For>
      </div>
      <For each={Array.from({ length: rows }, (_, r) => r)}>
        {(r) => (
          <div class="sp-lr">
            <For each={s.columns}>{(c, i) => <Cell c={c} text={c.cells[r] ?? ""} bar={c.bars?.[r]} late={i() > 0 && i() !== keeps} />}</For>
          </div>
        )}
      </For>
    </div>
  );
}

/** A cell; in the column that leads, a bar from the column's edge before the figure, so the rows read as a chart. */
function Cell(props: { c: LedgerColumn; text: string; bar?: number; late: boolean }): JSX.Element {
  return (
    <span class="sp-cell" data-num={props.c.numeric ? "" : undefined} data-late={props.late ? "" : undefined} data-bar={props.c.bars ? "" : undefined}>
      <Show when={props.c.bars}>
        <i>
          <Show when={(props.bar ?? 0) > 0}>
            <u style={{ width: `${(props.bar! * 100).toFixed(1)}%` }} />
          </Show>
        </i>
      </Show>
      <b>{props.text}</b>
    </span>
  );
}

function Line(props: { l: CodeLine }): JSX.Element {
  const l = props.l;
  return (
    <div class="sp-line" data-sign={l.sign} style={l.indent ? { "--in": String(Math.min(l.indent, 16)) } : undefined}>
      <Show when={l.sign === "+" || l.sign === "-"}>
        <span class="sp-sign">{l.sign === "-" ? "\u2212" : "+"}</span>
      </Show>
      <code>
        <For each={l.runs}>{(r) => <span data-t={r.t || undefined}>{r.s}</span>}</For>
      </code>
    </div>
  );
}

function Lines(props: { lines: CodeLine[]; diff?: boolean }): JSX.Element {
  return (
    <div class={props.diff ? "sp-code sp-diff" : "sp-code"} data-few={props.lines.length < 7 ? "" : undefined} dir="ltr">
      <For each={props.lines}>{(l) => <Line l={l} />}</For>
    </div>
  );
}

function Sound(props: { s: Of<"sound"> }): JSX.Element {
  const s = props.s;
  return (
    <Show when={s.real && s.peaks.some((p) => p > 0)} fallback={<div class="sp-sound sp-long">{clock(s.seconds)}</div>}>
      <div class="sp-sound">
        <For each={s.peaks}>{(p) => <i style={{ "--p": p.toFixed(3) }} />}</For>
      </div>
    </Show>
  );
}

function Deck(props: { s: Of<"deck"> }): JSX.Element {
  const s = props.s;
  const strip = s.next.length > 0 && s.ratio > 1.5;
  return (
    <div class="sp-deck" data-strip={strip ? "" : undefined} style={{ "--ratio": String(s.ratio) }}>
      <div class="sp-cover">
        <Show when={!strip}>
          <Under n={s.slides - 1} />
        </Show>
        <Picture src={s.src} />
      </div>
      <Show when={strip}>
        <div class="sp-strip">
          <For each={s.next}>{(u) => <Picture src={u} />}</For>
          {/* What the tile's own plate says in every other family, where the slides leave it a place. */}
          <span class="sp-count">
            <Ic i="i-rect" class="ic" />
            <span>{measureOf(s, sizeWords)}</span>
          </span>
        </div>
      </Show>
    </div>
  );
}

function Site(props: { s: Of<"site"> }): JSX.Element {
  const s = props.s;
  return (
    <div class="sp-site" data-said={s.src ? undefined : ""}>
      <div class="sp-address">
        <span>{s.title}</span>
      </div>
      <Show
        when={s.src}
        fallback={
          <div class="sp-said">
            <div class="sp-title">{s.title}</div>
            <div class="sp-p">{s.blurb}</div>
          </div>
        }
      >
        <Picture src={s.src} />
      </Show>
    </div>
  );
}

function Pack(props: { s: Of<"pack"> }): JSX.Element {
  const s = props.s;
  return (
    <div class="sp-pack" data-more={s.entries.length > 6 ? "" : undefined} style={{ "--rows": String(Math.min(6, s.entries.length)) }}>
      <For each={s.entries}>
        {(e) => (
          <div class="sp-entry">
            <Ic i={e.folder ? "i-folder" : "i-doc"} class="ic" />
            <span class="sp-name">{e.name}</span>
            <span class="sp-size">{sizeWords(e.size)}</span>
          </div>
        )}
      </For>
    </div>
  );
}

/** A print's cells, drawn as five strengths of one tone: five paths, however many cells. */
function Print(props: { cells: number[] }): JSX.Element {
  const across = 16;
  const strengths = [0.12, 0.24, 0.4, 0.62, 0.9];
  const paths = strengths.map((_, k) =>
    props.cells
      .map((v, i) => (Math.min(4, Math.floor(v * 5)) === k ? `M${(i % across) * 10 + 4.2} ${Math.floor(i / across) * 10 + 5}h1.6` : ""))
      .join(""),
  );
  return (
    <svg class="sp-print" viewBox={`0 0 ${across * 10} ${Math.ceil(props.cells.length / across) * 10}`} preserveAspectRatio="xMidYMid meet">
      {paths.map((d, k) => (d ? <path d={d} opacity={strengths[k]} /> : null))}
    </svg>
  );
}

function Plain(props: { s: Of<"plain"> }): JSX.Element {
  const s = props.s;
  return (
    <div class="sp-plain">
      <Show when={s.print.length}>
        <Print cells={s.print} />
      </Show>
      <div class="sp-kind">
        <div class="sp-ext">{s.ext ? `.${s.ext}` : s.format || "File"}</div>
        <Show when={s.ext && s.format}>
          <div class="sp-format">{s.format}</div>
        </Show>
      </div>
    </div>
  );
}

function Release(props: { s: Of<"release"> }): JSX.Element {
  const s = props.s;
  return (
    <div class="sp-release">
      <Show when={s.icon} fallback={<Ic i={s.web ? "i-globe" : "i-box"} class="ic" />}>
        <Picture src={s.icon} />
      </Show>
      <div class="sp-title">{s.name}</div>
      <div class="sp-p">{s.version}</div>
    </div>
  );
}

/** A specimen, drawn. */
export function SpecimenView(props: { s: Specimen }): JSX.Element {
  const s = props.s;
  switch (s.k) {
    case "prose":
      return <Prose s={s} />;
    case "ledger":
      return s.columns.length ? <Ledger s={s} /> : <div class="sp-sound sp-long">Empty</div>;
    case "code":
      return <Lines lines={s.lines} />;
    case "diff":
      return <Lines lines={s.lines} diff />;
    case "picture":
      return (
        <div class="sp-picture" data-fit={s.fit} data-mat={s.mat === "paper" || s.mat === "ink" ? s.mat : undefined} data-seamless={s.mat.startsWith("rgb") ? "" : undefined} data-clear={s.clear ? "" : undefined} data-edge={s.edge || undefined} style={s.mat.startsWith("rgb") ? { background: s.mat } : undefined}>
          <Picture src={s.src} />
        </div>
      );
    case "sound":
      return <Sound s={s} />;
    case "film":
      return (
        <div class="sp-picture sp-film" data-fit="cover" data-edge={s.edge || undefined}>
          <Picture src={s.src} />
          <span class="sp-play">
            <Ic i="i-play" class="ic" />
          </span>
        </div>
      );
    case "folio":
      return (
        <div class="sp-folio" data-wide={s.ratio > 1.15 ? "" : undefined} style={{ "--ratio": String(s.ratio) }}>
          <Under n={s.pages - 1} />
          <Picture src={s.src} />
        </div>
      );
    case "deck":
      return <Deck s={s} />;
    case "site":
      return <Site s={s} />;
    case "model":
      return (
        <div class="sp-picture" data-fit="cover">
          <Picture src={s.src} />
        </div>
      );
    case "pack":
      return <Pack s={s} />;
    case "release":
      return <Release s={s} />;
    case "plain":
      return <Plain s={s} />;
  }
}
