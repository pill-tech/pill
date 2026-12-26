// A quick second opinion asked of another model (`consult_model`): lighter than a helper's card on purpose. No pal, no
// thread to open, no helpers under it: who was asked and how long it took on one line, the question, the answer. It
// stands on the message's start edge as a question between sessions does, in the same panel.
//
// Detachable Ops Phase 3b: a consult may run in the background (`Background`), be paused with its session kept warm for
// a follow-up (`Paused`, what it said so far, the minutes its session is kept), and be followed up (`Turn 2`), each
// follow-up a card of its own with its earlier turns behind one disclosure. Its Pause and Stop are the shell's
// (`ConsultControls`, in the MindCard's foot), never buttons inside the card. Tokens only, never a sentence of status.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic, Pg, cap } from "../ui";
import { formatDuration, formatElapsed, formatWait, modelLabel, isPauseStillSettling, pausedPartial, pauseRefusal, plainError, settledBase, warmLeft } from "./peerConsultBlocks";
import type { ConsultBlock, ConsultTurn } from "./peerConsultBlocks";
import { RETRY_MS } from "./stopping";
import type { SendFn } from "./stopping";
import { useClamp } from "./useClamp";

let made = 0;

/** The time a consult has run, moved on every second while it runs and never after. */
function Running(props: { from: number; now?: () => number }): JSX.Element {
  const [tick, setTick] = createSignal(Date.now(), { ownedWrite: true });
  const timer = setInterval(() => setTick(Date.now()), 1000);
  onCleanup(() => clearInterval(timer));
  const now = () => (props.now ? (tick(), props.now()) : tick());
  return (
    <span class="num" role="timer" aria-live="off">
      {formatElapsed(now() - props.from)}
    </span>
  );
}

/** How often a paused turn's warm session says its minutes again. */
const WARM_TICK_MS = 15_000;

/** A paused turn's warm session: the minutes it is kept for a follow-up, moved on every 15 s, then that it expired. */
function Warm(props: { base: number; now?: () => number }): JSX.Element {
  const [tick, setTick] = createSignal(Date.now(), { ownedWrite: true });
  let timer: ReturnType<typeof setInterval> | undefined;
  const stopTicking = () => {
    if (timer !== undefined) clearInterval(timer);
    timer = undefined;
  };
  // Expired by the clock: nothing more to say, so nothing ticks (a test's own clock, `now`, keeps it ticking).
  if (props.now || !warmLeft(props.base, Date.now()).expired) {
    timer = setInterval(() => {
      setTick(Date.now());
      if (!props.now && warmLeft(props.base, Date.now()).expired) stopTicking();
    }, WARM_TICK_MS);
  }
  onCleanup(stopTicking);
  // The tick wakes it every 15 s; the time is read fresh, so a base that moves between ticks is never said from an old clock.
  const left = () => warmLeft(props.base, props.now ? (tick(), props.now()) : (tick(), Date.now()));
  // Expired, by the clock or by a base that moved: it says so at once and ticks no more.
  createEffect(
    () => left().expired,
    (expired) => void (expired && !props.now && stopTicking()),
  );
  return (
    <Show
      when={!left().expired}
      fallback={
        <p class="cns-warm q" data-warm="expired">
          Session expired
        </p>
      }
    >
      <p class="cns-warm q" data-warm="">
        <span>Warm session</span>
        <span class="sr">, </span>
        <span class="num">{left().left}</span>
      </p>
    </Show>
  );
}

/** How an earlier turn ended, as one token: `Done 2.4 s`, `Paused 4.1 s`, `Failed`, `Timed out`. */
function turnEnd(t: ConsultTurn): string {
  const took = formatDuration(t.durationMs);
  if (t.state === "done") return took ? `Done ${took}` : "Done";
  if (t.state === "paused") return took ? `Paused ${took}` : "Paused";
  if (t.state === "failed") return "Failed";
  if (t.state === "timed_out") return "Timed out";
  return "Running";
}

/** The answer's words as paragraphs, kept as written (no markup read into them). */
function Paragraphs(props: { text: string }): JSX.Element {
  const parts = () => props.text.split(/\n\s*\n/).map((p) => p.trim()).filter(Boolean);
  return <For each={parts()}>{(p) => <p>{p}</p>}</For>;
}

export function ConsultCard(props: {
  block: ConsultBlock;
  /** The model's name as the workspace's models list it, when the caller knows it; else read from its id. */
  modelName?: string;
  /** Draws the answer (the thread's own reply renderer, say); plain paragraphs otherwise. */
  renderAnswer?: (text: string) => JSX.Element;
  /** What "now" is, for the time it has run (a test holds it still); the clock otherwise. */
  now?: () => number;
  /** Drawn inside the shell (`MindCard`), which carries its mode as `data-mode` (no word): the head does not say it either. */
  inMindCard?: boolean;
}): JSX.Element {
  const id = `cns${(++made).toString(36)}`;
  const b = () => props.block;
  const model = () => props.modelName?.trim() || modelLabel(b().model) || "another model";
  const running = () => b().state === "running";
  const paused = () => b().state === "paused";
  const failed = () => b().state === "failed" || b().state === "timed_out";
  // The answer's words alone (done: its answer; paused: what it said so far, never the hub's bare "Paused"): the thread
  // hands the card a new block on every piece it reads, and the answer (the thread's reply renderer, its selection, a
  // chart or a page in it) is drawn again only when its words change.
  const answer = createMemo(() => (b().state === "done" ? (b().answer ?? "") : (pausedPartial(b()) ?? "")));
  const history = () => b().history ?? [];
  const [qOpen, setQOpen] = createSignal(false, { ownedWrite: true });
  const [aOpen, setAOpen] = createSignal(false, { ownedWrite: true });
  const [hOpen, setHOpen] = createSignal(false, { ownedWrite: true });
  const q = useClamp(qOpen, () => setQOpen(true));
  const a = useClamp(aOpen, () => setAOpen(true));
  const why = () => {
    // Only a consult that was waited on was gone on without; one that was not, simply had no answer.
    const on = b().blocking ? ". Went on without it" : "";
    if (b().state === "timed_out") return `No answer in ${b().durationMs ? formatWait(b().durationMs) : "time"}${on}`;
    const plain = plainError(b().error);
    return plain ? `${model()} could not answer. ${plain}` : `${model()} could not answer this time`;
  };
  return (
    <div class="cns" role="group" aria-label={`A second opinion from ${model()}`} data-state={b().state}>
      <p class="cns-h">
        <Show when={b().harness} fallback={<Ic i="i-bubble" class="ic s" />}>
          <Pg harness={b().harness} />
        </Show>
        <span class="cns-w">
          <span class="q">{running() ? "Consulting" : paused() ? "Paused" : "Consulted"}</span>
          <span class="sr"> </span>
          <b>{model()}</b>
          <Show when={b().effort}>
            <span class="sr">, </span>
            <span class="cns-k">{b().effort}<span class="sr"> effort</span></span>
          </Show>
          <Show when={b().roleName}>
            <span class="sr">, </span>
            <span class="cns-k"><span class="sr">as </span>{cap(b().roleName!)}</span>
          </Show>
          <Show when={b().turn > 1}>
            <span class="sr">, </span>
            <span class="cns-turn cns-k num">Turn {b().turn}</span>
          </Show>
          <Show when={b().readOnly}>
            <span class="sr">, </span>
            <span class="cns-ro cns-k">Read-only</span>
          </Show>
          <Show when={running() && !b().blocking && !props.inMindCard}>
            <span class="sr">, </span>
            <span class="cns-bg q">Background</span>
          </Show>
        </span>
        {/* Never a live region: the column holds none (live-regions.test.mjs); the timer says nothing on its own. */}
        <Show when={running()}>
          <span class="cns-t q">
            <span class="run mv" aria-hidden="true">
              <i />
            </span>
            <Running from={b().at} now={props.now} />
          </span>
        </Show>
        <Show when={b().state === "done" && formatDuration(b().durationMs)}>
          <span class="cns-t q num">
            <span class="sr">Took </span>
            {formatDuration(b().durationMs)}
          </span>
        </Show>
        {/* Paused: the head's word says so; here only how long it ran. */}
        <Show when={paused() && formatDuration(b().durationMs)}>
          <span class="cns-t q num">
            <span class="sr">Ran </span>
            {formatDuration(b().durationMs)}
          </span>
        </Show>
        <Show when={failed()}>
          <span class="cns-t bad">
            <Ic i="i-fault" class="ic fi" />
            {b().state === "timed_out" ? "Timed out" : "Failed"}
          </span>
        </Show>
      </p>
      <Show when={history().length > 0}>
        <button type="button" class="lk cns-more cns-hm" aria-expanded={hOpen() ? "true" : "false"} aria-controls={`${id}-h`} onClick={() => setHOpen((v) => !v)}>
          {hOpen() ? "Hide earlier turns" : history().length === 1 ? "1 earlier turn" : `${history().length} earlier turns`}
        </button>
        <ol class="cns-hist" id={`${id}-h`} hidden={!hOpen()}>
          <For each={history()} keyed={(t) => t.turn}>
            {(t) => (
              <li class="cns-ht">
                <p class="cns-hh q">
                  <span>Turn {t().turn}</span>
                  <span class="sr">, </span>
                  <span class="num">{turnEnd(t())}</span>
                </p>
                <p class="cns-hq">{t().question}</p>
                <Show when={t().state === "done" ? t().answer : pausedPartial(t())}>
                  {(said) => <div class="cns-ha">{props.renderAnswer ? props.renderAnswer(said()) : <Paragraphs text={said()} />}</div>}
                </Show>
                <Show when={t().state === "failed" || t().state === "timed_out"}>
                  <p class="cns-he q">{t().state === "timed_out" ? "No answer in time" : (plainError(t().error) ?? "No answer")}</p>
                </Show>
              </li>
            )}
          </For>
        </ol>
      </Show>
      <p class="cns-q" id={`${id}-q`} ref={q.ref} data-clamp={qOpen() ? undefined : ""}>
        {b().question}
      </p>
      <Show when={q.long() || qOpen()}>
        <button type="button" class="lk cns-more" aria-expanded={qOpen() ? "true" : "false"} aria-controls={`${id}-q`} onClick={() => setQOpen((v) => !v)}>
          {qOpen() ? "Show less" : "Show full question"}
        </button>
      </Show>
      <Show when={answer()}>
        <div class="cns-a" id={`${id}-a`} ref={a.ref} data-clamp={aOpen() ? undefined : ""} data-long={a.long() && !aOpen() ? "" : undefined}>
          {props.renderAnswer ? props.renderAnswer(answer()) : <Paragraphs text={answer()} />}
        </div>
        <Show when={a.long() || aOpen()}>
          <button type="button" class="lk cns-more" aria-expanded={aOpen() ? "true" : "false"} aria-controls={`${id}-a`} onClick={() => setAOpen((v) => !v)}>
            {aOpen() ? "Show less" : "Show full answer"}
          </button>
        </Show>
      </Show>
      <Show when={failed()}>
        <p class="cns-e q">{why()}</p>
      </Show>
      {/* Its warm session, only on the turn that holds it: a later turn's follow-up took it over. */}
      <Show when={paused() && !b().superseded}>
        <Warm base={settledBase(b() as ConsultBlock & { end?: number })} now={props.now} />
      </Show>
    </div>
  );
}

/**
 * A running consult's Pause and Stop, for the shell's foot (`MindCard`'s actions): Pause keeps its session warm for a
 * follow-up (`consult.pause`, never a cancel), Stop ends it (`consult.cancel`). A press rests as "Pausing" or "Stopping"
 * until the card's state moves, or for 15 s, and both rest while either is on its way; a refusal says so in a toast,
 * a refused pause with why (`pauseRefusal`).
 */
export function ConsultControls(props: {
  block: ConsultBlock;
  modelName?: string;
  send: SendFn;
  /** Said when the hub refuses (or the press could not go): the app's words, never the hub's. */
  onRefused: (words: string) => void;
}): JSX.Element {
  const model = () => props.modelName?.trim() || modelLabel(props.block.model) || "another model";
  const [pausing, setPausing] = createSignal(false, { ownedWrite: true });
  const [stopping, setStopping] = createSignal(false, { ownedWrite: true });
  let timer: ReturnType<typeof setTimeout> | undefined;
  // Each press, and each rest, is a new one: an answer that comes back for an earlier press (late, after its 15 s or
  // after the card moved) never ends a newer press's rest or says its refusal (as stopping.ts's marks).
  let seq = 0;
  const rest = () => {
    seq++;
    clearTimeout(timer);
    setPausing(false);
    setStopping(false);
  };
  // The card moved (paused, stopped, done, or a new turn): the press is answered. Said as one string, so a block read
  // again unchanged (the thread re-reads its transcript as it streams) never ends a press's rest.
  createEffect(
    () => `${props.block.consultId}:${props.block.turn}:${props.block.state}`,
    () => rest(),
  );
  onCleanup(() => clearTimeout(timer));
  const busy = () => pausing() || stopping();
  const press = (name: "consult.pause" | "consult.cancel", mark: (v: boolean) => void, refused: string) => {
    if (busy() || props.block.state !== "running") return;
    const id = ++seq;
    mark(true);
    clearTimeout(timer);
    timer = setTimeout(rest, RETRY_MS);
    // A refused pause says why in the app's words (its turn not begun yet, its machine away, ...); a stop, an older hub's
    // refusal, or a press that could not go says the press's own words. Never a cancel in a pause's place, nor a retry.
    // A pause still settling on its machine is on its way: its press keeps resting until the card moves, or its 15 s.
    const fail = (reason?: unknown) => {
      if (id !== seq) return;
      const settling = name === "consult.pause" && isPauseStillSettling(reason);
      if (!settling) rest();
      props.onRefused(name === "consult.pause" ? pauseRefusal(reason, refused) : refused);
    };
    try {
      // A pause names its turn, so one queued offline for an earlier turn never pauses a later one; a cancel ends the
      // consult itself, whatever turn it is on.
      const args = name === "consult.pause" ? { consult_id: props.block.consultId, turn: props.block.turn } : { consult_id: props.block.consultId };
      const answer = props.send(name, args)?.answer;
      answer?.then(
        (a) => void (!(a as { ok?: unknown } | null)?.ok && fail((a as { reason?: unknown } | null)?.reason)),
        () => fail(),
      );
    } catch {
      fail();
    }
  };
  return (
    <>
      <button
        type="button"
        class="btn mc-pause"
        aria-label={`${pausing() ? "Pausing" : "Pause"} second opinion from ${model()}`}
        disabled={busy()}
        aria-busy={pausing() ? "true" : undefined}
        onClick={() => press("consult.pause", setPausing, "Could not pause the second opinion")}
      >
        {pausing() ? "Pausing" : "Pause"}
      </button>
      <button
        type="button"
        class="btn mc-stop"
        aria-label={`${stopping() ? "Stopping" : "Stop"} second opinion from ${model()}`}
        disabled={busy()}
        aria-busy={stopping() ? "true" : undefined}
        onClick={() => press("consult.cancel", setStopping, "Could not stop the second opinion")}
      >
        {stopping() ? "Stopping" : "Stop"}
      </button>
    </>
  );
}
