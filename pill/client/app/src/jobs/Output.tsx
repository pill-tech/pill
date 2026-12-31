// A job's output and how it stands, under a Play or in the job sheet: read
// with `job.output` from where the last read stopped, a few times a second
// while it runs and once more when it ends; coloured as a terminal prints.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { read, send, useRow } from "../sync";
import { Ic, str } from "../ui";
import { bare, runs } from "./ansi";
import type { Run } from "./ansi";
import { createOutputFollow } from "./outputFollow";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/jobs";

/** How often a running job's output is read. */
const EVERY = 400;
/** The most output kept on screen. */
export const SHOWN_MOST = 512 * 1024;
/** The most kept while the reader is scrolled up in it: the oldest is let go of only past this, the screen held. */
export const HELD_MOST = 4 * SHOWN_MOST;

interface Got {
  chunks: Array<{ stream: "stdout" | "stderr"; text: string }>;
  next: number;
  dropped?: boolean;
  state?: string;
  exit_code?: number | null;
  reason?: string | null;
}

export const ended = (state: string) => state === "done" || state === "failed" || state === "stopped";

/**
 * What a job printed, kept current while it runs. `holdTrim`: the reader is scrolled up in it, so the oldest output is
 * kept (up to `HELD_MOST`) rather than let go of from under them; `trimming`: told just before the oldest is let go of
 * while they are (the screen is held in place across it).
 */
export function useOutput(job: () => string | null, o: { holdTrim?: () => boolean; trimming?: () => void } = {}) {
  const row = useRow("job", job);
  const [text, setText] = createSignal<Run[]>([]);
  const [plain, setPlain] = createSignal("");
  const [dropped, setDropped] = createSignal(false);
  let next = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let busy = false;
  let gone = false;
  let pens = { out: undefined as unknown, err: undefined as unknown };
  onSettled(() => () => ((gone = true), timer && clearTimeout(timer)));
  // A read asked for while another is in flight: it is not done, only put
  // off. A job's last read is never skipped for it.
  const BUSY = "busy" as const;
  const pull = async (id: string): Promise<Got | null | typeof BUSY | undefined> => {
    if (gone) return;
    if (busy) return BUSY;
    busy = true;
    try {
      const got = await read<Got>("job.output", { job: id, after: next });
      if (got.dropped && next === 0) setDropped(true);
      next = got.next;
      if (got.chunks.length) {
        const add: Run[] = [];
        let words = "";
        for (const c of got.chunks) {
          const err = c.stream === "stderr";
          const r = runs(c.text, err, (err ? pens.err : pens.out) as never);
          if (err) pens.err = r.pen;
          else pens.out = r.pen;
          add.push(...r.runs);
          words += bare(c.text);
        }
        const most = o.holdTrim?.() ? HELD_MOST : SHOWN_MOST;
        setText((t) => {
          const all = [...t, ...add];
          const kept = trim(all, most);
          if (kept.length !== all.length && most === HELD_MOST) o.trimming?.();
          return kept;
        });
        setPlain((p) => (p + words).slice(-SHOWN_MOST));
      }
      return got;
    } catch {
      return null;
    } finally {
      busy = false;
    }
  };
  // One loop at a time: a new job or state starts a new generation, and a
  // read still in flight from an older one schedules nothing. Each tick
  // reads how the job stands now, never how it stood when the loop began.
  let generation = 0;
  createEffect(
    () => [job(), str(row()?.state)] as const,
    ([id]) => {
      const mine = ++generation;
      if (timer) clearTimeout(timer);
      timer = undefined;
      if (!id) return;
      const tick = async () => {
        const got = await pull(id);
        if (gone || mine !== generation) return;
        const done = ended(str(untrack(row)?.state));
        // Ended: read on until a read gives nothing, as soon as the one in
        // flight (from before it ended) is back.
        if (got === BUSY) timer = setTimeout(tick, 50);
        else if (!done || (got && got.chunks.length)) timer = setTimeout(tick, done ? 50 : EVERY);
      };
      void tick();
    },
  );
  const reset = () => {
    setText([]);
    setPlain("");
  };
  /** Back down to what is kept on screen (the reader came back down to its end): only if more is kept. */
  const retrim = () => setText((t) => trim(t, SHOWN_MOST));
  return { row, text, plain, dropped, reset, retrim };
}

/** The newest runs, `most` characters at most; the same array when nothing is let go of. */
export function trim(all: Run[], most = SHOWN_MOST): Run[] {
  let size = 0;
  for (let i = all.length - 1; i >= 0; i--) {
    size += all[i]!.text.length;
    if (size > most) return all.slice(i + 1);
  }
  return all;
}

/** How a job stands, in a word or two. */
export function standing(row: Row | null | undefined): string {
  const state = str(row?.state);
  if (state === "queued") return t("jobs.job.starting");
  if (state === "running") return t("jobs.job.running");
  if (state === "done") return t("jobs.job.exitOk");
  if (state === "stopped") return t("jobs.job.stopped");
  if (state === "failed") return row?.exit_code === null || row?.exit_code === undefined ? t("jobs.job.failed") : t("jobs.job.exit", { code: String(Number(row.exit_code)) });
  return "";
}

/**
 * `stop: false`: whoever draws it has its own Stop (the job sheet's "Stop job", T4), so the output's row has none.
 * `label`: the output's name for a screen reader, where "Output" alone does not say whose.
 */
export function Output(props: { job: string; compact?: boolean; stop?: boolean; label?: string }): JSX.Element {
  // Held at its end from the moment it is drawn, through every piece after (outputFollow.ts); let go of by the reader's
  // own scroll up alone, and the oldest output kept while they read it or hold the box (a scrollbar, a selection).
  const follow = createOutputFollow({ onRepin: () => out.retrim() });
  const out = useOutput(() => props.job, { holdTrim: () => !follow.stuck || follow.pressed, trimming: () => follow.trimming() });
  const state = () => str(out.row()?.state);
  const [copied, setCopied] = createSignal(false);
  onCleanup(() => follow.detach());
  // Every piece, by the words drawn changing (never their count: it stops changing once the oldest are let go of).
  createEffect(
    () => out.text(),
    () => follow.appended(),
  );
  createEffect(
    () => props.job,
    (_job, was) => {
      if (was !== undefined) follow.reset();
    },
  );
  const why = createMemo(() => (state() === "failed" ? str(out.row()?.log) : ""));
  // Its own Stop is drawn. Copy is drawn with it, disabled until there is something to copy: come in after the first
  // words, it would push Stop aside just as it is pressed.
  const stops = () => props.stop !== false && (state() === "running" || state() === "queued");
  return (
    <div class={`jo${props.compact ? " cpt" : ""}`} data-state={state()}>
      <Show when={out.text().length > 0 || out.dropped()}>
        <pre class="jop" ref={(el) => follow.attach(el)} tabindex="0" aria-label={props.label ?? t("jobs.job.output")}>
          <Show when={out.dropped()}>
            <span class="di">…{"\n"}</span>
          </Show>
          <For each={out.text()}>{(r) => <span class={`${r.cls}${r.err ? " er" : ""}`}>{r.text}</span>}</For>
        </pre>
      </Show>
      <div class="jos">
        <span class={`jst ${state()}`} role="status">
          <Show when={state() === "running" || state() === "queued"}>
            <span class="run mv">
              <i />
            </span>
          </Show>
          {standing(out.row())}
        </span>
        <Show when={why()}>
          <span class="q one">{why()}</span>
        </Show>
        <span class="joa">
          <Show when={stops()}>
            <button type="button" class="btn" onClick={() => send("job.stop", { job: props.job })}>
              {t("jobs.job.stop")}
            </button>
          </Show>
          <Show when={stops() || out.plain()}>
            <button
              type="button"
              class="ib"
              disabled={!out.plain()}
              aria-label={copied() ? t("jobs.job.copied") : t("jobs.job.copyOutput")}
              title={copied() ? t("jobs.job.copied") : t("jobs.job.copy")}
              onClick={() => navigator.clipboard?.writeText(out.plain()).then(() => (setCopied(true), setTimeout(() => setCopied(false), 1200)))}
            >
              <Ic i={copied() ? "i-check" : "i-copy"} class="ic s" />
            </button>
          </Show>
        </span>
      </div>
    </div>
  );
}
