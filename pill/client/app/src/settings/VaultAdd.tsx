// Adding one entry to the vault by hand (VC-3, VS-3R): its name, then the fields of its kind (`TypedSecretFields`: a
// card's, a password's, a one-time code's key, an API key), sealed and sent once (`secret.save`). The word an agent asks
// for it by is made from the name and shown under it; it is changed only by who wants to. The value typed is kept in its
// own field until the hub answers, then emptied; closing the sheet empties it too, at any time: an answer that comes
// after belongs to the sheet that closed, never to one opened since. A name kept already is never written over unasked.
//
// Settings opens it for one kind. Opened from anywhere else (`openVaultAdd`: the ⌘K palette, the composer's `/vault`),
// it stands over the screen shown and its kind is picked in it; from a composer, what was saved goes in there as a
// chip: its name, what it is called and its kind, and nothing of what it holds.

import { Show, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { buildPayload, nameFromLabel, payloadText, secretNameOk } from "@pill/sync";
import type { SecretKind } from "@pill/sync";
import { Ic, str } from "../ui";
import { Confirm, Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { Seg } from "../kit/Field";
import { toast } from "../kit/Toast";
import { TypedSecretFields } from "../secret-form/TypedSecretFields";
import type { TypedSecretHandle } from "../secret-form/TypedSecretFields";
import { vaultChip } from "../thread/composerModel";
import { agentMade, noLine, lineUp, refreshVault, vaultEntries } from "./vaultParts";
import { vaultSend } from "./vaultLock";
import { replaceLead, saveRefused } from "./vaultRefusal";
import { FieldWhy } from "./vaultForm";
import { asked, setAsked } from "./vaultAddState";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

const TITLES: Readonly<Partial<Record<SecretKind, { add: string; like: string }>>> = {
  password: { get add() { return t("settings.vaultList.addPassword"); }, like: "GitHub" },
  card: { get add() { return t("settings.vaultList.addCard"); }, get like() { return t("settings.vaultAdd.travelCard"); } },
  api_key: { get add() { return t("settings.vaultList.addApiKey"); }, get like() { return t("settings.vaultAdd.stripeApiKey"); } },
  totp: { get add() { return t("settings.vaultAdd.addOneTimeCode"); }, like: "AWS root" },
};

/** The kinds picked between, where the sheet was opened for none. */
const KINDS: ReadonlyArray<{ value: SecretKind; name: string }> = [
  { value: "password", get name() { return t("settings.vaultList.password"); } },
  { value: "card", get name() { return t("settingsInline.vaultList.card"); } },
  { value: "api_key", get name() { return t("settings.sandboxes.apiKey"); } },
  { value: "totp", get name() { return t("settings.vaultList.oneTimeCode"); } },
];

/** An entry just saved, by what names it alone. */
export interface SavedEntry {
  name: string;
  label: string;
  kind: SecretKind;
}

export interface AddSheetProps {
  /** Open while it is given: the kind added, or (`pick`) the one it opens on. */
  kind: SecretKind | null;
  /** The kind is picked in the sheet. */
  pick?: boolean;
  /** What is saved goes into the composer it was opened from: said by its title. */
  attaches?: boolean;
  /** The hub took it, the sheet still open: told before `onClose`. */
  onSaved?: (saved: SavedEntry) => void;
  onClose: () => void;
}

/** The sheet that adds one entry of `kind`, open while it is given. */
export function AddSheet(props: AddSheetProps): JSX.Element {
  const [label, setLabel] = createSignal("");
  const [name, setName] = createSignal("");
  const [named, setNamed] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const [labelWhy, setLabelWhy] = createSignal("");
  const [nameWhy, setNameWhy] = createSignal("");
  // What agents ask for it by is made from its name; the field to change it shows when asked for, or when it is wrong.
  const [naming, setNaming] = createSignal(false);
  // A name kept already, asked about before anything is sent: Replace it (`replace: true`), or keep it and rename.
  const [replacing, setReplacing] = createSignal("");
  /** The entry kept under `n`, as the vault was last read. */
  const keptAs = (n: string) => vaultEntries()?.find((e) => e.name === n);
  /** Whether the version kept under `n` stays as an earlier one: one an agent made, never a synced one. */
  const keepsEarlier = (n: string) => {
    const e = keptAs(n);
    return !!e && agentMade(e) && !e.source_id;
  };
  let fields: TypedSecretHandle | undefined;
  // The kind picked in the sheet (`pick`), until it closes.
  const [picked, setPicked] = createSignal<SecretKind | null>(null);
  const kindNow = (): SecretKind => (props.pick ? picked() : null) ?? props.kind ?? "password";
  const title = () => (props.pick ? t("settings.vaultList.addVault") : (TITLES[kindNow()]?.add ?? t("settings.vaultAdd.addSecret")));
  /** Another kind picked: its own fields, empty. What was typed in the last one's is emptied, never carried over. */
  const pickKind = (k: SecretKind) => {
    if (busy()) return;
    fields?.wipe();
    setWhy("");
    setPicked(k);
  };
  const nameNow = () => (named() ? name() : nameFromLabel(label()));
  const reset = () => {
    fields?.wipe();
    setLabel("");
    setName("");
    setNamed(false);
    setWhy("");
    setNameWhy("");
    setLabelWhy("");
    setReplacing("");
    setNaming(false);
    setBusy(false);
    setPicked(null);
  };
  // Which opening of the sheet an answer belongs to.
  let session = 0;
  const close = () => {
    session++;
    reset();
    props.onClose();
  };
  onCleanup(() => (session++, fields?.wipe()));
  const save = async (replace = false) => {
    if (busy()) return;
    setWhy("");
    setNameWhy("");
    setLabelWhy("");
    const n = nameNow().trim();
    const kind = kindNow();
    const built = buildPayload(kind, fields?.read() ?? {});
    if (!label().trim() && !n) setLabelWhy(t("settings.vaultSources.required"));
    else if (!secretNameOk(n)) (setNaming(true), setNameWhy(n ? t("settings.vaultAdd.lettersDigitsOnly") : t("settings.vaultSources.required")));
    if (!built.ok) {
      fields?.show(built.problems);
      return;
    }
    if (!secretNameOk(n)) return;
    // A name kept already is never written over unasked: the fields stay as typed while the member decides.
    if (!replace && keptAs(n)) {
      setReplacing(n);
      return;
    }
    setReplacing("");
    // `secret.save` is never kept in the device's outbox (`disk.ts` ALWAYS_SECRET): sent from memory, once. The fields
    // keep the value only until the hub answers: emptied when it is kept or refused, kept for a name taken meanwhile.
    // With the line down nothing is sent, now or later: what was typed stays.
    if (!lineUp()) return void setWhy(noLine());
    const value = payloadText(built.payload);
    const mine = session;
    const called = label().trim() || n;
    setBusy(true);
    try {
      const a = await vaultSend("secret.save", { name: n, kind, ...(label().trim() ? { label: label().trim() } : {}), value, ...(replace ? { replace: true } : {}) }).answer;
      if (a.ok) {
        void refreshVault(true);
        // Closed while it was out: kept all the same, so it is said.
        if (mine !== session) return void toast({ text: props.onSaved ? t("settings.vaultAdd.savedVault", { called }) : t("settings.vaultAdd.saved", { called }) });
        props.onSaved?.({ name: n, label: called, kind });
        close();
        return;
      }
      if (mine !== session) return;
      setBusy(false);
      const reason = str((a as { reason?: unknown }).reason);
      const rejected = str(((a as { rejected?: { why?: unknown } }).rejected ?? {}).why);
      if (/secret_exists/.test(`${reason} ${rejected}`)) {
        // Taken since the list was read: asked, with what was typed still in place.
        void refreshVault(true);
        setReplacing(n);
        return;
      }
      fields?.wipe();
      // The hub's refusal in plain words; a refusal typing again cannot change (not the owner's) says no more.
      setWhy(saveRefused(reason, keptAs(n)));
    } catch {
      if (mine !== session) return;
      setBusy(false);
      fields?.wipe();
      setWhy(t("settings.vaultEntry.notSentEnterAgain"));
    }
  };
  return (
    <Sheet
      open={!!props.kind}
      title={
        <Show when={props.attaches} fallback={title()}>
          <span class="vt-add-h">
            <span>{title()}</span>
            <span class="u-chip vt-att">
              <Ic i="i-clip" class="u-ic" />
              {t("settings.vaultAdd.attachesComposer")}
            </span>
          </span>
        </Show>
      }
      onClose={close}
      class="vt-add"
      initialFocus=".vt-add .vf-in"
      foot={
        <>
          <Btn onClick={close}>{t("settingsInline.form.cancel")}</Btn>
          <Btn kind="pri" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={() => void save()}>
            {busy() ? t("settingsInline.sandboxes.saving") : t("settingsInline.settings.save")}
          </Btn>
        </>
      }
    >
      <form
        class="vt-add-f"
        novalidate
        autocomplete={kindNow() === "card" ? "on" : "off"}
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Show when={props.pick}>
          <Seg label={t("settings.places.kind")} class="vt-seg vt-kinds" value={kindNow()} options={KINDS} onChange={pickKind} disabled={busy()} />
        </Show>
        <div class="u-field vf-f" data-state={labelWhy() ? "error" : undefined}>
          <label for="vt-label">{t("settingsInline.devices.name")}</label>
          <div class="vf-box">
            <input id="vt-label" class="u-input vf-in" data-u-plain="" value={label()} maxlength={80} autocomplete="off" placeholder={TITLES[kindNow()]?.like ?? t("settingsInline.devices.name")} readonly={busy()} aria-invalid={labelWhy() ? "true" : undefined} aria-describedby="vt-label-h" onInput={(e) => (setLabel(e.currentTarget.value), setLabelWhy(""))} />
          </div>
          <FieldWhy id="vt-label-h" why={labelWhy()} />
        </div>
        <Show
          when={naming()}
          fallback={
            <Show when={nameNow()}>
              <p class="vt-ref">
                <span>{t("settings.vaultList.agentsAsk")}</span>
                <code>{nameNow()}</code>
                <Btn class="vt-ref-b" onClick={() => (setNaming(true), requestAnimationFrame(() => document.getElementById("vt-name")?.focus()))}>
                  {t("settings.settings.change")}
                </Btn>
              </p>
            </Show>
          }
        >
          <div class="u-field vf-f" data-state={nameWhy() ? "error" : undefined}>
            <label for="vt-name">{t("settings.vaultList.agentsAsk")}</label>
            <div class="vf-box">
              <input
                id="vt-name"
                class="u-input mono vf-in"
                data-u-plain=""
                value={nameNow()}
                maxlength={128}
                autocomplete="off"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                placeholder="TRAVEL_CARD"
                readonly={busy()}
                aria-invalid={nameWhy() ? "true" : undefined}
                aria-describedby="vt-name-h"
                onInput={(e) => (setNamed(true), setName(e.currentTarget.value), setNameWhy(""))}
              />
            </div>
            <FieldWhy id="vt-name-h" why={nameWhy()} />
          </div>
        </Show>
        <Show when={props.kind ? kindNow() : null} keyed>
          {(k) => <TypedSecretFields kind={k} id="vt-add" busy={busy()} handleRef={(h) => (fields = h)} onEnter={() => void save()} />}
        </Show>
        <p class="u-note fault" role="alert" hidden={!why()}>
          <Ic i="i-fault" class="u-ic" />
          <span>{why()}</span>
        </p>
      </form>
      <Confirm
        open={!!replacing()}
        title={t("settings.vaultAdd.replace", { replacing: replacing() })}
        lead={replaceLead(kindNow(), keptAs(replacing()), keepsEarlier(replacing()))}
        ok={t("settings.desktopIntegrationSection.replace")}
        safe={t("settings.vaultAdd.keep")}
        danger
        busy={busy()}
        onOk={() => void save(true)}
        onCancel={() => {
          setReplacing("");
          setNaming(true);
          requestAnimationFrame(() => document.getElementById("vt-name")?.focus());
        }}
      />
    </Sheet>
  );
}

// ---- Opened from anywhere (the ⌘K palette, the composer's /vault) ----

/** The one sheet `openVaultAdd` opens, mounted by the app's frame. */
export function VaultAddHost(): JSX.Element {
  return (
    <AddSheet
      kind={asked() ? "password" : null}
      pick
      attaches={!!asked()?.hold}
      onSaved={(e) => {
        // The chip in the words says it went in there; the toast, what was kept.
        untrack(asked)?.hold?.attach(vaultChip(e.name, e.label, e.kind));
        toast(t("settings.vaultAdd.savedVault2", { label: e.label }));
      }}
      onClose={() => {
        const hold = untrack(asked)?.hold;
        setAsked(null);
        // The words, the caret where it was or after the chip.
        hold?.focus();
      }}
    />
  );
}
