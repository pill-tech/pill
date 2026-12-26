// The release deliverable's adapter (NI-P2, `application/vnd.pill.release+json`): reads the hub's snapshot of one
// published build or web deploy (bytes held on this device, a hub stream, a pill.link relay, a desktop or mobile shell's
// file alike, through `useBytes`), checks it fail-closed (`parseReleasePayload`), and draws its card: AppDrop's App Build
// Card for an `app_build`, the Web Deploy Release Card (NI-W1) for a `web_deploy`. In Compare (on the main side) it
// reads the earlier one too and sets the two side by side as a ledger (only two of one kind), and tells the stepper which
// fields moved. Nothing here is edited: a build is published again, a site deployed again, never changed in place.

import { Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapter, DeliverableAdapterProps } from "../adapterContract";
import type { CompareChange } from "../notes/notesModel";
import { Notice, useBytes, useViewerSaveState } from "../adapters/shared";
import { getPlatform } from "../../platform";
import { AppBuildCard, ReleaseDeltaLedger } from "./AppBuildCard";
import { WebDeployCard, WebDeployDeltaLedger, webDeploySurfaceOf } from "./WebDeployCard";
import {
  installSurfaceOf,
  isReleaseMediaType,
  liveLinkOf,
  parseReleasePayload,
  releaseDeltas,
  webDeployDeltas,
  webOsOf,
  type AppBuildReleaseV1,
  type ReleaseDeliverableV1,
  type WebDeployReleaseV1,
} from "./releaseTypes";
import { useTailscaleConnected } from "./tailscaleDetect";
import "./release-card.css";
import "./web-deploy-card.css";

/** The most of a snapshot read: its JSON with a 256 KiB icon is well under it. */
export const RELEASE_MOST = 512 * 1024;

/** A phone's window, as the app's own layout says it (`(max-width: 600px)`). */
const PHONE_QUERY = "(max-width: 600px)";
const COARSE_QUERY = "(pointer: coarse)";

/**
 * This device as the card reads it: its app, a phone's window, a finger, and in a browser its own mobile system. Kept
 * current as a window turns or resizes.
 */
function useDevice(): () => { platformKind: string; phone: boolean; coarse: boolean; webOs: "ios" | "android" | null } {
  let platformKind = "web";
  try {
    platformKind = getPlatform().kind;
  } catch {
    // A page with no bridge reads as the web.
  }
  const webOs = platformKind === "web" && typeof navigator !== "undefined" ? webOsOf(navigator) : null;
  const mq = (q: string) => (typeof matchMedia === "function" ? matchMedia(q) : null);
  const phoneQ = mq(PHONE_QUERY);
  const coarseQ = mq(COARSE_QUERY);
  const read = () => ({ platformKind, webOs, phone: !!phoneQ?.matches || document.documentElement.dataset.uAt === "phone", coarse: !!coarseQ?.matches });
  const [now, setNow] = createSignal(read(), { ownedWrite: true });
  const again = () => setNow(read());
  phoneQ?.addEventListener("change", again);
  coarseQ?.addEventListener("change", again);
  onCleanup(() => {
    phoneQ?.removeEventListener("change", again);
    coarseQ?.removeEventListener("change", again);
  });
  return now;
}

/** The snapshot at an address, read and checked: `wait`, the build, or why it can't be shown. */
type Read = { s: "wait" } | { s: "ok"; release: ReleaseDeliverableV1 } | { s: "no"; why: string };

/** The read's release when it is an app build, else null. */
const appBuildOf = (r: Read): AppBuildReleaseV1 | null => (r.s === "ok" && r.release.kind === "app_build" ? r.release : null);
/** The read's release when it is a web deploy, else null. */
const webDeployOf = (r: Read): WebDeployReleaseV1 | null => (r.s === "ok" && r.release.kind === "web_deploy" ? r.release : null);

function useRelease(url: () => string): () => Read {
  const bytes = useBytes(url, RELEASE_MOST);
  return createMemo<Read>(() => {
    const b = bytes();
    if (b.s === "wait") return { s: "wait" };
    // A build's details are a page of words: anything this long was never made as one.
    if (b.s === "big" || b.s === "stopped") return { s: "no", why: "This build's details couldn't be read" };
    if (b.s === "no") return { s: "no", why: b.why };
    const release = parseReleasePayload(b.bytes);
    return release ? { s: "ok", release } : { s: "no", why: "This build's details couldn't be read" };
  });
}

function ReleaseView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const now = useRelease(() => props.fileUrl);
  const before = useRelease(() => props.compareWith?.fileUrl ?? "");
  const device = useDevice();
  const tailscale = useTailscaleConnected();
  const surface = () => installSurfaceOf(device());
  // A build that is no longer the file's head (a thread's card stays on its own build): its link installs the newest.
  const liveLink = (rev: number) => liveLinkOf(props.deliverable, props.revision, rev);
  // Compare's stepper walks the fields that moved, so it never says "No differences" beside the ledger.
  createEffect(
    () => {
      const a = now();
      const b = props.compareWith ? before() : null;
      if (!b) return null;
      const [apps, webs] = [[appBuildOf(b), appBuildOf(a)], [webDeployOf(b), webDeployOf(a)]] as const;
      if (apps[0] && apps[1]) return releaseDeltas(apps[0], apps[1]).filter((d) => d.changed);
      if (webs[0] && webs[1]) return webDeployDeltas(webs[0], webs[1]).filter((d) => d.changed);
      return null;
    },
    (moved) => {
      const changes: CompareChange[] | null = moved ? moved.map((d) => ({ selector: null, where: d.label, how: "changed" })) : null;
      props.onCompareChanges?.(changes);
    },
  );
  return (
    <div class="rba" data-placement={props.placement}>
      <Show
        when={now().s === "ok"}
        fallback={
          <Show when={now().s === "no"} fallback={<ReleaseWait />}>
            <Notice title={(now() as { why: string }).why} />
          </Show>
        }
      >
        <Show when={appBuildOf(now())}>
          {(release) => (
            <>
              <Show when={props.compareWith ? appBuildOf(before()) : null}>{(earlier) => <ReleaseDeltaLedger before={earlier()} after={release()} />}</Show>
              <AppBuildCard
                release={release()}
                placement={props.placement}
                surface={surface()}
                platformKind={device().platformKind}
                webOs={device().webOs}
                phone={device().phone}
                tailscale={tailscale()}
                supersededByHead={liveLink(release().revision).superseded}
                latestRevision={liveLink(release().revision).latest}
              />
            </>
          )}
        </Show>
        <Show when={webDeployOf(now())}>
          {(deploy) => (
            <>
              <Show when={props.compareWith ? webDeployOf(before()) : null}>{(earlier) => <WebDeployDeltaLedger before={earlier()} after={deploy()} />}</Show>
              <WebDeployCard
                release={deploy()}
                placement={props.placement}
                surface={webDeploySurfaceOf(device())}
                deliverable={props.deliverable.id}
                revision={props.revision?.id ?? props.deliverable.head_revision ?? null}
                project={props.deliverable.project ?? null}
                superseded={liveLink(deploy().revision).superseded}
              />
            </>
          )}
        </Show>
      </Show>
    </div>
  );
}

/** The card's stand-in while its snapshot is read: the bars the surface shows while a file opens. */
function ReleaseWait(): JSX.Element {
  return (
    <div class="dlv-state rla-wait" role="status" aria-label="Opening">
      <span class="dlv-skel" />
      <span class="dlv-skel" />
      <span class="dlv-skel" />
    </div>
  );
}

/**
 * The release adapter. Its kind is `html`, as the provider's and the fallback's are: the contract has no release kind,
 * and an `html` crop is never faded at its foot (`inlineClip.ts`), nor searched.
 */
export const releaseAdapter: DeliverableAdapter = {
  id: "builtin.release",
  kind: "html",
  canHandle: (mime) => isReleaseMediaType(mime),
  capabilities: () => ({ view: true, annotate: true, edit: false, search: false, outline: false, compare: true, selectors: ["whole"] }),
  Component: ReleaseView,
};
