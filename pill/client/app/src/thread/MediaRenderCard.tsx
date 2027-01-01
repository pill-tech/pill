// A thread's metered media and 3D renders (NI-W7), each as one card in the flow (`mediaRender.ts` holds the words):
// a pre-flight's cost ledger with Approve and Cancel; a running render's stage, its bar and its readout with Cancel;
// a working asset as a quiet row with Preview (the agent promotes it, `deliverable_promote`); a Deliverable's compact
// done line with Open (and Compare once it has a second revision); and how a render ended. The renders are the hub's
// (`media_renders.list`), read as the thread opens, every 2s while one is under way (backed off to 30s while nothing
// moves), and again as a turn settles or a render's call returns.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { link, read, send } from "../sync";
import { Ic } from "../ui";
import { useDeliverableName, useMediaRenders } from "../deliverables/WorkingAssets";
import {
  LIST_READ,
  POLL_MS,
  READ_MOST,
  agentApproved,
  cardKind,
  costToken,
  errorToken,
  keepRenders,
  ledger,
  mergeRenders,
  modelLine,
  moved,
  nameOf,
  nextDelay,
  nextReadIn,
  percentOf,
  planApprove,
  planCancel,
  progressLine,
  providerOf,
  refusalWords,
  roleWord,
  spentToken,
  stateChip,
  warningsOf,
} from "./mediaRender";
import type { MediaRenderJob, Planned } from "./mediaRender";
import { ANSWER_MOST_MS, SETTLE_GAP_MS, spacedReads } from "./spacedReads";
import { threadCache } from "./threadCache";
import { afterPaint } from "../kit/afterPaint";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import "./media-render.css";

/** Each thread's renders as this page last read them. */
const threadRenders = threadCache<readonly MediaRenderJob[]>();

/**
 * A thread's renders, oldest first: read as the thread opens and as the line comes back, while one is under way every
 * 2s at first and backed off to 30s while nothing in them moves or a read fails or is not answered in time (only while
 * the page is seen), when the page is seen again, and whenever `settle` moves (at most once a second and one at a time,
 * the last move always: `spacedReads`). Two reads each time: the newest `READ_MOST`, and every render still
 * under way or waiting on the member, so a pre-flight never drops out of the newest page.
 *
 * Only while the hub shows renders (`feat:media_renders`, `useMediaRenders`): without it nothing is read and the list is
 * empty, so no card, no tray row and no Approve or Cancel. Said later, it reads then; taken back, it lets go of all.
 *
 * A thread opened again draws the list this page last read of it (`threadRenders`) until its own read lands, which waits
 * for the pane's first frame (`afterPaint`). `parked`: the pane is kept out of sight: nothing is read and nothing waits,
 * and back on screen it reads again.
 */
export function useThreadRenders(thread: () => string, settle: () => unknown, parked: () => boolean = () => false): { list: Accessor<readonly MediaRenderJob[]>; refresh: () => void } {
  const enabled = useMediaRenders();
  const kept = (id: string) => (untrack(enabled) ? threadRenders.get(id) : undefined) ?? [];
  const [list, setList] = createSignal<readonly MediaRenderJob[]>(
    untrack(() => kept(thread())),
    { ownedWrite: true },
  );
  let asked = 0;
  /** The read drawn last: an answer asked for after it is drawn, though a newer read is out; one from before it never. */
  let drawn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let gone = false;
  let wait = POLL_MS;
  const seen = () => typeof document === "undefined" || document.visibilityState === "visible";
  const schedule = (renders: readonly MediaRenderJob[]) => {
    clearTimeout(timer);
    const ms = nextReadIn(renders, wait);
    if (ms === null || gone || untrack(parked)) return;
    timer = setTimeout(() => (seen() ? spaced.now() : undefined), ms);
  };
  /** Nothing waits, no answer under way lands, and nothing is shown. */
  const stop = () => {
    clearTimeout(timer);
    spaced.clear();
    drawn = asked;
    if (untrack(list).length) setList([]);
  };
  const readNow = async () => {
    if (!untrack(enabled)) return stop();
    // The next poll waits from this read's answer: one due sooner would drop it.
    clearTimeout(timer);
    const id = untrack(thread);
    const n = ++asked;
    try {
      const [recent, active] = await Promise.all([
        read<{ renders?: MediaRenderJob[] }>(LIST_READ, { thread: id, limit: READ_MOST }),
        // A hub before `active_only` answers the newest page again: the same renders, merged once.
        read<{ renders?: MediaRenderJob[] }>(LIST_READ, { thread: id, active_only: true }).catch(() => ({ renders: [] as MediaRenderJob[] })),
      ]);
      if (gone || n <= drawn || id !== untrack(thread)) return;
      drawn = n;
      const next = mergeRenders(recent.renders ?? [], active.renders ?? []);
      wait = nextDelay(wait, moved(untrack(list), next));
      const now = keepRenders(untrack(list), next);
      setList(() => now);
      threadRenders.set(id, now);
      // A newer read is out: the next poll waits from its answer.
      if (n === asked) schedule(next);
    } catch {
      // A hub before renders, or the line down a moment: what was there stays, and is asked again, later each time.
      if (!gone && n === asked && n > drawn) again();
    }
  };
  /** The last read failed, or was not answered in time: the next poll, later each time. */
  const again = () => {
    wait = nextDelay(wait, false);
    schedule(untrack(list));
  };
  const spaced = spacedReads(readNow, SETTLE_GAP_MS, ANSWER_MOST_MS, again);
  /** Read now, and soon again: a press or a switch moves something. */
  const fresh = () => {
    if (untrack(parked)) return;
    wait = POLL_MS;
    spaced.now();
  };
  createEffect(
    () => [thread(), link(), enabled()] as const,
    ([id], was) => {
      // Another thread, or another line (another hub's, even): no answer asked for before it lands.
      if (was) drawn = asked;
      if (was && was[0] !== id) setList(kept(id));
      if (was) return void fresh();
      return afterPaint(fresh);
    },
  );
  createEffect(settle, (_, was) => {
    if (was === undefined || untrack(parked)) return;
    wait = POLL_MS;
    spaced.soon();
  });
  createEffect(createMemo(parked), (away, was) => {
    if (away) {
      spaced.clear();
      return void clearTimeout(timer);
    }
    return was === true ? afterPaint(fresh) : undefined;
  });
  const onSeen = () => void (seen() && fresh());
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", onSeen);
  onCleanup(() => {
    gone = true;
    spaced.clear();
    clearTimeout(timer);
    if (typeof document !== "undefined") document.removeEventListener("visibilitychange", onSeen);
  });
  return { list, refresh: fresh };
}

export interface RenderCardsProps {
  renders: readonly MediaRenderJob[];
  /** Opens a deliverable a render made: Compare on it when `compare`. */
  open: (id: string, compare: boolean) => void;
  /** How many revisions a deliverable of this thread has (Compare only with two or more). */
  revisionsOf?: (id: string) => number;
  /** A render changed by a press here: read them again now. */
  onChanged: () => void;
}

/** The thread's renders, at the end of its flow, oldest first. */
export function MediaRenderCards(props: RenderCardsProps): JSX.Element {
  return (
    <Show when={props.renders.length > 0}>
      <section class="mrc-list" role="group" aria-label={t("thread.media.renders")}>
        <For each={props.renders} keyed={(j) => j.id}>
          {(j) => <MediaRenderCard job={j()} open={props.open} revisionsOf={props.revisionsOf} onChanged={props.onChanged} />}
        </For>
      </section>
    </Show>
  );
}

/** How long a card's buttons stay still after a press, at least (a double press is two presses well inside it). */
export const HOLD_MS = 600;

export function MediaRenderCard(props: { job: MediaRenderJob; open: RenderCardsProps["open"]; revisionsOf?: RenderCardsProps["revisionsOf"]; onChanged: () => void }): JSX.Element {
  const [busy, setBusy] = createSignal<string | null>(null, { ownedWrite: true });
  const [said, setSaid] = createSignal<string | null>(null, { ownedWrite: true });
  // After a press the card's buttons stay still until the render read back has left the state pressed on, and at least
  // `HOLD_MS`: a double press never lands on what took the first one's place (Approve, then Cancel).
  const [pressedOn, setPressedOn] = createSignal<string | null>(null, { ownedWrite: true });
  const [cooling, setCooling] = createSignal(false, { ownedWrite: true });
  let cool: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(cool));
  const held = () => !!busy() || cooling() || (pressedOn() !== null && props.job.state === pressedOn());
  const kind = () => cardKind(props.job);
  const chip = () => (kind() === "asset" ? { word: roleWord("working_asset"), tone: "quiet" as const } : stateChip(props.job));
  const prov = () => providerOf(props.job.provider);
  const name = () => nameOf(props.job);
  const pc = () => percentOf(props.job.progress);
  const parentName = useDeliverableName(() => (kind() === "asset" ? props.job.parent_deliverable : null));
  // A press is sent once; a refusal is said on the card in plain words, never the hub's raw sentence.
  // `leaves`: the press moves the render out of its state (Approve, Cancel), and the card waits to read that back.
  const run = async (what: string, plan: Planned | null, leaves: boolean) => {
    if (!plan || held()) return;
    setBusy(what);
    setSaid(null);
    setPressedOn(leaves ? props.job.state : null);
    setCooling(true);
    clearTimeout(cool);
    cool = setTimeout(() => setCooling(false), HOLD_MS);
    try {
      const a = await send(plan.command, plan.args).answer;
      if (!a.ok) {
        setPressedOn(null);
        setSaid(refusalWords((a as { reason?: unknown }).reason));
      } else {
        props.onChanged();
      }
    } catch {
      setPressedOn(null);
      setSaid(t("thread.media.notSent"));
    } finally {
      setBusy(null);
    }
  };
  const approve = () => void run("approve", planApprove(props.job), true);
  const cancel = () => void run("cancel", planCancel(props.job), true);
  const cost = () => costToken(props.job);
  const deliverable = () => props.job.deliverable_id ?? null;
  const compares = () => !!deliverable() && (props.revisionsOf?.(deliverable()!) ?? 0) > 1;
  // Kept on the card a moment after a press so the pressed button never jumps.
  const Btn = (b: { what: string; pri?: boolean; label?: string; onClick: () => void; children: JSX.Element }) => (
    <button type="button" class={b.pri ? "mrc-btn pri" : "mrc-btn"} aria-label={b.label} disabled={held()} aria-busy={busy() === b.what ? "true" : undefined} onClick={() => b.onClick()}>
      {b.children}
    </button>
  );
  return (
    <article class="mrc" data-render-key={props.job.id} data-kind={kind()} data-state={props.job.state} aria-label={t("thread.media.named", { name: name(), state: chip().word })} tabindex={-1}>
      <header class="mrc-h">
        <span class="mrc-prov">
          <Ic i={prov().icon} class="ic s" />
          <span>{prov().word}</span>
        </span>
        <span class="mrc-n" title={name()}>
          {name()}
        </span>
        <span class="mrc-chip" data-tone={chip().tone}>
          {chip().word}
        </span>
      </header>
      <Show when={(kind() === "preflight" || kind() === "live") && modelLine(props.job)}>
        <p class="mrc-m">{modelLine(props.job)}</p>
      </Show>

      <Show when={kind() === "preflight"}>
        <dl class="mrc-ledger">
          <For each={ledger(props.job)}>
            {(r) => (
              <div class="mrc-row">
                <dt>{r.k}</dt>
                <dd class="num">{r.v}</dd>
              </div>
            )}
          </For>
        </dl>
        <Show when={warningsOf(props.job).length > 0}>
          <ul class="mrc-warn">
            <For each={warningsOf(props.job)}>
              {(w) => (
                <li>
                  <Ic i="i-warn" class="ic s" />
                  <span>{w}</span>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </Show>

      <Show when={kind() === "live"}>
        <div class="mrc-prog">
          <div class="mrc-bar" role="progressbar" aria-label={t("thread.media.progress")} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pc() ?? undefined} data-indeterminate={pc() === null ? "" : undefined}>
            <span style={{ width: `${pc() ?? 0}%` }} />
          </div>
          <p class="mrc-read num">{progressLine(props.job.progress) || chip().word}</p>
        </div>
      </Show>

      <Show when={kind() === "asset" && props.job.parent_deliverable}>
        <div class="mrc-kv">
          <span class="mrc-k">{t("thread.media.parent")}</span>
          <button type="button" class="mrc-link" onClick={() => props.open(props.job.parent_deliverable!, false)}>
            {parentName() || t("thread.media.deliverable")}
          </button>
        </div>
      </Show>

      {/* How it ended, or why a done render's output is not registered: the hub's token, said plainly. */}
      <Show when={(kind() === "ended" || ((kind() === "asset" || kind() === "final") && !deliverable())) && errorToken(props.job)}>
        <p class="mrc-err">{errorToken(props.job)}</p>
      </Show>

      <footer class="mrc-f">
        <span class="mrc-toks">
          <Show when={kind() === "live" || kind() === "final"}>
            <span class="mrc-tok">{roleWord(props.job.output_role)}</span>
          </Show>
          <Show when={kind() === "ended" ? spentToken(props.job) : kind() !== "preflight" && cost()}>
            <span class="mrc-tok num">{kind() === "ended" ? t("thread.media.spent", { cost: spentToken(props.job) }) : cost()}</span>
          </Show>
          <Show when={kind() !== "preflight" && agentApproved(props.job)}>
            <span class="mrc-tok">{t("thread.media.agentApproved")}</span>
          </Show>
        </span>
        <span class="mrc-a">
          <Show when={kind() === "preflight"}>
            <Btn what="cancel" label={t("thread.media.cancelNamed", { name: name() })} onClick={cancel}>
              {t("thread.media.cancel")}
            </Btn>
            <Btn what="approve" pri label={t("thread.media.approveNamed", { name: name() })} onClick={approve}>
              {t("thread.media.approve")}
            </Btn>
          </Show>
          <Show when={kind() === "live"}>
            <Btn what="cancel" label={t("thread.media.cancelNamed", { name: name() })} onClick={cancel}>
              {t("thread.media.cancel")}
            </Btn>
          </Show>
          <Show when={kind() === "asset" && deliverable()}>
            <Btn what="preview" label={t("thread.media.previewNamed", { name: name() })} onClick={() => props.open(deliverable()!, false)}>
              {t("thread.media.preview")}
            </Btn>
          </Show>
          <Show when={kind() === "final" && deliverable()}>
            <Show when={compares()}>
              <Btn what="compare" label={t("thread.media.compareNamed", { name: name() })} onClick={() => props.open(deliverable()!, true)}>
                {t("thread.media.compare")}
              </Btn>
            </Show>
            <Btn what="open" label={t("thread.media.openNamed", { name: name() })} onClick={() => props.open(deliverable()!, false)}>
              {t("thread.media.open")}
            </Btn>
          </Show>
        </span>
      </footer>
      <Show when={said()}>
        <p class="mrc-said" role="alert">
          {said()}
        </p>
      </Show>
    </article>
  );
}
