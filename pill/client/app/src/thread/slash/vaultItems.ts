// What the composer's `/vault` picker offers of what the vault holds.

import type { VaultEntry } from "@pill/sync";
import "../../i18n/catalogs/en/thread";

/**
 * The entries a message may name. One gone from the password manager it was synced from is left out, and so is one whose sync
 * the hub could not read: it tells no thread of either (`secrets.list`), so an agent could never ask for it.
 */
export const attachable = (entries: readonly VaultEntry[] | null): VaultEntry[] => (entries ?? []).filter((e) => e.upstream_deleted !== true && e.provenance_unread !== true);

/** Said where the picker has nothing to show: words that find nothing, a vault with nothing in it, or one whose logins can't be read. */
export const noneSaid = (entries: readonly VaultEntry[] | null, query: string): "thread.box.noMatch" | "thread.slash.vaultFault" | "thread.slash.vaultEmpty" =>
  query.trim() ? "thread.box.noMatch" : (entries ?? []).some((e) => e.provenance_unread) ? "thread.slash.vaultFault" : "thread.slash.vaultEmpty";
