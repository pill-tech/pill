// A file no adapter draws yet: what it is, and a way to get it. Pill Office draws the same card for a file of its own
// that never opens (`said`: locked with a password, not Office inside, unreadable).

import { Show } from "solid-js";
import { Ic } from "../ui";
import type { DeliverableAdapterProps } from "./adapterContract";
import { useDeliverableHost } from "./hostContext";
import { saveDirectUrl } from "../files/download";
import { sizeWords } from "../files/progress";
import { isSafeFileUrl, isSafeProviderUrl } from "./types";
import { iconFor, kindOf } from "./library";
import { deliverableExt } from "./office/officeFormats";

/** Why a file an adapter takes never opens, and what to do about it: said in place of the kind and size. */
export interface FallbackSaid {
  icon: string;
  why: string;
  /** Empty where there is nothing to do but Download: its kind and size stand there. */
  next: string;
  /** What to press first, before Download (Try again). */
  action?: { label: string; run: () => void };
}

export default function FallbackCard(props: DeliverableAdapterProps & { said?: FallbackSaid }) {
  const ext = () => deliverableExt(props.deliverable).toUpperCase();
  const size = () => (props.revision ? sizeWords(props.revision.byte_size) : "");
  const provider = () => (props.deliverable.source.kind === "provider" ? props.deliverable.source : null);
  const host = useDeliverableHost();
  /** The host's own Download (a fresh "attachment" address, or the bytes held here); else the file's address, saved. */
  const save = () => (host?.download ? void host.download() : void saveDirectUrl(props.fileUrl, props.deliverable.name, { mime: props.deliverable.media_type }));
  /** What it is, a token each: its kind, then its size. */
  const facts = () => (
    <p class="dlv-fallback-meta">
      <span>{ext() || props.deliverable.media_type}</span>
      <Show when={size()}>
        <span>{size()}</span>
      </Show>
    </p>
  );
  return (
    <div class="dlv-fallback" data-adapter="fallback">
      <Ic i={props.said?.icon ?? iconFor(kindOf(`file.${deliverableExt(props.deliverable)}`, props.deliverable.media_type))} class="ic dlv-fallback-i" />
      {/* DELIVERABLES_UNIFIED_SPEC 2.5 and 13: a kind the surface does not draw says so, with Download. The file's name
          is the bar's (a card's head, on a crop), so the card never says it twice. */}
      <Show
        when={props.said}
        fallback={
          <>
            <p class="dlv-fallback-why">No preview for this kind of file</p>
            {facts()}
          </>
        }
      >
        {(said) => (
          <div class="dlv-fallback-said" role="alert">
            <p class="dlv-fallback-why">{said().why}</p>
            <Show when={said().next} fallback={facts()}>
              {(next) => <p class="dlv-fallback-next">{next()}</p>}
            </Show>
          </div>
        )}
      </Show>
      <div class="dlv-fallback-actions">
        <Show when={props.said?.action}>
          {(a) => (
            <button type="button" class="dlv-btn is-primary" onClick={() => a().run()}>
              {a().label}
            </button>
          )}
        </Show>
        <Show when={!!host?.download || isSafeFileUrl(props.fileUrl)}>
          <button type="button" class={props.said?.action ? "dlv-btn" : "dlv-btn is-primary"} aria-disabled={host?.downloading?.() ? "true" : undefined} onClick={save}>
            <Ic i="i-dl" />
            Download
          </button>
        </Show>
        <Show when={provider()} keyed>
          {(p) => (
            <Show when={isSafeProviderUrl(p.url)}>
              <a class="dlv-btn" href={p.url} target="_blank" rel="noopener noreferrer">
                Open in {p.provider}
              </a>
            </Show>
          )}
        </Show>
      </div>
    </div>
  );
}
