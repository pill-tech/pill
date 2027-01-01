// Why the vault kept what it had instead of what was just typed (Settings, Vault: Edit login, Replace, Add), in words.

import { PROVIDER_INFO } from "@pill/sync";
import type { SecretKind, VaultEntry } from "@pill/sync";
import { plainWords } from "../shell/refusals";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

/**
 * What is kept does not read as its kind (`KEPT_UNREAD`, crates/hub/src/vault.rs): no other try reads it. Never the
 * hub's other words for one not read: a store it could not read just now takes the same save again, and nothing is to be
 * deleted for it.
 */
const KEPT_UNREAD = /\bthe kept secret could not be read\b/i;

/**
 * What a refused `secret.save` is told as, `entry` being the one it would have changed. One that cannot be read is
 * deleted and added again; but a synced login deleted here goes from its manager too, where it still reads: it is changed
 * there, and the next sync brings it in whole. So is one whose manager is not told, or is none this app knows.
 */
export function saveRefused(reason: string, entry?: Pick<VaultEntry, "source_id" | "provider"> | null): string {
  if (KEPT_UNREAD.test(reason)) {
    if (!entry?.source_id) return t("settings.vaultEntry.keptUnread");
    const manager = entry.provider ? PROVIDER_INFO[entry.provider]?.name : undefined;
    return t("settings.vaultEntry.keptUnreadSynced", { name: manager ?? t("settings.vaultEntry.passwordManager") });
  }
  const no = t("settingsInline.settings.notSaved");
  return plainWords(reason, no) || no;
}

/**
 * What goes as a new entry of `kind` takes the name of `kept`. Of its own kind, what the form never shows stays (the
 * hub's `SecretSave.replace`): a login's notes and code key, a card's billing details and notes. `keepsEarlier`: the hub
 * keeps the version written over, whatever its kind, so none of it goes.
 */
export function replaceLead(kind: SecretKind, kept?: Pick<VaultEntry, "kind"> | null, keepsEarlier = false): string {
  if (keepsEarlier) return t("settings.vaultAdd.valueKeptUnderNameMoves");
  if (kept?.kind === kind && kind === "password") return t("settings.vaultAdd.loginKeptUnderNameGoes");
  if (kept?.kind === kind && kind === "card") return t("settings.vaultAdd.cardKeptUnderNameGoes");
  return t("settings.vaultAdd.valueKeptUnderNameGoes");
}
