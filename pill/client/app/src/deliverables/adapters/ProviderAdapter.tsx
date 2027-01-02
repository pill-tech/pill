// A cloud provider's document in the Deliverable Surface (DL-4): a Google Doc, Sheet or Slides deck linked as a
// deliverable, shown two ways inside the surface's own chrome (its top bar, Notes, Pending Tray and SteerBar stay):
//
//   - Live view: the document itself, framed from `docs.google.com` in the person's own Google session, sandboxed,
//     sending no referrer, at an address rebuilt here from its id (`providerUrl.ts`), never a stored link. A frame
//     still loading stays; past a few seconds a way out is offered beside it. A frame this page's policy refuses (the
//     static host frames no Google page, and none frames Google's sign-in, where a private document sends its frame)
//     or a provider that is never framed (Notion, Figma) draws an honest panel instead: Open in Google Docs, and Pull
//     a copy into Pill. A thread's or a notice's card frames nothing and draws no button in its inert crop (its head
//     carries Open): two short labels, the product and Synced copy not pulled (External link for a provider that
//     never syncs), whatever its link.
//   - Synced copy: the copy pulled into Pill, drawn by its own adapter (Office), where people and
//     agents co-edit, compare and anchor notes on its revisions. Pull latest brings Google's version in, and pulling
//     over edits made in Pill asks first. Push sends those edits back (DL-4B) while the hub says they can go
//     (`can_push`); off, its few words of why are its tooltip. A document changed in Google since the last pull says
//     Conflict, itself a button that pulls the latest.
//
// The hub does the work (`deliverables.provider_*`, `crates/hub/src/deliverable_providers`), asked by the view around
// the surface (`DeliverableView`): nothing here talks to the hub, nor to Google but the frame.

import { Show, createContext, createSignal, onCleanup, useContext } from "solid-js";
import { confirmDiscard, useDeliverableHost } from "../hostContext";
import { Menu, MenuContent, MenuItemIndicator, MenuRadioGroup, MenuRadioItem, MenuTrigger } from "@ui-sdk/solid/menu";
import type { DeliverableAdapter, DeliverableAdapterProps, DeliverableCapabilities } from "../adapterContract";
import { Glyph } from "./shared";
import { canPull, canPush, fallbackWords, isConflict, isFramableProviderUrl, providerDocOf, providerNameOf, pushBlockedReason, syncWord, type ProviderBusy, type ProviderDoc, type ProviderMode, type ProviderPanelReason, type ProviderStatus } from "../providerUrl";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

// ------------------------------------------------------------------------------------------------- the context

/** What the view around the surface knows of the provider, for the live frame's fallback panel. */
export interface ProviderHost {
  status: () => ProviderStatus | null;
  /** Pulls a copy into Pill (and shows it): the fallback's second way out. */
  pull?: () => void;
  busy: () => ProviderBusy;
}

export const ProviderHostContext = createContext<ProviderHost | null>(null);

// --------------------------------------------------------------------------------------------- the live frame

/** How long a frame may take to say it loaded before the fallback is offered beside it. */
export const FRAME_WAIT_MS = 8000;

/** The frame's sandbox: Google's own page runs as Google's origin (never this app's), opens its own popups, nothing more. */
export const FRAME_SANDBOX = "allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";

const CAPABILITIES: DeliverableCapabilities = { view: true, annotate: true, edit: false, search: false, outline: false, compare: false, selectors: ["whole"] };

function ProviderPanel(props: { doc: ProviderDoc | null; reason: ProviderPanelReason; status: ProviderStatus | null; onPull?: () => void; busy: boolean; fallbackTitle?: string | null }) {
  /** A card with no link to read and no status to name it says the file's own product (`Google Sheets`), never "its provider". */
  const words = () => {
    const w = fallbackWords(props.doc, props.status, props.reason);
    return props.reason === "card" && !props.doc && !props.status?.provider_name && props.fallbackTitle ? { ...w, title: props.fallbackTitle } : w;
  };
  return (
    <div class="dlv-prov-panel" role="status" data-reason={props.reason}>
      <p class="dlv-prov-panel-title">{words().title}</p>
      <p class="dlv-prov-panel-body">{words().body}</p>
      {/* A thread's card is inert (its head's Open opens the file): no button is drawn in it that could never be pressed. */}
      <Show when={props.reason !== "card"}>
        <div class="dlv-prov-panel-actions">
          <Show when={props.doc}>
            {(d) => (
              <a class="dlv-btn is-primary" href={d().openUrl} target="_blank" rel="noopener noreferrer">
                {t("deliverables.openIn", { provider: d().productName })}
              </a>
            )}
          </Show>
          <Show when={props.onPull && props.doc?.syncs && canPull(props.status)}>
            <button type="button" class="dlv-btn" disabled={props.busy} onClick={() => props.onPull?.()}>
              {props.busy ? t("deliverables.provider.pulling") : t("deliverables.provider.pullACopyIntoPill")}
            </button>
          </Show>
        </div>
      </Show>
    </div>
  );
}

/**
 * Whether a policy violation is this page refusing a Google document's frame. A document that needs a sign-in sends its
 * frame on to Google's own pages, and the violation then names where it was sent, not the document: those hosts count
 * only while `framed`, the address in this view's frame, is a Google document's.
 */
export function refusesGoogleFrame(e: { effectiveDirective?: string; violatedDirective?: string; blockedURI?: string }, framed?: string | null): boolean {
  const directive = e.effectiveDirective || e.violatedDirective || "";
  if (!/^(frame|child)-src/.test(directive)) return false;
  const blocked = e.blockedURI ?? "";
  if (/^https:\/\/docs\.google\.com(\/|$)/.test(blocked)) return true;
  return !!framed && isFramableProviderUrl(framed) && /^https:\/\/(accounts|www)\.google\.com(\/|$)/.test(blocked);
}

/** The live view: the provider's own frame (with a way out beside it once it is slow), or the honest panel. */
export function ProviderLiveView(props: DeliverableAdapterProps) {
  const host = useContext(ProviderHostContext);
  const doc = () => providerDocOf(props.deliverable.source as { kind: string; provider?: string; external_id?: string; url?: string | null });
  const status = () => host?.status() ?? null;
  const src = () => {
    const d = doc();
    if (!d) return null;
    const url = props.readOnly ? d.previewUrl : d.embedUrl;
    return isFramableProviderUrl(url) ? url : null;
  };
  const [loaded, setLoaded] = createSignal(false, { ownedWrite: true });
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  // This page's own policy keeping Google's frame out (the static host): it never loads here.
  const [refused, setRefused] = createSignal(false, { ownedWrite: true });
  const timer = setTimeout(() => setLate(true), FRAME_WAIT_MS);
  const onViolation = (e: Event) => {
    // A card frames nothing, so no sign-in page refused here was its own.
    if (refusesGoogleFrame(e as SecurityPolicyViolationEvent, props.placement === "inline" ? null : src())) setRefused(true);
  };
  if (typeof document !== "undefined") document.addEventListener("securitypolicyviolation", onViolation);
  onCleanup(() => {
    clearTimeout(timer);
    if (typeof document !== "undefined") document.removeEventListener("securitypolicyviolation", onViolation);
  });
  /** Why the panel stands in the frame's place, if it does. */
  const instead = (): ProviderPanelReason | null => {
    // A thread's or a notice's card frames nothing (one live frame per message would be heavy, and a card is a glance),
    // whatever its link: a link-only provider (Notion) or one that cannot be read is a card's two labels too, never
    // an Open in … that its inert crop could never press.
    if (props.placement === "inline") return "card";
    if (!doc() || !src()) return "link_only";
    if (refused()) return "blocked";
    return null;
  };
  const pullHere = () => !!host?.pull && !!doc()?.syncs && canPull(status());
  return (
    <div class="dlv-prov" data-adapter="provider" data-loaded={loaded() ? "" : undefined} data-slow={late() && !loaded() ? "" : undefined}>
      <Show when={instead() === null}>
        {/* Never taken down while it loads: a slow Google editor (a phone's) still arrives. */}
        <iframe
          class="dlv-prov-frame"
          src={src()!}
          title={t("deliverables.provider.titled", { name: props.deliverable.name, provider: doc()?.productName ?? t("deliverables.provider.itsProvider") })}
          sandbox={FRAME_SANDBOX}
          referrerpolicy="no-referrer"
          allow="clipboard-read; clipboard-write"
          onLoad={() => setLoaded(true)}
        />
        {/* A browser that keeps the frame out still says it loaded (its own error page): the way out is always here,
            said louder once it is slow. */}
        <p class="dlv-prov-hint" data-slow={late() && !loaded() ? "" : undefined}>
          <span>{late() && !loaded() ? t("deliverables.provider.slow", { product: doc()?.productName ?? t("deliverables.provider.itStart") }) : t("deliverables.provider.notShowing", { product: doc()?.productName ?? t("deliverables.provider.itWithin") })}</span>
          <a class="dlv-link" href={doc()!.openUrl} target="_blank" rel="noopener noreferrer">
            {t("deliverables.openIn", { provider: doc()?.productName ?? t("deliverables.provider.itsProvider") })}
          </a>
          <Show when={pullHere()}>
            <button type="button" class="dlv-link" disabled={host?.busy() === "pull"} onClick={() => host?.pull?.()}>
              {t("deliverables.provider.pullACopyIntoPill")}
            </button>
          </Show>
        </p>
      </Show>
      <Show when={instead()}>{(r) => <ProviderPanel doc={doc()} reason={r()} status={status()} onPull={host?.pull} busy={host?.busy() === "pull"} fallbackTitle={providerNameOf(props.deliverable)} />}</Show>
    </div>
  );
}

/** The live view as an adapter: never chosen by type (`canHandle` is false); the view hands it to the surface. */
export const providerAdapter: DeliverableAdapter = {
  id: "provider",
  kind: "html",
  canHandle: () => false,
  capabilities: () => CAPABILITIES,
  Component: ProviderLiveView,
};

// ------------------------------------------------------------------------------------------------------ the row

export interface ProviderBarProps {
  doc: ProviderDoc | null;
  status: ProviderStatus | null;
  mode: ProviderMode;
  onMode: (mode: ProviderMode) => void;
  /** Pull latest; `force` once the person said yes to pulling over edits made in Pill. */
  onPull: (force?: boolean) => void;
  /** Push the edits made in Pill back to the provider; none: no Push is offered. */
  onPush?: () => void;
  busy: ProviderBusy;
  /** The last refusal, in words. */
  error?: string | null;
  /** The member may change it (not archived, not a reading host). */
  canSync: boolean;
}

/** Each row's own id for why Push is off: two views of one deliverable never share it. */
let pushWhyIds = 0;

/**
 * The provider's row under the top bar, one quiet strip that never wraps and draws no box at rest (Direction B): its
 * product a plain label (under 680px of surface only its name in the toolbar's label), the mode as one inline switcher
 * (`Synced copy ▾`, a menu as Rev's is), the sync word, then the actions at the end. The action the state leads with
 * (Push once there are edits it can send; Pull when the copy is missing or in conflict) is crisp text in the ink, never
 * a filled slab; a hairline parts it from the ghost glyphs after it. Conflict is the fault's word and glyph, no box.
 * Push shows only once there are edits made in Pill: Synced at rest is the switcher and two glyphs. Off, Push stays
 * focusable and a press says why in the error line (the one thing that drops below). Under 680px a ghost Pull and Open
 * are their glyphs alone, named by their labels. Every control 44px on touch, its face 32px inside. Pulling over edits
 * made in Pill asks first (they stay in the revision history). Conflict pulls the latest in one press. A conflict keeps
 * its layout while the pull that settles it runs (Conflict's place, Pull leading, no Push popping in), and a sync
 * under way is said at any width.
 */
export function ProviderBar(props: ProviderBarProps) {
  const surface = useDeliverableHost();
  const product = () => props.doc?.productName ?? props.status?.provider_name ?? t("deliverables.provider.itsProvider");
  const syncs = () => props.doc?.syncs ?? props.status?.syncs ?? false;
  const word = () => syncWord(props.status, props.busy);
  const hasCopy = () => props.status?.snapshot === "kept";
  const conflict = () => isConflict(props.status) && !props.busy;
  /** The row is laid out for a conflict: one found, or the pull that settles it under way. */
  const conflictLayout = () => isConflict(props.status) && (!props.busy || props.busy === "pull");
  /** Conflict as a button (it pulls the latest); else, while it is still found, as a word that is never hidden. */
  const conflictShown = () => syncs() && conflict() && props.canSync && canPull(props.status);
  const pushOn = () => !props.busy && canPush(props.status);
  const whyNot = () => (pushOn() || props.busy ? null : pushBlockedReason(props.status));
  /** Push is offered once there are edits made in Pill to send (or while they go). */
  const pushShown = () => syncs() && props.canSync && !!props.onPush && hasCopy() && (!!props.status?.local_changes || props.busy === "push");
  /** Pull leads only when the copy needs it (missing, or behind a version changed at the provider), once it is known. */
  const pullLeads = () => !!props.status && (conflictLayout() || !hasCopy());
  const pullWords = () => (props.busy === "pull" ? t("deliverables.provider.pulling") : hasCopy() ? t("deliverables.provider.pullLatest") : t("deliverables.provider.pullACopy"));
  const whyId = `dlv-prov-push-why-${++pushWhyIds}`;
  const modeWords = () => (props.mode === "live" ? t("deliverables.provider.liveView") : t("deliverables.provider.syncedCopy"));
  /**
   * Why Push is off, said in the error line once the person presses it (a touch, a key: no hover to show a title). Said
   * only while it still holds: the same reason, Push still offered, the same refusal beside it; a pull lets it go.
   */
  const [said, setSaid] = createSignal<{ why: string; error: string | null } | null>(null);
  const saidNow = () => {
    const s = said();
    return s && pushShown() && s.why === whyNot() && s.error === (props.error ?? null) ? s.why : null;
  };
  const pressPush = () => {
    const why = whyNot();
    if (!pushOn()) return void setSaid(why ? { why, error: props.error ?? null } : null);
    setSaid(null);
    props.onPush?.();
  };
  const pull = async () => {
    setSaid(null);
    if (!props.status?.local_changes) return props.onPull(false);
    const yes = await confirmDiscard(surface, t("deliverables.provider.pullOver", { product: product() }));
    if (yes) props.onPull(true);
  };
  return (
    <div class="dlv-prov-row" role="toolbar" aria-label={t("deliverables.provider.syncOf", { product: product() })} data-syncs={syncs() ? "" : undefined} data-conflict={syncs() && conflictLayout() ? "" : undefined}>
      <span class="dlv-prov-badge">{product()}</span>
      <Show when={syncs()}>
        <Menu>
          <MenuTrigger class="dlv-prov-mode" aria-label={t("deliverables.provider.showing", { mode: modeWords() })} title={t("deliverables.provider.show")}>
            <span class="dlv-prov-mode-word">{modeWords()}</span>
            <Glyph i="i-down" />
          </MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-prov-mode-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.provider.show")}>
            <MenuRadioGroup value={props.mode} onValueChange={(v: string) => v && v !== props.mode && props.onMode(v as ProviderMode)}>
              <MenuRadioItem class="mi dlv-prov-mode-row" value="synced" label={t("deliverables.provider.syncedCopy")} disabled={!hasCopy()} closeOnSelect>
                <MenuItemIndicator class="dlv-rev-check" keepMounted>
                  <Glyph i="i-check" />
                </MenuItemIndicator>
                <span>{t("deliverables.provider.syncedCopy")}</span>
              </MenuRadioItem>
              <MenuRadioItem class="mi dlv-prov-mode-row" value="live" label={t("deliverables.provider.liveView")} closeOnSelect>
                <MenuItemIndicator class="dlv-rev-check" keepMounted>
                  <Glyph i="i-check" />
                </MenuItemIndicator>
                <span>{t("deliverables.provider.liveView")}</span>
              </MenuRadioItem>
            </MenuRadioGroup>
          </MenuContent>
        </Menu>
        <Show
          when={conflictShown()}
          fallback={
            <Show when={word()}>
              <span class={`dlv-prov-word${props.busy ? " is-busy" : ""}${conflictLayout() ? " is-conflict" : ""}`} role="status" aria-live="polite">
                {word()}
              </span>
            </Show>
          }
        >
          <button type="button" class="dlv-prov-word dlv-prov-conflict" title={t("deliverables.provider.pullLatest")} aria-label={t("deliverables.provider.conflictPullLatest")} onClick={() => void pull()}>
            <Glyph i="i-warn" />
            <span>{t("deliverables.state.conflict")}</span>
          </button>
        </Show>
      </Show>
      <div class="dlv-prov-actions">
        <Show when={pushShown()}>
          <button
            type="button"
            class={`dlv-btn dlv-prov-push${pushOn() || props.busy === "push" ? " is-primary" : " is-blocked"}`}
            aria-disabled={pushOn() ? undefined : "true"}
            title={whyNot() ?? undefined}
            aria-describedby={whyNot() ? whyId : undefined}
            onClick={pressPush}
          >
            <Glyph i="i-upl" />
            <span>{props.busy === "push" ? t("deliverables.provider.pushing") : t("deliverables.provider.push")}</span>
          </button>
          <Show when={whyNot()}>
            <span id={whyId} hidden>
              {whyNot()}
            </span>
          </Show>
          <Show when={!pullLeads() && props.canSync}>
            <span class="dlv-prov-sep" aria-hidden="true" />
          </Show>
        </Show>
        <Show when={syncs() && props.canSync}>
          <button
            type="button"
            class={`dlv-btn dlv-prov-pull${pullLeads() ? " is-primary" : ""}`}
            disabled={!!props.busy || !canPull(props.status)}
            aria-label={pullWords()}
            title={canPull(props.status) ? pullWords() : (props.status?.connection_message ?? pullWords())}
            onClick={() => void pull()}
          >
            <Glyph i="i-loop" />
            <span class="dlv-prov-lbl">
              <Show when={pullWords() === t("deliverables.provider.pullLatest")} fallback={pullWords()}>
                {t("deliverables.provider.pull")}<span class="dlv-prov-more">{t("deliverables.provider.latest")}</span>
              </Show>
            </span>
          </button>
          <Show when={pullLeads() && props.doc}>
            <span class="dlv-prov-sep" aria-hidden="true" />
          </Show>
        </Show>
        <Show when={props.doc}>
          {(d) => (
            <a class="dlv-btn dlv-prov-open" href={d().openUrl} target="_blank" rel="noopener noreferrer" aria-label={t("deliverables.openIn", { provider: d().productName })} title={t("deliverables.openIn", { provider: d().productName })}>
              <Glyph i="i-open" />
              <span class="dlv-prov-lbl">{syncs() ? t("deliverables.open") : t("deliverables.openIn", { provider: d().productName })}</span>
            </a>
          )}
        </Show>
      </div>
      <Show when={saidNow() ?? props.error}>
        {(words) => (
          <p class="dlv-prov-error" role="alert">
            {words()}
          </p>
        )}
      </Show>
    </div>
  );
}

/** Every word the row and the panel may say, for the glossary lint. */
export const PROVIDER_WORDS: readonly string[] = ["Synced copy", "Live view", "Pull latest", "Pull a copy", "Pulling", "Open", "Push", "Pushing", "Synced", "Edited in Pill", "Conflict", "Not pulled", "Removed"];

/** The badge a card shows for a provider's document (its product), or null for any other deliverable. */
export function ProviderBadge(props: { source: { kind: string; provider?: string; external_id?: string; url?: string | null } }) {
  const doc = () => providerDocOf(props.source);
  return <Show when={doc()}>{(d) => <span class="dlv-prov-badge">{d().productName}</span>}</Show>;
}

