// A synced login the hub cannot read (`provenance_unread`), taken again from its password manager (`vault.item_retake`):
// Pill's copy let go and the manager's in its place, under the same name, so who may use it stays as it was. Pressed on
// the login's own page and on its source's, and asked about first where something may be lost:
//
// - a change made in Pill that may not have reached the manager;
// - the login itself, where the manager has none that is this one: Pill's copy goes, with its permissions.
//
// The hub says which (`outcome`), and changes nothing until it is agreed to. Offered where the hub knows the command
// (`feat:vault_item_retake`) and a source the login may be of is connected: with none there is nowhere to ask.

import { createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { PROVIDER_INFO, entryTitle, syncErrorWords, unreadMayBeOf } from "@pill/sync";
import type { VaultEntry, VaultSource } from "@pill/sync";
import { hasFeature } from "../features";
import { str } from "../ui";
import { Confirm } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { HUB_SAYS, plainWords } from "../shell/refusals";
import { noLine, lineUp, providerHidden, refreshVault, vaultSyncEnabled } from "./vaultParts";
import { vaultSend } from "./vaultLock";
import "../i18n/catalogs/en/settings";
import { t } from "../i18n/t";
import { syncSaid } from "./syncSaid";

/** Whether `e` can be taken again from one of `sources`, the workspace's. */
export const retakeOffered = (e: VaultEntry, sources: readonly VaultSource[]): boolean => hasFeature("vault_item_retake") && vaultSyncEnabled() && sources.some((s) => unreadMayBeOf(e, s) && !providerHidden(s.provider));

/** Whose login it is, as a sentence says it. */
export const retakenFrom = (e: Pick<VaultEntry, "provider">): string => (e.provider ? PROVIDER_INFO[e.provider].name : t("settings.vaultEntry.passwordManager"));

/** What the owner is asked before it is done, and agrees to with the press. */
type Asking = "change" | "not_found";

/** One page's Sync again: the press, which login it is at, and the question it may ask. */
export interface Retake {
  /** Starts it for `e`; one at a time. */
  start: (e: VaultEntry) => void;
  /** The name of the login it is at, or "". */
  at: () => string;
  /** Its question, drawn once on the page. */
  Ask: () => JSX.Element;
}

/** `onRemoved`: what the page does once Pill's copy is gone, before the vault is read again. */
export function useRetake(onRemoved?: (e: VaultEntry) => void): Retake {
  const [busy, setBusy] = createSignal<VaultEntry | null>(null);
  // Kept while its dialog closes, so its words stand until it is gone.
  const [asked, setAsked] = createSignal<{ e: VaultEntry; of: Asking } | null>(null);
  const [open, setOpen] = createSignal(false);
  const [why, setWhy] = createSignal("");
  // Which press an answer belongs to: one that comes after Cancel, or once the page is left, asks nothing and goes nowhere.
  // What was sent is still out then, so it stays busy until it is answered: no second press beside it.
  let session = 0;
  onCleanup(() => session++);
  const shut = () => {
    session++;
    setOpen(false);
    setWhy("");
  };
  const send = async (e: VaultEntry, agreed?: Asking) => {
    if (busy()) return;
    const title = entryTitle(e);
    // Said in the dialog while it is open, else in a toast.
    const refuse = (said: string) => (agreed ? setWhy(said) : toast({ text: said, tone: "fault" }));
    if (!lineUp()) return void refuse(noLine());
    const mine = session;
    setBusy(e);
    setWhy("");
    const not = t("settings.vaultRetake.notSynced", { entryTitle: title });
    let no = not;
    try {
      const a = await vaultSend("vault.item_retake", { name: e.name, ...(agreed ? { agreed } : {}) }).answer;
      setBusy(null);
      const out = ((a as { output?: unknown }).output ?? {}) as Record<string, unknown>;
      const outcome = a.ok ? str(out.outcome) : "";
      if (outcome === "taken" || outcome === "removed") {
        const here = mine === session;
        if (here) shut();
        if (here && outcome === "removed") onRemoved?.(e);
        void refreshVault(true);
        return void toast({ text: t(outcome === "taken" ? "settings.vaultRetake.synced" : "settings.vaultRetake.removed", { entryTitle: title }) });
      }
      if (outcome === "change_may_be_lost" || outcome === "not_found") {
        if (mine !== session) return void toast({ text: not, tone: "fault" });
        setAsked({ e, of: outcome === "not_found" ? "not_found" : "change" });
        return void setOpen(true);
      }
      no = (a.ok ? syncSaid(syncErrorWords(str(out.error))) : plainWords(str((a as { reason?: unknown }).reason).replace(HUB_SAYS, ""), no)) || no;
    } catch {
      setBusy(null); // said below
    }
    if (mine !== session) return void toast({ text: not, tone: "fault" });
    refuse(no);
  };
  const words = () => {
    const a = asked();
    return { entryTitle: a ? entryTitle(a.e) : "", manager: a ? retakenFrom(a.e) : "" };
  };
  const gone = () => asked()?.of === "not_found";
  const Ask = () => (
    <Confirm
      open={open()}
      title={t(gone() ? "settings.vaultRetake.removeTitle" : "settings.vaultRetake.changeTitle", words())}
      lead={t(gone() ? "settings.vaultRetake.removeLead" : "settings.vaultRetake.changeLead", words())}
      ok={t(gone() ? "settings.vaultConflictSheet.removePill" : "settings.vaultRetake.syncAgain")}
      danger={gone()}
      busy={!!busy()}
      why={why()}
      onOk={() => void send(asked()!.e, asked()!.of)}
      onCancel={shut}
    />
  );
  return { start: (e) => void send(e), at: () => busy()?.name ?? "", Ask };
}
