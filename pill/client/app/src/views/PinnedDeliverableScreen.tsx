// A pinned Deliverable opened from the sidebar (Sidebar Pages S4, Surface 4), at its pin's address
// (`#/view/<slug>`, `#/p/<project>/view/<slug>`): the app's one Deliverable Surface, Expanded (Full screen on a phone),
// on the file as it is now (its head revision, or a live file's own bytes). More holds the pin's own actions: Unpin
// from sidebar (the pin's row alone: never the Deliverable, never its file), Rename, Move to… and Copy link.
//
// An archived Deliverable opens read-only with `Archived — Restore | Unpin from sidebar` (the surface's own banner).
// One whose file cannot be read says `Deliverable unavailable`, with Unpin from sidebar and Try again; one too large to
// show here says so and how large it is, with Download in Try again's place (it is as large the next time).

import { Show, createEffect, createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn } from "../kit/Button";
import { Page } from "../kit/Page";
import { Empty } from "../kit/States";
import { toast } from "../kit/Toast";
import { copyText } from "../clipboard";
import { back, go, hashOf, phone } from "../route";
import { backLabel, backTarget, liveNames, placeLabel } from "../shell/backLabel";
import { paneBack, wideBack } from "../shell/wideBack";
import { SharedSurface } from "../deliverables/sharedSurface";
import { deliverableReason, restoreDeliverable } from "../deliverables/hubBridge";
import type { DeliverableRecord } from "../deliverables/types";
import { bytes, readerTrouble, tooLargeHere } from "../files/explorer";
import { RenameSheet } from "./RenameSheet";
import { MoveSheet } from "./MoveSheet";
import { pinView, unpinDeliverable } from "./commands";
import { viewPlace, viewsPlace } from "./data";
import { titleOf, type ViewRow } from "./model";

/** The pin's own actions, after Unpin in the surface's More. */
const PIN_ACTIONS = [
  { value: "rename", label: "Rename" },
  { value: "move", label: "Move to…" },
] as const;

export function PinnedDeliverableScreen(props: { view: Accessor<ViewRow> }): JSX.Element {
  const v = props.view;
  const [sheet, setSheet] = createSignal<null | "rename" | "move">(null);
  // The revision chosen in Version history (`Rev N ▾`), or null for the file as it is now: the pin's address names
  // none, so it is kept here, and goes when the pin opens another Deliverable.
  const [rev, setRev] = createSignal<string | null>(null, { ownedWrite: true });
  // Keyed on a memo of the Deliverable's id: an effect compares nothing (Solid 2), and the pin's row is made again on
  // any sidebar change, which would put the file back at its latest under the member (Review 1 P2-1).
  const deliverable = createMemo(() => v().deliverable);
  // The Deliverable's record as the surface loaded it: its thread is what More's Open thread opens. Let go with the
  // pin's Deliverable, so another file never offers the last one's thread.
  const [record, setRecord] = createSignal<DeliverableRecord | null>(null, { ownedWrite: true });
  createEffect(
    deliverable,
    () => {
      setRev(null);
      setRecord(null);
    },
    { defer: true },
  );
  const openThread = () => {
    const r = record();
    if (r?.thread) go({ project: r.project ?? v().project ?? null, screen: { kind: "thread", id: r.thread } });
  };
  const unpin = async () => {
    const project = v().project;
    const done = await unpinDeliverable(v().id);
    if (!done.ok) return void toast(done.why);
    toast("Unpinned from sidebar");
    go(viewsPlace(project), { replace: true });
  };
  // A pin hidden from the sidebar, or suggested by an agent: Pin to sidebar puts this row back (never a second pin).
  const repin = async () => {
    const done = await pinView(v().id);
    toast(done.ok ? "Pinned to sidebar" : done.why);
  };
  const copyLink = async () => {
    const url = `${location.origin}${location.pathname}${location.search}${hashOf(viewPlace(v()))}`;
    toast((await copyText(url)) ? "Link copied" : "Copying did not work. Select it and copy by hand.");
  };
  const restore = async () => {
    try {
      await restoreDeliverable(v().deliverable!);
      toast("Restored");
    } catch {
      toast("Could not restore it. Try again.");
    }
  };
  return (
    <section class="main dlv-page vw-pin" aria-label={titleOf(v())}>
      <SharedSurface
        target={{ kind: "deliverable", id: v().deliverable!, rev: null, compare: null }}
        rev={rev()}
        onPickRevision={(r, opts) => setRev(opts?.latest ? null : String(r.seq))}
        placement={phone() ? "mobile" : "fullpage"}
        context="page"
        // A pushed screen: its Back on a phone, and on a desktop or an iPad whenever there is somewhere to go back to.
        onClose={paneBack() ? () => void back() : undefined}
        // The surface says its own words as given: where Back lands ("Back to Home", "Back to Views").
        backLabel={backLabel()}
        canShowBeside={false}
        onCopyLink={() => void copyLink()}
        onSaid={(w) => toast(w)}
        onLoaded={(l) => setRecord(l.deliverable)}
        // Open thread (More): the steer foot draws no line of the thread's, so its thread is reached from here.
        onOpenThread={record()?.thread ? openThread : undefined}
        sidebarPin={{ pinned: v().status === "pinned" }}
        onToggleSidebarPin={(pinned) => void (pinned ? repin() : unpin())}
        onUnpinSidebar={() => void unpin()}
        onRestore={() => void restore()}
        sidebarActions={PIN_ACTIONS}
        onSidebarAction={(a) => setSheet(a === "move" ? "move" : a === "rename" ? "rename" : null)}
        fallback={(why, retry, file) => (
          <Page class="vw-unavail-page" layout="full" title={titleOf(v())} back={paneBack() ? () => void back() : undefined} deskBack backLabel={placeLabel(backTarget() ?? viewsPlace(v().project ?? null), liveNames)}>
          <div class="vw-unavail" role="alert">
            <Show
              when={tooLargeHere(why)}
              fallback={
                <Empty
                  icon="i-fault"
                  title="Deliverable unavailable"
                  text={deliverableReason(why) ?? "Its file can't be read now. It may have been moved or deleted, or its machine is away."}
                  actions={
                    <>
                      <Btn onClick={() => void unpin()}>Unpin from sidebar</Btn>
                      <Btn kind="quiet" onClick={retry}>
                        Try again
                      </Btn>
                    </>
                  }
                />
              }
            >
              <Empty
                icon="i-doc"
                title={readerTrouble(why, null, file).title}
                facts={
                  file?.size ? (
                    <>
                      <Show when={file.name && file.kind}>{(kind) => <span>{kind()}</span>}</Show>
                      <span>{bytes(file.size)}</span>
                    </>
                  ) : undefined
                }
                actions={
                  <>
                    <Show when={file?.onDownload}>
                      <Btn kind="pri" icon="i-dl" aria-disabled={file?.busy ? "true" : undefined} onClick={() => file?.onDownload?.()}>
                        Download
                      </Btn>
                    </Show>
                    <Btn kind={file?.onDownload ? "" : "pri"} onClick={() => void unpin()}>
                      Unpin from sidebar
                    </Btn>
                  </>
                }
              />
            </Show>
          </div>
          </Page>
        )}
      />
      <Show when={sheet() === "rename"}>
        <RenameSheet open view={v()} onClose={() => setSheet(null)} />
      </Show>
      <MoveSheet open={sheet() === "move"} view={v()} onClose={() => setSheet(null)} follow />
    </section>
  );
}
