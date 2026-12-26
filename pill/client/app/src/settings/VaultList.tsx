// The vault's first page (VS-3R): find it, or add to it. One line holds the search and Add; one row of tabs under it
// (All, Passwords, Cards, Keys, then Sources, the password managers it syncs from) in Integrations' own shape; then
// one ledger whose facts stand in columns, so a name, whose it is, where it is used and where it came from each read
// straight down. On a phone each row is its mark, its name and one line.
//
// - What needs the owner (a sign-in refused, a conflict) is one quiet strip over the ledger with the press that fixes
//   it, never a chip on every row. With no password manager connected the same place offers to connect one.
// - What is typed puts the tabs and the source picked away and finds across everything; emptying it brings them back as
//   they were.
// - The tab, the search and the source picked outlive the page: Back finds the list as it was left.
// - 500 entries and more stay instant: one index, a page of 100 at a time.
// - On a hub whose agents keep secrets (`agentWritesOn`, AVW-2) the source of each says so: `Agent` and whose, a
//   manager, or `Manual`; and those agents made are one press away in the same menu as a source's.
// - For a hub with password manager sync off (`vaultSyncEnabled`) there is no Sources tab, column or strip, nothing to
//   connect, and no state of a sync beside an entry.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import {
  HEALTH_WORDS, PROVIDER_INFO, VAULT_PAGE, byTitle, entryFacts, entryInFilter, entryInTab, entryLine, entryTitle, filterEntries, lastSyncWords, searchIndex, sourceHealth, sourceNeeds,
} from "@pill/sync";
import type { SecretKind, SourceNeed, VaultEntry, VaultFilter, VaultSource, VaultTab } from "@pill/sync";
import { useModel } from "../model";
import { phone } from "../route";
import { Ic } from "../ui";
import { Btn } from "../kit/Button";
import { Menu } from "../kit/Menu";
import { Search } from "../kit/Search";
import { watchStripBoxes } from "../kit/stripBoxes";
import { LActs, LPage, LRow, LRows } from "./DetailParts";
import type { GoTo } from "./Settings";
import { EntryMark, ManagerGlyph, ManagerMark } from "./vaultMarks";
import { AuthorChip, HubAway, agentMade, agentWritesOn, makerOf, refreshVault, syncStateBad, syncStateWords, useLineAway, useNow, useSourcesIn, vaultEntries, vaultFault, vaultSourcesOf, vaultSyncEnabled } from "./vaultParts";
import { CredentialSheet, MoveSheet, useOwnerMachines, whereWords } from "./VaultSources";
import { AddSheet } from "./VaultAdd";
import { VaultSourceWizard } from "./VaultSourceWizard";
import { VaultConflictSheet } from "./VaultConflictSheet";
import { setVaultFilter as setFilter, setVaultQuery as setQuery, setVaultTab as setTab, vaultFilter as filter, vaultQuery as query, vaultTab } from "./vaultPlace";
import type { TabId } from "./vaultPlace";

const TABS: ReadonlyArray<{ id: TabId; name: string }> = [
  { id: "all", name: "All" },
  { id: "passwords", name: "Passwords" },
  { id: "cards", name: "Cards" },
  { id: "keys", name: "Keys" },
  { id: "sources", name: "Sources" },
];

/** The tabs drawn, and the one they stand on: Sources, remembered from a hub that had it, is All for one that has not. */
const tabsNow = () => (vaultSyncEnabled() ? TABS : TABS.filter((t) => t.id !== "sources"));
const tab = (): TabId => (vaultTab() === "sources" && !vaultSyncEnabled() ? "all" : vaultTab());
/** A synced entry's state, in words, while sync is on: off, nothing here could act on it. */
const stateOf = (e: VaultEntry): string => (vaultSyncEnabled() ? syncStateWords(e.sync_state) : "");

// ---- The page ----

export function VaultList(props: { go: GoTo; /** Over the search: the Vault password's rows, for a hub that has it. */ head?: JSX.Element }): JSX.Element {
  const m = useModel();
  void refreshVault(true);
  const all = createMemo(() => [...(vaultEntries() ?? [])].sort(byTitle));
  const loaded = () => vaultEntries() !== null;
  // Refused, never read: said so, with a way to try again, never as an empty vault.
  const unread = () => vaultFault() && !loaded();
  const away = useLineAway();
  const sourcesIn = useSourcesIn();
  const now = useNow();
  const sources = createMemo(() => vaultSourcesOf(m.workspace()));
  const needs = createMemo(() => sourceNeeds(sources(), now()));
  const [adding, setAdding] = createSignal<SecretKind | null>(null);
  const [wizard, setWizard] = createSignal(false);
  const [resolving, setResolving] = createSignal<VaultEntry | null>(null);
  const [credential, setCredential] = createSignal<string>("");
  const [moving, setMoving] = createSignal<string>("");
  const [shown, setShown] = createSignal(VAULT_PAGE);
  const typed = () => query().trim();

  // One index of every entry's words, built once per read; each key typed filters it, never the page.
  const index = createMemo(() => searchIndex(all()));
  const conflicts = createMemo(() => all().filter((e) => e.sync_state === "conflict"));
  // A filter whose entries are all gone (a source let go, the last conflict settled) lets go by itself.
  const narrowed = createMemo((): VaultFilter => (filter() !== "all" && (filter() === "agent" ? agentWritesOn() : vaultSyncEnabled()) && all().some((e) => entryInFilter(e, filter())) ? filter() : "all"));
  const found = createMemo(() => filterEntries(index(), query(), typed() ? "all" : narrowed()).filter((e) => !!typed() || tab() === "sources" || entryInTab(e, tab() as VaultTab)));
  const count = (id: TabId) => (id === "sources" ? sources().length : all().filter((e) => entryInTab(e, id)).length);
  createEffect(
    () => `${query()}\n${tab()}\n${narrowed()}`,
    () => void setShown(VAULT_PAGE),
  );
  /** The sources that have something in the list: a filter is offered over two or more. */
  const holders = createMemo(() => sources().filter((s) => all().some((e) => e.source_id === s.id)));
  const agents = createMemo(() => (agentWritesOn() ? all().filter((e) => e.origin === "agent").length : 0));
  /** Something to tell apart: two sources, or what agents made beside what they did not. */
  const filtered = () => holders().length > 1 || (agents() > 0 && agents() < all().length);
  const filterName = () => {
    if (narrowed() === "agent") return "Agent-created";
    const [what, id] = narrowed().split(":");
    const label = sources().find((s) => s.id === id)?.label;
    return what === "conflicts" ? (label ? `${label} conflicts` : "Conflicts") : (label ?? "Source");
  };
  const sourceItems = () => [
    { value: "all", label: "All sources", checked: narrowed() === "all" },
    ...holders().map((s) => ({ value: `source:${s.id}`, label: s.label, hint: String(all().filter((e) => e.source_id === s.id).length), checked: narrowed() === `source:${s.id}` })),
    ...(agents() ? [{ value: "agent", label: "Agent-created", hint: String(agents()), checked: narrowed() === "agent" }] : []),
  ];
  const onSources = () => tab() === "sources" && !typed();
  const open = (e: VaultEntry) => props.go("vault", [e.name]);

  const fix = (n: SourceNeed) => {
    if (n.act === "credential") return void setCredential(n.source.id);
    if (n.act === "move") return void setMoving(n.source.id);
    if (n.act === "conflicts") {
      const mine = conflicts().filter((e) => e.source_id === n.source.id);
      if (mine.length === 1) return void setResolving(mine[0]!);
      if (mine.length > 1) return void (setTab("all"), setFilter(`conflicts:${n.source.id}`));
    }
    props.go("vault", ["sources", n.source.id]);
  };
  const add = (v: string) => (v === "source" ? setWizard(true) : setAdding(v as SecretKind));

  return (
    <LPage label="Vault" wide>
      <div class="vt-root">
        {props.head}
        <div class="vt-top" data-vault="find">
          <Search value={query()} onInput={(t) => setQuery(t)} label="Search vault" placeholder="Search vault" class="vt-search" id="vt-q" controls="vt-results" />
          <Show when={filtered() && narrowed() === "all" && !onSources() && !typed()}>
            <Menu label="Filter by source" triggerClass="u-ib vt-filter-b" trigger={<Ic i="i-filter" class="u-ic" />} items={sourceItems()} onSelect={(v) => setFilter(v as VaultFilter)} align="end" />
          </Show>
          <Menu
            label="Add to vault"
            triggerClass="u-btn pri vt-add-b"
            trigger={
              <>
                <Ic i="i-plus" class="u-ic" />
                <span>Add</span>
              </>
            }
            items={[
              { value: "password", label: "Password", icon: "i-key" },
              { value: "card", label: "Card", icon: "i-card" },
              { value: "api_key", label: "API key", icon: "i-code" },
              { value: "totp", label: "One-time code", icon: "i-clock" },
              ...(vaultSyncEnabled() ? (["-", { value: "source", label: "Password manager", icon: "i-loop" }] as const) : []),
            ]}
            onSelect={add}
            align="end"
          />
        </div>

        <Show when={!typed()}>
          <div class="vt-bar">
            <Tabs active={tab()} count={count} onPick={(id) => setTab(id)} />
            <Show when={filtered() && narrowed() === "all" && !onSources()}>
              <Menu
                label="Filter by source"
                triggerClass="u-btn quiet vt-filter-d"
                trigger={
                  <>
                    <span>All sources</span>
                    <Ic i="i-down" class="u-ic" />
                  </>
                }
                items={sourceItems()}
                onSelect={(v) => setFilter(v as VaultFilter)}
                align="end"
              />
            </Show>
            <Show when={narrowed() !== "all" && !onSources()}>
              <button type="button" class="vt-on" aria-label={`Show everything, not only ${filterName()}`} onClick={() => setFilter("all")}>
                <span>{filterName()}</span>
                <Ic i="i-x" class="u-ic" />
              </button>
            </Show>
          </div>
          <Show when={!onSources()}>
            <Show when={needs().length} fallback={<Show when={vaultSyncEnabled() && loaded() && sourcesIn() && !sources().length}>{<ConnectStrip onConnect={() => setWizard(true)} />}</Show>}>
              <NeedStrip needs={needs()} onFix={fix} onAll={() => setTab("sources")} />
            </Show>
          </Show>
        </Show>

        {/* The count alone is said as it changes, never the whole list (a screen reader would read every row again). */}
        <p class="sr" role="status" aria-live="polite">
          {typed() && loaded() ? `${found().length} ${found().length === 1 ? "result" : "results"}` : ""}
        </p>
        <div id="vt-results" class="vt-results" role={typed() ? undefined : "tabpanel"} aria-labelledby={typed() ? undefined : `vt-tab-${tab()}`} aria-busy={!unread() && !away() && !(onSources() ? sources().length || sourcesIn() : loaded()) ? "true" : undefined}>
          <Show
            when={onSources()}
            fallback={
              <Show
                when={!unread()}
                fallback={
                  <div class="vt-none" data-vault="fault" role="alert">
                    <p>Couldn't read your vault</p>
                    <Btn onClick={() => void refreshVault(true)}>Retry</Btn>
                  </div>
                }
              >
                <Show when={loaded()} fallback={<Show when={away()}>{<HubAway />}</Show>}>
                  <Show when={found().length} fallback={<Nothing typed={typed()} tab={tab() as VaultTab} onAdd={add} />}>
                    <EntryLedger entries={found().slice(0, shown())} tab={typed() ? "all" : (tab() as VaultTab)} sources={sources()} onOpen={open} />
                    <Show when={found().length > shown()}>
                      <LActs>
                        <Btn class="vt-more" onClick={() => setShown((n) => n + VAULT_PAGE)}>
                          Show more
                        </Btn>
                        <span class="num vt-val">{`${shown()} of ${found().length}`}</span>
                      </LActs>
                    </Show>
                  </Show>
                </Show>
              </Show>
            }
          >
            {/* None connected is said only once it is known. */}
            <Show when={sources().length || sourcesIn()} fallback={<Show when={away()}>{<HubAway />}</Show>}>
              <SourceLedger sources={sources()} needs={needs()} now={now()} go={props.go} onAdd={() => setWizard(true)} />
            </Show>
          </Show>
        </div>
      </div>
      <AddSheet kind={adding()} onClose={() => setAdding(null)} />
      <Show when={vaultSyncEnabled()}>
        <VaultSourceWizard open={wizard()} onClose={() => setWizard(false)} go={props.go} />
        <VaultConflictSheet entry={resolving()} onClose={() => setResolving(null)} />
        <CredentialSheet source={sources().find((s) => s.id === credential()) ?? null} onClose={() => setCredential("")} />
        <MoveSheet source={sources().find((s) => s.id === moving()) ?? null} onClose={() => setMoving("")} go={props.go} />
      </Show>
    </LPage>
  );
}

// ---- The tabs ----

/** One row of pills, as Integrations' (`.um-int-tab`): the arrow keys walk it, the panel follows. */
function Tabs(props: { active: TabId; count: (id: TabId) => number; onPick: (id: TabId) => void }): JSX.Element {
  let strip: HTMLDivElement | undefined;
  let unwatch: (() => void) | undefined;
  let gone = false;
  const fade = () => {
    if (!strip) return;
    const max = strip.scrollWidth - strip.clientWidth;
    const at = Math.abs(strip.scrollLeft);
    strip.dataset.fade = max <= 1 ? "" : at <= 1 ? "end" : at >= max - 1 ? "start" : "both";
  };
  onSettled(() => {
    if (gone || !strip) return;
    unwatch = watchStripBoxes(strip, fade);
    fade();
  });
  onCleanup(() => {
    gone = true;
    unwatch?.();
  });
  const keys = (e: KeyboardEvent) => {
    if (!strip) return;
    const all = tabsNow();
    const i = all.findIndex((t) => t.id === props.active);
    const side = getComputedStyle(strip).direction === "rtl" ? -1 : 1;
    const step: Record<string, number> = { ArrowRight: side, ArrowLeft: -side, ArrowDown: 1, ArrowUp: -1 };
    const to = e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : e.key in step ? i + step[e.key]! : -1;
    const next = all[to];
    if (!next) return;
    e.preventDefault();
    props.onPick(next.id);
    const el = strip.querySelector<HTMLElement>(`#vt-tab-${next.id}`);
    el?.focus();
    el?.scrollIntoView({ inline: "nearest", block: "nearest" });
  };
  return (
    <div class="um-int-tabs vt-tabs" role="tablist" aria-label="Vault" data-scroll-x="" ref={(el) => (strip = el)} onKeyDown={keys} onScroll={fade}>
      <For each={tabsNow()}>
        {(t) => (
          <button type="button" class="um-int-tab vt-tab" role="tab" id={`vt-tab-${t.id}`} data-tab={t.id} aria-controls="vt-results" aria-selected={props.active === t.id ? "true" : "false"} tabindex={props.active === t.id ? 0 : -1} onClick={() => props.onPick(t.id)}>
            <span class="um-int-tab-t">{t.name}</span>
            <Show when={props.count(t.id)}>
              <span class="um-int-tab-n vt-tab-n">{props.count(t.id)}</span>
            </Show>
          </button>
        )}
      </For>
    </div>
  );
}

// ---- The strip over the ledger ----

const FIX: Readonly<Record<SourceNeed["act"], string>> = { credential: "Update credential", conflicts: "Resolve", move: "Move", review: "Review" };

/** What needs the owner: one source and its fix, or how many do and the way to them. */
function NeedStrip(props: { needs: SourceNeed[]; onFix: (n: SourceNeed) => void; onAll: () => void }): JSX.Element {
  const one = () => (props.needs.length === 1 ? props.needs[0]! : null);
  return (
    <section class="vt-strip" data-vault="attention" aria-label="Needs attention">
      <Show
        when={one()}
        fallback={
          <>
            <span class="vt-strip-m">
              <For each={props.needs.slice(0, 3)}>{(n) => <ManagerMark provider={n.source.provider} size={28} />}</For>
            </span>
            <span class="vt-strip-t">
              <span class="vt-strip-n">{`${props.needs.length} sources`}</span>
              <span class="vt-strip-s fault">Need attention</span>
            </span>
            <Btn class="vt-strip-b" onClick={props.onAll}>
              Review
            </Btn>
          </>
        }
      >
        {(n) => (
          <>
            <ManagerMark provider={n().source.provider} size={28} />
            <span class="vt-strip-t">
              <span class="vt-strip-n">{n().source.label}</span>
              <span class="vt-strip-s fault">{n().words}</span>
            </span>
            <Btn class="vt-strip-b" onClick={() => props.onFix(n())}>
              {FIX[n().act]}
            </Btn>
          </>
        )}
      </Show>
    </section>
  );
}

/** No password manager connected: what connecting one brings, and the one press that starts it. */
function ConnectStrip(props: { onConnect: () => void }): JSX.Element {
  return (
    <section class="vt-strip" data-vault="connect" aria-label="Connect a password manager">
      <span class="vt-strip-m">
        <For each={["apple_passwords", "onepassword", "bitwarden"] as const}>{(p) => <ManagerMark provider={p} size={28} />}</For>
      </span>
      <span class="vt-strip-t">
        <span class="vt-strip-n">Bring your passwords</span>
        <span class="vt-strip-s">Sync from the manager you use</span>
      </span>
      <Btn class="vt-strip-b" onClick={props.onConnect}>
        Connect
      </Btn>
    </section>
  );
}

const EMPTY: Readonly<Record<VaultTab, { words: string; add?: { kind: SecretKind; label: string } }>> = {
  all: { words: "Nothing here yet" },
  passwords: { words: "No passwords", add: { kind: "password", label: "Add password" } },
  cards: { words: "No cards", add: { kind: "card", label: "Add card" } },
  keys: { words: "No keys", add: { kind: "api_key", label: "Add API key" } },
};
function Nothing(props: { typed: string; tab: VaultTab; onAdd: (kind: string) => void }): JSX.Element {
  const at = () => EMPTY[props.tab] ?? EMPTY.all;
  return (
    <div class="vt-none" data-vault="none">
      <p>{props.typed ? `No matches for "${props.typed}"` : at().words}</p>
      <Show when={!props.typed && at().add}>{(a) => <Btn onClick={() => props.onAdd(a().kind)}>{a().label}</Btn>}</Show>
    </div>
  );
}

// ---- The ledgers ----

/** What the third column says under each tab: what its entries have there. */
const DETAIL_HEAD: Readonly<Record<VaultTab, string>> = { all: "Details", passwords: "Website", cards: "Expires", keys: "Type" };
const ACCOUNT_HEAD: Readonly<Record<VaultTab, string>> = { all: "Account", passwords: "Username", cards: "Card", keys: "Account" };

/**
 * The entries, each fact in a column of its own. A column nothing stands in is not drawn (no state to say, no code,
 * nothing synced); a narrow page gives up the source, then the details, and the account goes under the name.
 */
function EntryLedger(props: { entries: VaultEntry[]; tab: VaultTab; sources: VaultSource[]; onOpen: (e: VaultEntry) => void }): JSX.Element {
  const m = useModel();
  const maker = (e: VaultEntry) => makerOf(e, m.projects());
  const states = () => props.entries.some(stateOf);
  const codes = () => props.entries.some((e) => entryFacts(e).code);
  const sourced = () => (vaultSyncEnabled() && props.entries.some((e) => e.source_id)) || props.entries.some(agentMade);
  const label = (e: VaultEntry) => [entryTitle(e), entryLine(e)].filter(Boolean).join(", ");
  const sourceOf = (e: VaultEntry) => props.sources.find((s) => s.id === e.source_id)?.label ?? (e.provider ? PROVIDER_INFO[e.provider].name : "");
  return (
    <Show
      when={!phone()}
      fallback={
        <LRows label="Vault" class="vt-rows">
          <For each={props.entries} keyed={(e) => e.name}>
            {(e) => (
              <LRow
                lead={<EntryMark entry={e()} size={36} />}
                name={
                  <Show when={agentMade(e())} fallback={entryTitle(e())}>
                    <span class="vt-nc">
                      <span class="vt-nc-t">{entryTitle(e())}</span>
                      <AuthorChip by="agent" of={maker(e())} />
                    </span>
                  </Show>
                }
                line={entryLine(e()) ? <PhoneLine e={e()} /> : undefined}
                value={stateOf(e()) || undefined}
                fault={syncStateBad(e().sync_state)}
                onOpen={() => props.onOpen(e())}
                detailKey={`vault:${e().name}`}
                data={{ "data-secret": e().name, ...(vaultSyncEnabled() && e().sync_state ? { "data-sync": e().sync_state! } : {}) }}
              />
            )}
          </For>
        </LRows>
      }
    >
      <table class="us-table vt-table" aria-label="Vault" data-tab={props.tab}>
        <thead>
          <tr>
            <th scope="col">Name</th>
            <th scope="col" class="vt-c-acc">
              {ACCOUNT_HEAD[props.tab]}
            </th>
            <th scope="col" class="vt-c-det">
              {DETAIL_HEAD[props.tab]}
            </th>
            <Show when={codes()}>
              <th scope="col" class="vt-c-code">
                Code
              </th>
            </Show>
            <Show when={sourced()}>
              <th scope="col" class="vt-c-src">
                Source
              </th>
            </Show>
            <Show when={states()}>
              <th scope="col" class="vt-c-st">
                <span class="sr">Status</span>
              </th>
            </Show>
            <td class="end" />
          </tr>
        </thead>
        <tbody>
          <For each={props.entries} keyed={(e) => e.name}>
            {(e) => {
              const f = createMemo(() => entryFacts(e()));
              return (
                <tr data-secret={e().name} data-sync={vaultSyncEnabled() ? e().sync_state : undefined}>
                  <th scope="row">
                    <button type="button" class="us-table-b vt-name" data-detail-key={`vault:${e().name}`} aria-label={label(e())} onClick={() => props.onOpen(e())}>
                      <EntryMark entry={e()} size={28} />
                      <span class="vt-name-t">
                        <span class="vt-name-n">{entryTitle(e())}</span>
                        <span class="vt-name-s" data-alone={f().account ? undefined : ""}>
                          {entryLine(e())}
                        </span>
                      </span>
                    </button>
                  </th>
                  <td class="vt-c-acc">{f().account}</td>
                  <td class="vt-c-det">{f().detail}</td>
                  <Show when={codes()}>
                    <td class="vt-c-code">
                      <Show when={f().code}>
                        <Ic i="i-check" class="u-ic" />
                        <span class="sr">One-time code</span>
                      </Show>
                    </td>
                  </Show>
                  <Show when={sourced()}>
                    <td class="vt-c-src">
                      <Show
                        when={vaultSyncEnabled() && e().provider && e().source_id}
                        fallback={
                          // A synced one with sync off says nothing of its manager, nor that it was typed here.
                          <Show when={agentMade(e())} fallback={<span class="vt-src vt-src-own">{!agentWritesOn() ? "Pill" : e().source_id ? "" : "Manual"}</span>}>
                            <span class="vt-src">
                              <AuthorChip by="agent" />
                              <span class="vt-src-t">{maker(e())}</span>
                            </span>
                          </Show>
                        }
                      >
                        <span class="vt-src">
                          <ManagerGlyph provider={e().provider!} />
                          <span class="vt-src-t">{sourceOf(e())}</span>
                        </span>
                        {/* Where there is no room for a column of states, one that has something to say stands here. */}
                        <Show when={stateOf(e())}>{(w) => <span class={syncStateBad(e().sync_state) ? "vt-src-st fault" : "vt-src-st"}>{w()}</span>}</Show>
                      </Show>
                    </td>
                  </Show>
                  <Show when={states()}>
                    <td class={syncStateBad(e().sync_state) ? "vt-c-st fault" : "vt-c-st"}>{stateOf(e())}</td>
                  </Show>
                  <td class="end">
                    <Ic i="i-chev" class="ic s" />
                  </td>
                </tr>
              );
            }}
          </For>
        </tbody>
      </table>
    </Show>
  );
}

/** A phone row's one line: whose it is; a card its number's end and when it expires, two facts apart. */
function PhoneLine(props: { e: VaultEntry }): JSX.Element {
  const f = () => entryFacts(props.e);
  return (
    <span class="vt-pl">
      <span class="vt-pl-a">{f().account || f().detail}</span>
      <Show when={props.e.kind === "card" && f().detail}>
        <span class="num">{f().detail}</span>
      </Show>
    </span>
  );
}

/** The password managers: where each syncs from, how much it holds, when it last did, how it stands. */
function SourceLedger(props: { sources: VaultSource[]; needs: SourceNeed[]; now: number; go: GoTo; onAdd: () => void }): JSX.Element {
  const { nameOf } = useOwnerMachines();
  const need = (s: VaultSource) => props.needs.find((n) => n.source.id === s.id);
  const state = (s: VaultSource) => need(s)?.words ?? HEALTH_WORDS[sourceHealth(s)];
  const last = (s: VaultSource) => lastSyncWords(s.status.last_pull_at, props.now);
  const open = (s: VaultSource) => props.go("vault", ["sources", s.id]);
  return (
    <Show
      when={props.sources.length}
      fallback={
        <div class="vt-none vt-none-src" data-vault="none">
          <span class="vt-strip-m">
            <For each={["apple_passwords", "onepassword", "bitwarden", "proton_pass"] as const}>{(p) => <ManagerMark provider={p} size={36} />}</For>
          </span>
          <p>No password manager connected</p>
          <Btn kind="pri" onClick={props.onAdd}>
            Connect
          </Btn>
        </div>
      }
    >
      <Show
        when={!phone()}
        fallback={
          <LRows label="Sources" class="vt-rows">
            <For each={props.sources} keyed={(s) => s.id}>
              {(s) => (
                <LRow
                  lead={<ManagerMark provider={s().provider} size={36} />}
                  name={s().label}
                  line={
                    <span class="vt-pl">
                      <span>{`${s().status.item_count} ${s().status.item_count === 1 ? "item" : "items"}`}</span>
                      <span>{s().status.last_pull_at ? last(s()) : ""}</span>
                    </span>
                  }
                  value={state(s())}
                  fault={!!need(s())}
                  onOpen={() => open(s())}
                  detailKey={`vault:src:${s().id}`}
                  data={{ "data-source": s().id }}
                />
              )}
            </For>
          </LRows>
        }
      >
        <table class="us-table vt-table vt-table-src" aria-label="Sources">
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col" class="vt-c-from">
                Syncs from
              </th>
              <th scope="col" class="vt-c-n num">
                Items
              </th>
              <th scope="col" class="vt-c-last">
                Last sync
              </th>
              <th scope="col" class="vt-c-st">
                Status
              </th>
              <td class="end" />
            </tr>
          </thead>
          <tbody>
            <For each={props.sources} keyed={(s) => s.id}>
              {(s) => (
                <tr data-source={s().id}>
                  <th scope="row">
                    <button type="button" class="us-table-b vt-name" data-detail-key={`vault:src:${s().id}`} aria-label={`${s().label}, ${state(s())}`} onClick={() => open(s())}>
                      <ManagerMark provider={s().provider} size={28} />
                      <span class="vt-name-t">
                        <span class="vt-name-n">{s().label}</span>
                        {/* Under the name only where its own column has gone, never beside it. */}
                        <span class="vt-name-s" data-alone="">
                          {whereWords(s(), nameOf)}
                        </span>
                      </span>
                    </button>
                  </th>
                  <td class="vt-c-from">{whereWords(s(), nameOf)}</td>
                  <td class="vt-c-n num">{s().status.item_count}</td>
                  <td class="vt-c-last">{last(s())}</td>
                  <td class={need(s()) ? "vt-c-st fault" : "vt-c-st"}>{state(s())}</td>
                  <td class="end">
                    <Ic i="i-chev" class="ic s" />
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Show>
      <LActs>
        <Btn icon="i-plus" class="vt-src-add" onClick={props.onAdd}>
          Connect a password manager
        </Btn>
      </LActs>
    </Show>
  );
}
