// The vault's small shared parts (VC-3, VS-3R): the one read of what the vault holds (`secrets.list`, metadata alone,
// in memory, shared by every place that draws a card), and what a vault secret is shown by: a card's brand and last
// four, a synced one's state. Settings' Vault area and a `spend` part naming a card draw these.
// Never a sentence for a state; no status dot; no mid-dot.

import { Show, createEffect, createMemo, createRoot, createSignal, onCleanup, runWithOwner, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { BRAND_NAMES, SYNC_STATE_WORDS, SYNC_UNREAD_WORDS, authorshipOf, isVaultProvider, kindOf, sourcesOf, unreadBySource } from "@pill/sync";
import type { CardMeta, Row, SecretAuthor, SecretKind, SyncState, VaultEntry, VaultProvider, VaultSource } from "@pill/sync";
import { lineDown, link, status, useRow, useRowsLoaded } from "../sync";
import { hasFeature } from "../features";
import { Ic } from "../ui";
import { itemTitle } from "../secret-form/vaultWords";
import { lapseVault, onVaultShut, vaultRead, vaultShut } from "./vaultLock";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { syncSaid } from "./syncSaid";

/** A `secrets.list` entry as the hub wrote it, read: a name it may take, a known kind, safe metadata. */
export function entryOf(raw: unknown): VaultEntry | null {
  if (!raw || typeof raw !== "object") return null;
  const o = raw as Record<string, unknown>;
  const name = typeof o.name === "string" ? o.name : "";
  if (!name) return null;
  const kind = kindOf(o.kind);
  const meta = (o.meta && typeof o.meta === "object" ? o.meta : null) as VaultEntry["meta"];
  const policy = o.policy && typeof o.policy === "object" ? (o.policy as VaultEntry["policy"]) : null;
  return {
    name,
    kind,
    label: typeof o.label === "string" && o.label ? o.label : null,
    meta,
    policy,
    ...(typeof o.version === "number" ? { version: o.version } : {}),
    ...(o.hub_owned === true ? { hub_owned: true } : {}),
    ...(o.reachable === false ? { reachable: false } : {}),
    // A synced item's provenance (VS-1): metadata alone.
    ...(typeof o.source_id === "string" && o.source_id ? { source_id: o.source_id } : {}),
    ...(isVaultProvider(o.provider) ? { provider: o.provider } : {}),
    ...(typeof o.sync_state === "string" && Object.hasOwn(SYNC_STATE_WORDS, o.sync_state) ? { sync_state: o.sync_state as SyncState } : {}),
    ...(o.provenance_unread === true ? { provenance_unread: true } : {}),
    ...(o.read_only === true ? { read_only: true } : {}),
    ...(typeof o.synced_at === "number" && o.synced_at > 0 ? { synced_at: o.synced_at } : {}),
    ...(typeof o.external_updated_at === "number" && o.external_updated_at > 0 ? { external_updated_at: o.external_updated_at } : {}),
    ...(o.upstream_deleted === true || o.sync_state === "tombstoned" ? { upstream_deleted: true } : {}),
    // Who made it, who reaches it, how many earlier versions it has (AVW-1): metadata alone.
    ...authorshipOf(o),
  };
}

/**
 * The time, moved on every `every` ms (30 s by default) while the component lives, so a relative time (`12m ago`)
 * stays true on a page left open. Its timer goes with its owner.
 */
export function useNow(every = 30_000): () => number {
  const [now, setNow] = createSignal(Date.now());
  const t = setInterval(() => setNow(Date.now()), every);
  onCleanup(() => clearInterval(t));
  return now;
}

/**
 * Whether the hub says password manager sync is on for this app (`feat:vault_sync_ui` in its welcome's features): off for
 * a hub that is older, or has not turned it on. The hub's word alone: nothing in the address or on the device turns it
 * on. Off, no source is drawn and none of `vault.source_*`, `vault.conflict_resolve` or `vault.item_retake` can be sent;
 * what the vault held before it (cards, secrets, one-time codes) stays as it was.
 */
export const vaultSyncEnabled = (): boolean => hasFeature("vault_sync_ui");
/** Whether the hub syncs no source of `p`, as it says itself (`withheld`): Apple Passwords never, Dashlane until its feature. */
export const providerHidden = (p: VaultProvider): boolean => p === "apple_passwords" || (p === "dashlane" && !hasFeature("vault_sync_dashlane"));
/**
 * Whether the hub says agents may keep secrets of their own (`feat:agent_vault_writes`): off, nothing here says who made
 * an entry, and neither its earlier versions nor whose it is are asked for or changed.
 */
export const agentWritesOn = (): boolean => hasFeature("agent_vault_writes");
/** Whether the hub says a login kept to no sites is used anywhere (`feat:vault_login_anywhere`): off, on its own websites alone. */
export const loginAnywhereOn = (): boolean => hasFeature("vault_login_anywhere");
/** Whether an agent made `e`, on a hub that says so. */
export const agentMade = (e: Pick<VaultEntry, "origin">): boolean => agentWritesOn() && e.origin === "agent";
/** The hub has welcomed this app, so what it can do is known: before that, off is not yet an answer. */
export const vaultSyncKnown = (): boolean => status()?.features !== undefined;

/** The workspace row's password manager sources (VS-3), read; none while the hub has the feature off, or the vault is shut. */
export const vaultSourcesOf = (workspace: Record<string, unknown> | null | undefined): VaultSource[] => (vaultSyncEnabled() && !vaultShut() ? sourcesOf(workspace?.vault_sources) : []);

/**
 * Whether the workspace row is in, as of the hub's last word: before that a source not in it is not known to be gone, nor
 * a vault with none known to have none.
 */
export const useSourcesIn = (): (() => boolean) => useRowsLoaded("workspace", () => ({ kind: "workspace" })).loaded;

/**
 * Whether a command sent now goes out now. With the line down the app would hold it, a secret with it, and send it later
 * unasked. One that went out and was not yet answered as the line dropped is sent again on the next (`engine.ts`).
 */
export const lineUp = (): boolean => untrack(() => status()?.line === "open");
/** Said in place of sending with the line down: what was typed is still there. */
export const noLine = (): string => t("settingsInline.vaultParts.noLine");

/** The line has been down a moment (never said in the blink of a first load, or of one that comes straight back). */
const AWAY_MS = 1200;
export function useLineAway(): () => boolean {
  const [away, setAway] = createSignal(false, { ownedWrite: true });
  let t: ReturnType<typeof setTimeout> | undefined;
  // Its own memo: the status says other things all the time, and none of them starts the wait over.
  const open = createMemo(() => status()?.line === "open");
  createEffect(open, (up) => {
    clearTimeout(t);
    if (up) setAway(false);
    else t = setTimeout(() => setAway(true), AWAY_MS);
  });
  onCleanup(() => clearTimeout(t));
  return away;
}
/** In place of what cannot be read with the line down: said calmly, as nothing is wrong with the vault. */
export function HubAway(): JSX.Element {
  return (
    <div class="vt-none" data-vault="away" role="status">
      <p class="vt-none-n">{t("settingsInline.vaultSources.cantReachHub")}</p>
      <p>{t("settingsInline.vaultParts.vaultShowsHereOnceBack")}</p>
    </div>
  );
}

/** The entries of a `secrets.list` answer, the hub's own left out. */
export function entriesOf(answer: unknown): VaultEntry[] {
  const list = (answer as { secrets?: unknown } | null)?.secrets;
  return (Array.isArray(list) ? list : []).map(entryOf).filter((e): e is VaultEntry => !!e && !e.hub_owned);
}

const [entries, setEntries] = createSignal<VaultEntry[] | null>(null, { ownedWrite: true });
const [fault, setFault] = createSignal(false, { ownedWrite: true });
/** What a read of the vault came to: `ok` when the hub said what the vault holds, and only then is an entry not in `entries` gone from it. */
export interface VaultRead {
  ok: boolean;
  /** What it holds; where the read was refused, or its line dropped, what was read before; none while it is locked. */
  entries: VaultEntry[];
}
let reading: Promise<VaultRead> | null = null;

/**
 * What the vault holds, as last read (null until a read is in), shared by every place that draws it. Null too while a
 * Vault password has it shut on this screen, whatever was read before.
 */
export const vaultEntries = (): VaultEntry[] | null => (vaultShut() ? null : entries());
onVaultShut(() => {
  reading = null;
  setEntries(null);
  setFault(false);
});
/** The hub refused the last read of the vault: what was read before stays, and nothing is said empty. */
export const vaultFault = fault;

const NONE_UNREAD: ReadonlyMap<string, number> = new Map();
/**
 * How many logins the hub could not read may be of each of `sources`, as the list tells (`unreadBySource`): null while its
 * read is on its way, none once that was refused, or its line has been down a moment (`away`): what is known by then is all
 * there is to say. Once said, it stands till the list is in, never taken back for a blank as the line returns.
 */
export function useUnreadBySource(sources: () => readonly VaultSource[], away: () => boolean): () => ReadonlyMap<string, number> | null {
  return createMemo((was?: ReadonlyMap<string, number> | null) => ((all) => (all ? unreadBySource(all, sources()) : vaultFault() || away() || was ? NONE_UNREAD : null))(vaultEntries()));
}

/** The read itself; an app whose engine is not up yet has no line, as one whose line is down. */
async function asked(passive: boolean): Promise<{ shut: boolean; answer: unknown }> {
  return vaultRead({ passive });
}

/**
 * Asks once more on every line opened, while a read is owed: a page opened straight at the vault reads before the line
 * is up. Started by the first such read; it lives as long as the app, as the entries do.
 */
let owed = false;
let listening = false;
function askOnNextLine() {
  owed = true;
  if (listening) return;
  listening = true;
  runWithOwner(null, () => createRoot(() => createEffect(link, () => void (owed && refreshVault(true, { passive: true })))));
}

/**
 * Reads the vault again (a read in flight is joined unless `force`). Metadata only: the hub never lists a value. One
 * the line dropped is no refusal: nothing is said wrong, and it is asked again the moment a line opens. Shut by a Vault
 * password, there is nothing to read. `passive`: the app's own doing, not its owner's, which never keeps the vault open.
 * Whoever acts on what is not there asks its answer (`ok`), never `vaultShut` or `vaultFault`: they say it a moment later.
 */
export function refreshVault(force = false, opts: { passive?: boolean } = {}): Promise<VaultRead> {
  if (untrack(vaultShut)) return lapseVault(), Promise.resolve({ ok: false, entries: [] });
  if (reading && !force) return reading;
  const before = untrack(link);
  const now = asked(!!opts.passive).then(
    (got) => ({ ok: true as const, shut: got.shut, list: got.shut ? [] : entriesOf(got.answer) }),
    (e) => ({ ok: false as const, down: lineDown(e), list: untrack(entries) ?? [] }),
  );
  const out = now.then((r): VaultRead => ({ ok: r.ok && !r.shut, entries: r.list }));
  reading = out;
  void now.then((r) => {
    if (reading !== out) return;
    reading = null;
    if (r.ok) {
      owed = false;
      setFault(false);
      setEntries(r.shut ? null : r.list);
    } else if (!r.down) {
      owed = false;
      setFault(true);
    } else {
      // A line that opened while this was out will not be said again: asked at once.
      if (untrack(link) !== before) return void refreshVault(true, { passive: true });
      askOnNextLine();
    }
  });
  return out;
}

/** One entry by name, reading the vault once if nothing is read yet: for what an ask draws, which nobody did to the vault. */
export function vaultEntry(name: string): VaultEntry | null {
  const all = vaultEntries();
  if (all === null) void refreshVault(false, { passive: true });
  return all?.find((e) => e.name === name) ?? null;
}

/** Whether the member signed in may add to the vault: the owner alone, as the hub holds it (`vault_owner_only`). */
export function useVaultOwner(): () => boolean {
  const me = useRow("member", () => status()?.member ?? null);
  return () => me()?.role === "owner";
}

/**
 * An entry's kind by its name, for a chip that carries the name alone (a draft given back, a message): null until the
 * vault is read (once, when nothing has read it yet), while a Vault password has it shut, and for a name it no longer
 * holds. Its read is the app's own, never one that keeps the vault open.
 */
export function useVaultKind(name: () => string | null): () => SecretKind | null {
  createEffect(name, (n) => {
    if (n && untrack(vaultEntries) === null && !untrack(fault)) void refreshVault(false, { passive: true });
  });
  return () => {
    const n = name();
    return n ? (vaultEntries()?.find((e) => e.name === n)?.kind ?? null) : null;
  };
}

export { KIND_ICON, KindChip } from "../asks/SecretKindChip";

/** A card as a chip: its brand and last four (`Visa 4242`), never more of its number. */
export function CardChip(props: { meta: CardMeta | null; name?: string }): JSX.Element {
  return (
    <span class="u-chip vt-card" data-brand={props.meta?.brand ?? "card"}>
      <Ic i="i-card" class="u-ic" />
      <Show when={props.meta} fallback={<code>{props.name ?? t("settingsInline.vaultList.card")}</code>}>
        {(m) => (
          <>
            <span class="vt-brand">{BRAND_NAMES[m().brand]}</span>
            <span class="vt-last4 num">{m().last4}</span>
          </>
        )}
      </Show>
    </span>
  );
}

/** One fact of an entry on the list's three edges: its name, its value, and what a press does with that value at the end. */
export function Fact(props: { name: string; end?: JSX.Element; /** Its value may stand in two lines: its name keeps to the first. */ tall?: boolean; children: JSX.Element }): JSX.Element {
  return (
    <div class={props.tall ? "vt-fact-tall" : undefined}>
      <dt>{props.name}</dt>
      <dd class="vt-fact-v">{props.children}</dd>
      <Show when={props.end}>{(end) => <dd class="vt-fact-e">{end()}</dd>}</Show>
    </div>
  );
}

/** Who made or wrote a secret, as a chip: `Agent` or `Owner`. `of`: whose agent, in the chip with it (`Agent Cobalt`). */
export function AuthorChip(props: { by: SecretAuthor; of?: string }): JSX.Element {
  return (
    <span class="u-chip vt-author" data-by={props.by}>
      {props.by === "agent" ? t("settingsInline.vaultParts.agent") : t("settingsInline.vaultParts.owner")}
      <Show when={props.of}>
        {" "}
        <span class="vt-author-m">{props.of}</span>
      </Show>
    </span>
  );
}
/** Whose agents made an entry: its project by name, or Home. */
export function makerOf(e: Pick<VaultEntry, "created_by_project">, projects: readonly Row[]): string {
  if (!e.created_by_project) return t("settingsInline.vaultAccess.home");
  const name = projects.find((p) => p.id === e.created_by_project)?.name;
  return typeof name === "string" && name ? name : t("settingsInline.places.removedProject");
}

/** What an entry is called, where this screen has the vault open and read; "" where it has not. */
export const vaultLabel = (name: string): string => (vaultEntries() ?? []).find((e) => e.name === name)?.label || "";

/**
 * An item an ask names, as it is to be drawn there (`VaultItem`): as the vault has it, where this screen has it open;
 * shut, or gone from it, its name as a title, of the kind the hub stamped, else what its use says it is. Never read of a
 * vault that is shut.
 */
export function namedEntry(name: string, kind: SecretKind, label = ""): VaultEntry {
  const known = vaultShut() ? null : vaultEntry(name);
  if (known) return known;
  const title = label || itemTitle(name);
  return { name, kind, ...(title !== name ? { label: title } : {}) };
}

type Standing = Pick<VaultEntry, "sync_state" | "provenance_unread">;
/** A synced item's state when it is not synced and well, in words: "" for one with nothing to say. */
export const syncStateWords = (e: Standing): string => (e.provenance_unread ? syncSaid(SYNC_UNREAD_WORDS) : e.sync_state ? syncSaid(SYNC_STATE_WORDS[e.sync_state]) : "");
/** Whether a synced item's state is wrong, or not known, and not only on its way. */
export const syncStateBad = (e: Standing): boolean => e.provenance_unread === true || e.sync_state === "conflict" || e.sync_state === "failed";
