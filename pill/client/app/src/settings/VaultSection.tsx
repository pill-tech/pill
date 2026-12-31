// Settings, Vault (VC-3; wiki `security/native-vault-cards-and-secret-forms` 2 and 3.2; password manager sync, wiki
// `security/vault-password-manager-sync`; redrawn in VS-3R): what the hub's vault holds, as metadata alone
// (`secrets.list`), who may use it, and the password managers it syncs from. Each page has its own file:
//
// - `#/settings/vault`: the table and its tabs (VaultList.tsx), Add (VaultAdd.tsx), and Add source (VaultSourceWizard.tsx);
// - `#/settings/vault/<name>`: one entry (VaultEntry.tsx), in a panel beside the table, and on a phone a page of its own;
//   who may use it (VaultAccess.tsx), its conflict (VaultConflictSheet.tsx);
// - `#/settings/vault/sources/<id>`: one password manager (VaultSources.tsx); `#/settings/vault/sources` is the list, on
//   its Sources.
//
// Password manager sync is drawn only for a hub that says it is on (`vaultSyncEnabled`): for any other the vault is its
// cards, secrets and one-time codes, and a source's address is the list.
//
// With a Vault password on (VP-2, `vaultLock.ts`) every page of it is the gate until this screen is unlocked
// (VaultLockParts.tsx).
//
// Every change is the owner's: the hub refuses anyone else, and says so. No value is ever read back or shown.

import { Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { KIND_NAMES, entryTitle } from "@pill/sync";
import type { Row, VaultEntry } from "@pill/sync";
import { useModel } from "../model";
import { phone } from "../route";
import { hasFeature } from "../features";
import type { AreaDef, GoTo } from "./Settings";
import { HubAway, refreshVault, useLineAway, vaultEntries, vaultSourcesOf, vaultSyncEnabled, vaultSyncKnown } from "./vaultParts";
import { vaultPasswordOffered, vaultShut } from "./vaultLock";
import { VaultGate, VaultLockBtn, VaultLockSheets } from "./VaultLockParts";
import type { LockSheet } from "./VaultLockParts";
import { showSources } from "./vaultPlace";
import { VaultList } from "./VaultList";
import { VaultEntryPage } from "./VaultEntry";
import { VaultSourcePage } from "./VaultSources";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { syncSaid } from "./syncSaid";

export { ProjectCards } from "./VaultAccess";

const cards = (all: VaultEntry[]) => all.filter((e) => e.kind === "card");

export function VaultArea(props: { path: string[]; go: GoTo }): JSX.Element {
  const m = useModel();
  // `sources/<id>` is a source's page; any other name a secret's (a synced one's name holds a `/` of its own, but is one
  // part of the path: each part is its own address segment).
  const ofSources = () => props.path[0] === "sources";
  const sourceId = () => (ofSources() && vaultSyncEnabled() ? (props.path[1] ?? "") : "");
  const secret = () => (ofSources() ? "" : (props.path[0] ?? ""));
  // A source's own address before the hub has said what it can do: neither its page nor the list, yet.
  const unsaid = () => ofSources() && !!props.path[1] && !vaultSyncKnown();
  const away = useLineAway();
  // `sources` alone is the list on that tab, at the list's own address (Back from it is Settings, never the list again).
  createEffect(
    () => ofSources() && !props.path[1],
    (list) => {
      if (!list) return;
      showSources();
      props.go("vault", [], { replace: true });
    },
  );
  // A source that synced while the page is open brought or changed entries: they are read again, by what its row says.
  const pulled = createMemo(() =>
    vaultSourcesOf(m.workspace())
      .map((s) => [s.id, s.status.last_pull_at ?? 0, s.status.last_push_at ?? 0, s.status.item_count, s.status.conflict_count, s.status.pending_writebacks, s.status.unread].join(":"))
      .join("|"),
  );
  const [lockSheet, setLockSheet] = createSignal<LockSheet>("", { ownedWrite: true });
  let first = true;
  createEffect(pulled, () => {
    if (first) return void (first = false);
    void refreshVault(true, { passive: true });
  });
  return (
    <div class={{ "vt-area": true, "vt-phone": phone() }}>
      <Show when={!vaultShut()} fallback={<VaultGate />}>
        <Show
          when={sourceId() || (phone() && secret())}
          fallback={
            <Show when={!unsaid()} fallback={<Show when={away()}>{<HubAway />}</Show>}>
              {<VaultList go={props.go} open={secret() || undefined} tools={<Show when={vaultPasswordOffered()}>{<VaultLockBtn onSheet={setLockSheet} />}</Show>} />}
            </Show>
          }
        >
          <Show when={sourceId()} keyed fallback={<Show when={secret()} keyed>{(name) => <VaultEntryPage name={name} go={props.go} />}</Show>}>
            {(id) => <VaultSourcePage id={id} go={props.go} />}
          </Show>
        </Show>
      </Show>
      {/* Over the gate, never in what it shuts: the recovery key is told once. */}
      <Show when={vaultPasswordOffered()}>
        <VaultLockSheets sheet={lockSheet()} onClose={() => setLockSheet("")} />
      </Show>
    </div>
  );
}

/** An entry open beside the table is no page of its own: the page keeps its name, and has no Back but the panel's Close. */
const beside = (path: string[]): boolean => !phone() && !!path[0] && path[0] !== "sources";

export function vaultTitle(path: string[]): string {
  const name = path[0];
  // Shut, the page says nothing of what it is a page of.
  if (!name || vaultShut() || beside(path)) return t("settingsInline.detail.vault");
  if (name === "sources" && (!path[1] || (vaultSyncKnown() && !vaultSyncEnabled()))) return t("settingsInline.detail.vault");
  if (name === "sources" && path[1]) {
    // Read where the model is in reach (the Settings page's title); elsewhere the page's own name.
    let ws: Row | undefined;
    try {
      ws = useModel().workspace();
    } catch {
      ws = undefined;
    }
    return vaultSourcesOf(ws).find((s) => s.id === path[1])?.label ?? t("settingsInline.harnesses.source");
  }
  const e = (vaultEntries() ?? []).find((x) => x.name === name);
  return e ? entryTitle(e) : name;
}

export const vaultArea: AreaDef = {
  Area: (p) => <VaultArea path={p.path} go={p.go} />,
  title: vaultTitle,
  // Every page of it starts on the page's own start edge, under its title: the table as wide as the pane, one thing's page 720.
  wide: () => true,
  // A source's page goes back to the list, never to a page of its own (`sources`).
  up: (path) => (path[0] === "sources" ? [] : path.slice(0, -1)),
  within: beside,
  // Its pages say themselves what is not there: a title here is the owner's own words for an item, "Not found" among them.
  found: () => true,
  index: () => [
    { words: "cards credit card vault payment", name: "Cards", path: [] },
    { words: "secrets passwords logins api keys one-time codes totp vault", name: "Passwords", path: [] },
    ...(vaultSyncEnabled() ? [{ words: "password manager sources sync 1password bitwarden keepassxc proton keeper" + (hasFeature("vault_sync_dashlane") ? " dashlane" : ""), name: "Password managers", path: ["sources"] }] : []),
    ...(vaultEntries() ?? []).map((e) => ({ words: `${e.name} ${e.label ?? ""} ${KIND_NAMES[e.kind]} ${syncSaid(KIND_NAMES[e.kind])}`, name: entryTitle(e), path: [e.name] })),
  ],
  says: () => {
    const all = vaultEntries();
    if (!all) return "";
    const c = cards(all).length;
    const s = all.length - c;
    return t(c === 1 ? (s === 1 ? "settings.vaultSection.cardsSecrets.oneOne" : "settings.vaultSection.cardsSecrets.oneMany") : (s === 1 ? "settings.vaultSection.cardsSecrets.manyOne" : "settings.vaultSection.cardsSecrets.manyMany"), { c, s });
  },
};
