// The pull request deliverable's adapter (NI-W2, `application/vnd.pill.pull-request+json`): reads the hub's snapshot of
// one pull request (bytes held on this device, a hub stream, a pill.link relay, a shell's file alike, through
// `useBytes`), checks it fail-closed (`parsePullRequestSnapshot`), and draws its card. On the head revision it shows the
// newest snapshot this device has (`prStore.ts`: a Refresh pressed anywhere shows here at once); an earlier revision
// shows its own. Refresh and Open on <forge> everywhere; Approve, Request changes and Merge where the member reads it
// whole (the Side Panel, Expanded, Full screen), never in a thread's card. In Compare (on the main side) it reads the
// earlier snapshot too, draws what moved between the two over the card, and tells the stepper which fields moved. On a hub that
// does not take the pull request commands (`prFeature.ts`) it is read-only: its Open on <forge> alone. On one that does
// not offer the card it is the plain card of a file no adapter draws, and it waits until the hub has said. Nothing here
// is edited: the hub commits a new snapshot when the forge's pull request changes.

import { Show, createEffect, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapter, DeliverableAdapterProps } from "../adapterContract";
import type { CompareChange } from "../notes/notesModel";
import { Notice, useBytes, useViewerSaveState } from "../adapters/shared";
import { notifyDeliverableChanged } from "../deliverableBus";
import type { Answer, PrActionArgs, PrActionOutput, PrRefreshOutput } from "../../settings/integrations/api";
import { PullRequestCompare } from "./PrCompare";
import { PrActionBar, PullRequestCard } from "./PullRequestCard";
import FallbackCard from "../FallbackCard";
import { hubFeaturesSaid, hubSupportsPrCardActions, prCardHidden } from "./prFeature";
import { newestOf, notePrSnapshot } from "./prStore";
import { isPullRequestMediaType, parsePullRequestSnapshot, prDeltas, refusalWords, type MergeMethod, type PrAction, type PullRequestSnapshotV1 } from "./prTypes";
import "./pr-card.css";

/** The most of a snapshot read: a hundred files, sixty checks and thirty reviews are well under it. */
export const PR_MOST = 512 * 1024;

/** The snapshot at an address, read and checked: `wait`, the pull request, or why it can't be shown. */
type Read = { s: "wait" } | { s: "ok"; snap: PullRequestSnapshotV1 } | { s: "no"; why: string };

function useSnapshot(url: () => string): () => Read {
  const bytes = useBytes(url, PR_MOST);
  return createMemo<Read>(() => {
    const b = bytes();
    if (b.s === "wait") return { s: "wait" };
    // As a build's details are (`ReleaseAdapter`): anything this long was never made as one.
    if (b.s === "big" || b.s === "stopped") return { s: "no", why: "This pull request's details couldn't be read" };
    if (b.s === "no") return { s: "no", why: b.why };
    const snap = parsePullRequestSnapshot(b.bytes);
    return snap ? { s: "ok", snap } : { s: "no", why: "This pull request's details couldn't be read" };
  });
}

/**
 * What a call's answer leaves: "" once the hub took it (its snapshot kept as the newest, every place showing the
 * deliverable told to read it again), else the hub's own words.
 */
export function settlePrAnswer(deliverable: string, a: Answer<PrRefreshOutput>): string {
  if (!a.ok) return refusalWords(a.reason);
  const snap = parsePullRequestSnapshot(a.output.snapshot);
  if (snap) notePrSnapshot(deliverable, snap);
  notifyDeliverableChanged(deliverable);
  return "";
}

/**
 * The hub's two pull request commands (`integration.pr_refresh`, `integration.pr_action`), through Settings →
 * Integrations' own wrappers, loaded at the first press: a card that is only read never loads them.
 */
const forgeCalls = () => import("../../settings/integrations/api");
export const refreshPr = async (a: { deliverable: string } | { ask: string; part: string }): Promise<Answer<PrRefreshOutput>> => (await forgeCalls()).prRefresh(a);
export const actOnPr = async (a: PrActionArgs): Promise<Answer<PrActionOutput>> => (await forgeCalls()).prAction(a);

/** Where the member acts on a pull request from its deliverable: read whole, never in a thread's card or Compare. */
export function actsHere(placement: DeliverableAdapterProps["placement"]): boolean {
  return placement === "panel" || placement === "fullpage" || placement === "mobile";
}

/** The pull request where the hub offers its card, a plain file where it does not, and neither until it has said. */
function PullRequestGate(props: DeliverableAdapterProps): JSX.Element {
  return (
    <Show when={!prCardHidden()} fallback={<FallbackCard {...props} />}>
      <Show when={hubFeaturesSaid()} fallback={<PrWait />}>
        <PullRequestView {...props} />
      </Show>
    </Show>
  );
}

function PullRequestView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const now = useSnapshot(() => props.fileUrl);
  const before = useSnapshot(() => props.compareWith?.fileUrl ?? "");
  const id = () => props.deliverable.id;
  /** Showing the head: no revision named, none committed yet, or the head itself; never Compare's sides. */
  const atHead = () => props.placement !== "compare" && (!props.revision || !props.deliverable.head_revision || props.revision.id === props.deliverable.head_revision);
  const read = () => {
    const n = now();
    return n.s === "ok" ? n.snap : null;
  };
  // The head's snapshot, once read, is the newest this device has unless a refresh answered a later one.
  createEffect(
    () => (atHead() ? read() : null),
    (snap) => void (snap && notePrSnapshot(id(), snap)),
  );
  const shown = createMemo(() => {
    const snap = read();
    if (!snap) return null;
    return atHead() ? newestOf(id(), snap) : snap;
  });
  const earlier = () => {
    const b = before();
    return props.compareWith && b.s === "ok" ? b.snap : null;
  };
  // Compare's stepper walks the fields that moved, so it never says "No differences" over what moved.
  createEffect(
    () => {
      const a = read();
      const b = earlier();
      return a && b ? prDeltas(b, a).filter((d) => d.changed) : null;
    },
    (moved) => {
      const changes: CompareChange[] | null = moved ? moved.map((d) => ({ selector: null, where: d.label, how: "changed" })) : null;
      props.onCompareChanges?.(changes);
    },
  );
  const refresh = async () => settlePrAnswer(id(), await refreshPr({ deliverable: id() }));
  const act = async (a: { action: PrAction; comment?: string; merge_method?: MergeMethod }) => {
    // Every action names the head it was read at: the hub refuses it once newer commits landed (an approval included).
    const head = shown()?.head_sha;
    return settlePrAnswer(id(), await actOnPr({ deliverable: id(), ...a, ...(head ? { head_sha: head } : {}) }));
  };
  return (
    <div class="fpr-host" data-placement={props.placement}>
      <Show
        when={shown()}
        fallback={
          <Show when={now().s === "no"} fallback={<PrWait />}>
            <Notice title={(now() as { why: string }).why} />
          </Show>
        }
      >
        {(snap) => (
          <>
            <Show when={earlier() && prDeltas(earlier()!, snap()).some((d) => d.changed)}>
              <PullRequestCompare before={earlier()!} after={snap()} />
            </Show>
            <PullRequestCard snapshot={snap()} placement={props.placement} onRefresh={atHead() && hubSupportsPrCardActions() ? refresh : undefined}>
              <Show when={atHead() && actsHere(props.placement) && !props.deliverable.archived && hubSupportsPrCardActions()}>
                <PrActionBar snapshot={snap()} act={act} />
              </Show>
            </PullRequestCard>
          </>
        )}
      </Show>
    </div>
  );
}

/** The card's stand-in while its snapshot is read: the bars the surface shows while a file opens. */
function PrWait(): JSX.Element {
  return (
    <div class="dlv-state fpr-wait" role="status" aria-label="Opening">
      <span class="dlv-skel" />
      <span class="dlv-skel" />
      <span class="dlv-skel" />
    </div>
  );
}

/**
 * The pull request adapter. Its kind is `html`, as the release's is: the contract has no pull request kind, and an
 * `html` crop is never faded at its foot (`inlineClip.ts`), nor searched.
 */
export const pullRequestAdapter: DeliverableAdapter = {
  id: "builtin.pull-request",
  kind: "html",
  canHandle: (mime) => isPullRequestMediaType(mime),
  capabilities: () => ({ view: true, annotate: true, edit: false, search: false, outline: false, compare: !prCardHidden(), selectors: ["whole"] }),
  Component: PullRequestGate,
};
