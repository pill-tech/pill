// The vault's own page (VUX-1, on VS-3R's parts): one table the width of the pane, every fact in a column of its own.
//
// Two edges run down the whole page. The outer one is the title's: the search, the first tab, each row's fill. The inner
// one is the item's: a row's mark, `Name` over it, a group's name. Between them stands one narrow column, a row's check
// under the check that takes them all, a group's chevron on the same middle. Every row, the heads' too, is laid on the one
// template (`--vt-cols`, vault-list.css), so no column moves from group to group or tab to tab.
//
// - What is typed, the tab, the source and "Always allowed" hold together, and each tab counts what the others leave.
// - The tools keep to one line: where there is no room for them all they are one menu at the same end edge.
// - One opens in a panel beside the table, which stays live: the next is a press away. On a phone it is a page.
// - Several are picked at once and changed together, in the bar that says how many.
// - What needs the owner (a sign-in refused, a conflict) is one quiet strip with the press that fixes it. With no password
//   manager connected the same place offers to connect one.
// - Where the list stands outlives the page (`vaultPlace.ts`): Back finds it as it was left.
// - 500 entries and more stay instant: each is worked out once (`vaultFind.ts`), a key typed only walks them, and rows are
//   drawn as far as they are looked at.
// - On a hub whose agents keep secrets (`agentWritesOn`, AVW-2) the source of each says so: `Agent` and whose, a
//   manager, or `Manual`; and those agents made are one press away in the same menu as a source's.
// - For a hub with password manager sync off (`vaultSyncEnabled`) there is no Sources tab, column or strip, nothing to
//   connect, and no state of a sync beside an entry.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { ACCESS_WORDS, HEALTH_WORDS, entryFacts, entryInFilter, entryInTab, entryTitle, fromManager, lastSyncWords, sourceHealth, sourceNeeds } from "@pill/sync";
import type { EntryFacts, PolicyMode, SecretKind, SourceNeed, VaultEntry, VaultFilter, VaultSource, VaultTab } from "@pill/sync";
import { useModel } from "../model";
import { phone } from "../route";
import { status } from "../sync";
import { Ic } from "../ui";
import { Btn, IconBtn } from "../kit/Button";
import { Menu } from "../kit/Menu";
import type { MenuLine } from "../kit/Menu";
import { Search } from "../kit/Search";
import { Confirm } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { watchStripBoxes } from "../kit/stripBoxes";
import { LActs, LPage, LRow, LRows } from "./DetailParts";
import type { GoTo } from "./Settings";
import { onHubSwitch } from "../shell/hubSwitch";
import { plainWords } from "../shell/refusals";
import { EntryMark, ManagerGlyph, ManagerMark } from "./vaultMarks";
import { CopyBtn, FromMark, VaultItem, sourceLabel } from "./vaultItem";
import { AuthorChip, HubAway, noLine, agentMade, agentWritesOn, lineUp, makerOf, refreshVault, syncStateBad, syncStateWords, useLineAway, useNow, useSourcesIn, useUnreadBySource, vaultEntries, vaultFault, vaultSourcesOf, vaultSyncEnabled } from "./vaultParts";
import { vaultLockOn, vaultSend, vaultShut } from "./vaultLock";
import { CredentialSheet, MoveSheet, useOwnerMachines, whereWords } from "./VaultSources";
import { AddSheet } from "./VaultAdd";
import { EntryDetail, leavesUnread } from "./VaultEntry";
import { allowedOf, policyStanding } from "./VaultAccess";
import type { Allowed } from "./VaultAccess";
import { VaultSourceWizard } from "./VaultSourceWizard";
import { VaultConflictSheet } from "./VaultConflictSheet";
import { compareWords, holding, vaultIndex } from "./vaultFind";
import type { Indexed } from "./vaultFind";
import { editPolicy } from "./vaultWrites";
import type { Wrote } from "./Form";
import {
  setVaultAlways as setAlways, setVaultFilter as setFilter, setVaultGroup as setGroup, setVaultQuery as setQuery, setVaultSort as setSort, setVaultTab as setTab,
  vaultAlways as always, vaultFilter as filter, vaultGroup, vaultQuery as query, vaultSort as sort, vaultTab,
} from "./vaultPlace";
import type { GroupBy, SortBy, TabId } from "./vaultPlace";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { syncSaid } from "./syncSaid";
import { factComma } from "./commas";

const TABS: ReadonlyArray<{ id: TabId; name: string }> = [
  { id: "all", get name() { return t("settingsInline.advancedWords.all"); } },
  { id: "passwords", get name() { return t("settings.vaultList.passwords"); } },
  { id: "keys", get name() { return t("settingsInline.vaultList.keys"); } },
  { id: "cards", get name() { return t("settings.vaultList.cards"); } },
  { id: "sources", get name() { return t("settings.multiSource.sources"); } },
];
const GROUPS: ReadonlyArray<{ value: GroupBy; name: string }> = [
  { value: "kind", get name() { return t("settings.places.kind"); } },
  { value: "source", get name() { return t("settingsInline.harnesses.source"); } },
  { value: "access", get name() { return t("settingsInline.detailParts.access"); } },
  { value: "none", get name() { return t("settingsInline.projectPage.none"); } },
];
const SORTS: ReadonlyArray<{ value: SortBy; name: string }> = [
  { value: "name", get name() { return t("settingsInline.devices.name"); } },
  { value: "account", get name() { return t("settingsInline.harnesses.account"); } },
  { value: "access", get name() { return t("settingsInline.detailParts.access"); } },
  { value: "source", get name() { return t("settingsInline.harnesses.source"); } },
];

/** The tabs drawn, and the one they stand on: Sources, remembered from a hub that had it, is All for one that has not. */
const tabsNow = () => (vaultSyncEnabled() ? TABS : TABS.filter((t) => t.id !== "sources"));
const tab = (): TabId => (vaultTab() === "sources" && !vaultSyncEnabled() ? "all" : vaultTab());
/** A synced entry's state, in words, while sync is on: off, nothing here could act on it. */
const stateOf = (e: VaultEntry): string => (vaultSyncEnabled() ? syncStateWords(e) : "");

/** An entry with all its row says and sorts by, worked out once per read of the vault. */
interface Line extends Indexed {
  facts: EntryFacts;
  /** Where it came from: its manager's label, whose agents made it, or that the owner typed it. */
  from: string;
}
interface Group {
  id: string;
  name: string;
  lines: Line[];
}
/** A group as drawn: how many it holds, and as many of them as are looked at. */
interface Drawn extends Group {
  total: number;
  open: boolean;
}

/** Rows drawn with the letter typed: a pane's worth, so it is seen at once. The rest follow as their end comes near. */
const first = (): number => Math.ceil((window.innerHeight - 180) / (phone() ? 60 : 44)) + 2;
const STEP = 60;

// ---- The page ----

export function VaultList(props: { go: GoTo; /** The entry open beside the table; none, or a phone: the table alone. */ open?: string; /** Beside the search: the vault's own settings, for a hub that has them. */ tools?: JSX.Element }): JSX.Element {
  const m = useModel();
  if (!untrack(() => props.open)) void refreshVault(true);
  const loaded = () => vaultEntries() !== null;
  // Refused, never read: said so, with a way to try again, never as an empty vault.
  const unread = () => vaultFault() && !loaded();
  const away = useLineAway();
  const sourcesIn = useSourcesIn();
  const now = useNow();
  const sources = createMemo(() => vaultSourcesOf(m.workspace()));
  const unreadOf = useUnreadBySource(sources, away);
  const needs = createMemo(() => sourceNeeds(sources(), now(), unreadOf()));
  const [adding, setAdding] = createSignal<SecretKind | null>(null);
  const [wizard, setWizard] = createSignal(false);
  const [resolving, setResolving] = createSignal<VaultEntry | null>(null);
  const [credential, setCredential] = createSignal<string>("");
  const [moving, setMoving] = createSignal<string>("");
  const typed = () => query().trim();
  const onSources = () => tab() === "sources" && !typed();
  /** The tab the entries stand under: a search typed on Sources looks through all of them. */
  const under = (): VaultTab => (tab() === "sources" ? "all" : (tab() as VaultTab));

  const fromOf = (e: VaultEntry): string => {
    // One whose sync was not read may tell neither its source nor a manager known here: said, as on its own page.
    if (vaultSyncEnabled() && fromManager(e)) return sourceLabel(e, sources()) || (e.provenance_unread ? t("settings.desktopIntegrationSection.unknown") : "");
    if (agentMade(e)) return makerOf(e, m.projects());
    // A synced one with sync off says nothing of its manager, nor that it was typed here.
    return !agentWritesOn() ? t("settings.vaultList.pill") : fromManager(e) ? "" : t("settings.vaultSources.manual");
  };
  // Worked out once per read of the vault, in title order; each key typed walks it.
  const all = createMemo((): Line[] => vaultIndex(vaultEntries() ?? []).map((x) => ({ ...x, facts: entryFacts(x.e), from: fromOf(x.e) })));
  const allowed = createMemo(() => {
    const policies = m.workspace()?.vault_policies;
    return new Map<string, Allowed>(all().map((x) => [x.e.name, allowedOf(x.e, policies, sources())]));
  });
  const mayUse = (e: VaultEntry): Allowed => allowed().get(e.name)!;
  const isAlways = (e: VaultEntry) => !!mayUse(e).who;

  const groupBy = (): GroupBy => (vaultGroup() === "source" && !columns() ? "kind" : vaultGroup());
  const sorted = createMemo((): Line[] => {
    const { by, down } = sort();
    if (by === "name") return down ? [...all()].reverse() : all();
    const rank = (x: Line) => (by === "account" ? x.facts.account : by === "source" ? x.from : isAlways(x.e) ? "0" : mayUse(x.e).hidden ? "2" : mayUse(x.e).has ? "1" : "");
    // What has nothing in the column stands last, whichever way it is sorted.
    const keyed = all().map((x) => ({ x, k: rank(x) }));
    return keyed.sort((a, b) => (!a.k || !b.k ? (a.k ? -1 : b.k ? 1 : 0) : (down ? -1 : 1) * compareWords(a.k, b.k))).map(({ x }) => x);
  });

  // A filter whose entries are all gone (a source let go, the last conflict settled) lets go by itself.
  const narrowed = createMemo((): VaultFilter => (filter() !== "all" && (filter() === "agent" ? agentWritesOn() : vaultSyncEnabled()) && all().some((x) => entryInFilter(x.e, filter())) ? filter() : "all"));
  /** What the words typed leave, whatever else is picked. */
  const said = createMemo(() => holding(sorted(), query()));
  const passes = (e: VaultEntry) => entryInFilter(e, narrowed()) && (!always() || isAlways(e));
  const found = createMemo(() => said().filter((x) => entryInTab(x.e, under()) && passes(x.e)));
  /** How many stand under each tab, by what is typed and the filters; how many are always allowed, by all but that. */
  const counts = createMemo(() => {
    const n: Record<VaultTab | "always", number> = { all: 0, passwords: 0, keys: 0, cards: 0, always: 0 };
    for (const { e } of said()) {
      if (!entryInFilter(e, narrowed())) continue;
      const free = isAlways(e);
      if (free && entryInTab(e, under())) n.always++;
      if (always() && !free) continue;
      n.all++;
      n[e.kind === "password" ? "passwords" : e.kind === "card" ? "cards" : "keys"]++;
    }
    return n;
  });
  const count = (id: TabId) => (id === "sources" ? sources().length : counts()[id]);
  /** Where an entry came from has a column, once anything came from somewhere. */
  const columns = createMemo(() => all().some((x) => agentMade(x.e) || (vaultSyncEnabled() && fromManager(x.e))));

  /** The sources that have something in the list: a filter is offered over two or more. */
  const holders = createMemo(() => sources().filter((s) => all().some((x) => x.e.source_id === s.id)));
  const agents = createMemo(() => all().filter((x) => agentMade(x.e)).length);
  /** Something to tell apart: two sources, or what agents made beside what they did not. */
  const filtered = () => holders().length > 1 || (agents() > 0 && agents() < all().length);
  const filterName = () => {
    if (narrowed() === "agent") return t("settingsInline.vaultList.agentCreated");
    const [what, id] = narrowed().split(":");
    const label = sources().find((s) => s.id === id)?.label;
    return what === "conflicts" ? (label ? t("settings.vaultList.conflicts", { label }) : t("settings.vaultSources.conflicts")) : (label ?? t("settingsInline.harnesses.source"));
  };

  const groups = createMemo((): Group[] => {
    const by = groupBy();
    if (by === "none") return found().length ? [{ id: "all", name: "", lines: found() }] : [];
    const at = new Map<string, Group>();
    const put = (id: string, name: string, x: Line) => {
      let g = at.get(id);
      if (!g) at.set(id, (g = { id, name, lines: [] }));
      g.lines.push(x);
    };
    for (const x of found()) {
      if (by === "source") agentMade(x.e) ? put(`agent:${x.e.created_by_project ?? ""}`, t("settings.vaultList.agent", { from: x.from }), x) : put((vaultSyncEnabled() && (x.e.source_id || (fromManager(x.e) && `unread:${x.e.provider ?? ""}`))) || "pill", x.from, x);
      else if (by === "access") isAlways(x.e) ? put("always", t("settings.vaultList.alwaysAllowed"), x) : mayUse(x.e).hidden ? put("hidden", t("settings.vaultList.hiddenProjects"), x) : vaultSyncEnabled() && x.e.provenance_unread ? put("unread", syncStateWords(x.e), x) : put("ask", syncSaid(ACCESS_WORDS.ask_each_time), x);
      else entryInTab(x.e, "passwords") ? put("passwords", t("settings.vaultList.passwords"), x) : entryInTab(x.e, "cards") ? put("cards", t("settings.vaultList.cards"), x) : put("keys", t("settingsInline.vaultList.keys"), x);
    }
    const order = by === "kind" ? ["passwords", "keys", "cards"] : ["always", "ask", "hidden", "unread"];
    return [...at.values()].sort((a, b) => (by === "source" ? (a.id === "pill" ? -1 : b.id === "pill" ? 1 : compareWords(a.name, b.name)) : order.indexOf(a.id) - order.indexOf(b.id)));
  });
  const [folded, setFolded] = createSignal<ReadonlySet<string>>(new Set());
  const flat = createMemo(() => groups().filter((g) => !folded().has(g.id)).flatMap((g) => g.lines));

  // Drawn as far as it is looked at: another list starts at its top, and one opened far down is reached.
  // How far goes with the list it was said of, so a letter typed never draws the last list's length first.
  const which = createMemo(() => [query(), tab(), narrowed(), always(), groupBy(), sort().by, sort().down].join("\n"));
  const [seen, setSeen] = createSignal({ of: "", to: 0 });
  const shown = () => (seen().of === which() ? seen().to : first());
  const at = () => (props.open ? flat().findIndex((x) => x.e.name === props.open) : -1);
  const reach = () => Math.max(shown(), at() < 0 ? 0 : at() + STEP / 2);
  const drawn = createMemo((): Drawn[] => {
    let left = reach();
    const out: Drawn[] = [];
    for (const g of groups()) {
      const open = !folded().has(g.id);
      // A folded group is its head alone, and takes no room from the rest.
      if (open && left <= 0) break;
      out.push({ ...g, total: g.lines.length, open, lines: open ? g.lines.slice(0, left) : [] });
      if (open) left -= g.lines.length;
    }
    return out;
  });

  // ---- One open beside the table ----
  const beside = createMemo(() => (props.open && !phone() ? (vaultEntries() ?? []).find((e) => e.name === props.open) ?? null : null));
  const open = (name: string) => props.go("vault", [name], { replace: !!props.open });
  const shut = () => props.go("vault", [], { replace: true });
  const step = (by: number) => {
    const to = at() < 0 ? undefined : flat()[at() + by];
    return to ? () => open(to.e.name) : undefined;
  };
  let root: HTMLDivElement | undefined;
  let left = false;
  onCleanup(() => (left = true));
  createEffect(
    () => props.open,
    (name) => {
      if (!name) return;
      // Read again as each is opened: one saved a moment ago is there, and one that has changed is as it is now. Not there is
      // said only by a read that was one: locked, refused or cut off, nothing is known to be gone, and the address stays.
      void refreshVault(true).then((read) => {
        if (left || !read.ok || untrack(() => props.open) !== name || read.entries.some((e) => e.name === name)) return;
        toast({ text: t("settings.vaultList.notFound", { name }), tone: "fault" });
        shut();
      });
      requestAnimationFrame(() => root?.querySelector(".vt-r[aria-current=true]")?.scrollIntoView({ block: "nearest" }));
    },
  );

  // ---- Several at once ----
  const [marked, setMarked] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  /** A phone's rows show their checks only while several are being picked. */
  const [picking, setPicking] = createSignal(false, { ownedWrite: true });
  // Only what is in the list now, in a group that is open (`flat`): nothing out of sight is ever changed with the rest. On
  // Sources there is no list.
  const chosen = createMemo(() => (marked().size && !onSources() ? flat().filter((x) => marked().has(x.e.name)).map((x) => x.e) : []));
  // One out of sight (another tab, a search, a filter, its group folded, gone from the vault) is let go of, so none comes
  // back picked. A read that brings nothing new changes nothing.
  createEffect(chosen, (here) => {
    if (untrack(marked).size !== here.length) setMarked(new Set(here.map((e) => e.name)));
  });
  const mark = (name: string) => {
    const next = new Set(marked());
    if (!next.delete(name)) next.add(name);
    setMarked(next);
  };
  const letGo = () => (setMarked(new Set<string>()), setPicking(false));
  const markAll = () => setMarked(chosen().length === flat().length ? new Set<string>() : new Set(flat().map((x) => x.e.name)));
  const unmark = (names: readonly string[]) => setMarked((was) => new Set([...was].filter((n) => !names.includes(n))));

  const fix = (n: SourceNeed) => {
    if (n.act === "credential") return void setCredential(n.source.id);
    if (n.act === "move") return void setMoving(n.source.id);
    if (n.act === "conflicts") {
      const mine = all().filter((x) => entryInFilter(x.e, `conflicts:${n.source.id}`));
      if (mine.length === 1) return void setResolving(mine[0]!.e);
      if (mine.length > 1) return void (setTab("all"), setAlways(false), setFilter(`conflicts:${n.source.id}`));
    }
    props.go("vault", ["sources", n.source.id]);
  };
  const add = (v: string) => (v === "source" ? setWizard(true) : setAdding(v as SecretKind));

  // ---- The tools at the end of the tabs' line ----
  const sourceItems = (): MenuLine[] => [
    { value: "from:all", label: t("settings.vaultList.allSources"), checked: narrowed() === "all" },
    ...holders().map((s) => ({ value: `from:source:${s.id}`, label: s.label, hint: String(all().filter((x) => x.e.source_id === s.id).length), checked: narrowed() === `source:${s.id}` })),
    ...(agents() ? [{ value: "from:agent", label: t("settingsInline.vaultList.agentCreated"), hint: String(agents()), checked: narrowed() === "agent" }] : []),
  ];
  const offersSources = () => filtered() || narrowed() !== "all";
  const offersAlways = () => always() || counts().always > 0;
  const groupItems = (lead = ""): MenuLine[] => GROUPS.filter((g) => g.value !== "source" || columns()).map((g) => ({ value: `group:${g.value}`, label: lead ? (g.value === "none" ? t("settings.vaultList.noGroups") : t("settings.vaultList.groupBy", { name: g.name.toLowerCase() })) : g.name, checked: groupBy() === g.value }));
  /** Every tool in one menu, where they have no room of their own: what is shown, how it is grouped, how it is sorted. */
  const viewItems = (): MenuLine[] => [
    ...(phone() && found().length ? ([{ value: "pick", label: t("settings.vaultList.selectItems") }, "-"] as const) : []),
    ...(offersAlways() ? [{ value: "always", label: t("settings.vaultList.alwaysAllowed"), hint: String(counts().always), checked: always() }] : []),
    ...(offersSources() ? sourceItems() : []),
    ...(offersAlways() || offersSources() ? (["-"] as const) : []),
    ...groupItems(t("settings.vaultList.group")),
    "-",
    ...SORTS.filter((s) => s.value !== "source" || columns()).map((s) => ({ value: `sort:${s.value}`, label: t("settings.vaultList.sort", { name: s.name.toLowerCase() }), checked: sort().by === s.value })),
  ];
  const view = (v: string) => {
    if (v === "pick") return void setPicking(true);
    if (v === "always") return void setAlways(!always());
    const [what, ...rest] = v.split(":");
    const to = rest.join(":");
    if (what === "from") setFilter(to as VaultFilter);
    else if (what === "group") setGroup(to as GroupBy);
    else if (what === "sort") setSort((s) => ({ by: to as SortBy, down: s.by === to ? !s.down : false }));
  };
  const isNarrow = () => narrowed() !== "all" || always();
  const everything = () => (setTab("all"), setFilter("all"), setAlways(false));

  return (
    <LPage label={t("settingsInline.detail.vault")} wide>
      <div class="vt-led" ref={(el) => (root = el)} data-open={beside() ? "" : undefined} data-pick={picking() ? "" : undefined} data-bulk={!onSources() && (chosen().length || picking()) ? "" : undefined} data-src={columns() ? (agents() ? "agent" : "") : undefined} onKeyDown={(e) => e.key === "Escape" && !e.defaultPrevented && beside() && shut()}>
        <div class="vt-root" data-scroll="">
          <div class="vt-bars">
            <div class="vt-top" data-vault="find">
              <Search value={query()} onInput={(t) => setQuery(t)} label={t("settings.vaultList.searchVault")} placeholder={t("settings.vaultList.searchVault")} class="vt-search" id="vt-q" controls="vt-results" />
              {props.tools}
              <Menu
                label={t("settings.vaultList.addVault")}
                triggerClass="u-btn pri vt-add-b"
                trigger={
                  <>
                    <Ic i="i-plus" class="u-ic" />
                    <span>{t("settingsInline.form.add")}</span>
                  </>
                }
                items={[
                  { value: "password", label: t("settings.vaultList.password"), icon: "i-key" },
                  { value: "card", label: t("settingsInline.vaultList.card"), icon: "i-card" },
                  { value: "api_key", label: t("settings.sandboxes.apiKey"), icon: "i-code" },
                  { value: "totp", label: t("settings.vaultList.oneTimeCode"), icon: "i-clock" },
                  ...(vaultSyncEnabled() ? (["-", { value: "source", label: t("settings.vaultList.passwordManager"), icon: "i-loop" }] as const) : []),
                ]}
                onSelect={add}
                align="end"
              />
            </div>
            <div class="vt-bar">
              <Tabs active={typed() ? under() : tab()} count={count} onPick={(id) => setTab(id)} />
              <Show when={!onSources()}>
                <div class="vt-tools" role="group" aria-label={t("settings.vaultList.view")}>
                  <Show when={offersAlways()}>
                    <button type="button" class="vt-tool" data-tool="always" aria-pressed={always() ? "true" : "false"} onClick={() => setAlways(!always())}>
                      <span>{t("settings.vaultList.alwaysAllowed")}</span>
                      <span class="num">{counts().always}</span>
                    </button>
                  </Show>
                  <Show when={offersSources()}>
                    <Menu
                      label={t("settings.vaultList.filterSource")}
                      triggerClass={narrowed() === "all" ? "vt-tool vt-filter-d" : "vt-tool vt-filter-d vt-on"}
                      trigger={
                        <>
                          <span class="vt-tool-t">{narrowed() === "all" ? t("settings.vaultList.allSources") : filterName()}</span>
                          <Ic i="i-down" class="u-ic" />
                        </>
                      }
                      items={sourceItems()}
                      onSelect={view}
                      align="end"
                    />
                  </Show>
                  <Menu
                    label={t("settings.vaultList.group")}
                    triggerClass="vt-tool vt-group"
                    trigger={
                      <>
                        <span class="vt-tool-k">{t("settings.vaultList.group2")}</span>
                        <span>{GROUPS.find((g) => g.value === groupBy())!.name}</span>
                        <Ic i="i-down" class="u-ic" />
                      </>
                    }
                    items={groupItems()}
                    onSelect={view}
                    align="end"
                  />
                </div>
                <Menu
                  label={isNarrow() ? t("settings.vaultList.view2", { v: always() ? t("settings.vaultList.alwaysAllowed2") : filterName() }) : t("settings.vaultList.view")}
                  triggerClass={isNarrow() ? "vt-tool vt-view vt-on" : "vt-tool vt-view"}
                  trigger={
                    <>
                      <Ic i="i-filter" class="u-ic" />
                      <span class="vt-tool-t">{narrowed() !== "all" ? filterName() : always() ? t("settings.vaultList.alwaysAllowed") : t("settings.vaultList.view")}</span>
                    </>
                  }
                  items={viewItems()}
                  onSelect={view}
                  align="end"
                />
              </Show>
            </div>
          </div>
          <Show when={!typed() && !onSources()}>
            <Show when={needs().length} fallback={<Show when={vaultSyncEnabled() && loaded() && sourcesIn() && !sources().length}>{<ConnectStrip onConnect={() => setWizard(true)} />}</Show>}>
              <NeedStrip needs={needs()} onFix={fix} onAll={() => setTab("sources")} />
            </Show>
          </Show>

          {/* The count alone is said as it changes, never the whole list (a screen reader would read every row again). */}
          <p class="sr" role="status" aria-live="polite">
            {typed() && loaded() ? t(found().length === 1 ? "settingsInline.catalog.results.one" : "settingsInline.catalog.results.many", { n: String(found().length) }) : ""}
          </p>
          <div id="vt-results" class="vt-results" role="tabpanel" aria-labelledby={`vt-tab-${typed() ? under() : tab()}`} aria-busy={!unread() && !away() && !(onSources() ? sources().length || sourcesIn() : loaded()) ? "true" : undefined}>
            <Show
              when={onSources()}
              fallback={
                <Show
                  when={!unread()}
                  fallback={
                    <div class="vt-none" data-vault="fault" role="alert">
                      <p>{t("settings.vaultList.couldntReadVault")}</p>
                      <Btn onClick={() => void refreshVault(true)}>{t("settings.updates.retry")}</Btn>
                    </div>
                  }
                >
                  <Show when={loaded()} fallback={<Show when={away()}>{<HubAway />}</Show>}>
                    <Show when={found().length} fallback={<Nothing typed={typed()} tab={under()} within={isNarrow() || (!!typed() && under() !== "all")} onAll={everything} onAdd={add} />}>
                      <table class="us-table vt-table" role="table" aria-label={t("settingsInline.detail.vault")} aria-rowcount={found().length}>
                        <Show when={!phone()}>
                          <Heads all={flat().length} chosen={chosen().length} onAll={markAll} from={columns()} />
                        </Show>
                        <For each={drawn()} keyed={(g) => g.id}>
                          {(g) => (
                            <tbody role="rowgroup">
                              <Show when={g().name}>
                                <tr class="vt-g" role="row">
                                  <th role="rowheader" scope="rowgroup">
                                    <button
                                      type="button"
                                      class="vt-g-b"
                                      aria-expanded={g().open ? "true" : "false"}
                                      onClick={() => {
                                        const next = new Set(folded());
                                        if (!next.delete(g().id)) next.add(g().id);
                                        setFolded(next);
                                      }}
                                    >
                                      <Ic i="i-chev" class="u-ic" />
                                      <span class="vt-g-n">{g().name}</span>
                                      <span class="num">{g().total}</span>
                                    </button>
                                  </th>
                                </tr>
                              </Show>
                              <For each={g().lines} keyed={(x) => x.e.name}>
                                {(x) => (
                                  <EntryRow
                                    x={x()}
                                    a={mayUse(x().e)}
                                    sources={sources()}
                                    from={columns()}
                                    marks={!agents() && !!sources().length}
                                    on={marked().has(x().e.name)}
                                    current={props.open === x().e.name}
                                    picking={picking()}
                                    onMark={() => mark(x().e.name)}
                                    onOpen={() => open(x().e.name)}
                                  />
                                )}
                              </For>
                            </tbody>
                          )}
                        </For>
                      </table>
                      <Show when={flat().length > reach() && reach()} keyed>
                        {(n) => <More onSeen={() => setSeen({ of: which(), to: n < STEP ? STEP : n + STEP })} />}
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

        <Show when={!onSources() && (chosen().length || picking())}>
          <BulkBar chosen={chosen()} all={flat().length} allowed={mayUse} onAll={markAll} onTook={unmark} onGone={(names) => !left && props.open && names.includes(props.open) && shut()} onDone={letGo} />
        </Show>

        {/* By its name, not by the entry as last read: the vault read again keeps the panel, and a sheet over it. */}
        <Show when={beside()?.name} keyed>
          {(name) => (
            <aside class="vt-ins u-on-panel" aria-label={entryTitle(beside() ?? { name })}>
              <div class="vt-col">
                <Show when={beside()}>
                  {(e) => (
                    <EntryDetail
                      entry={e()}
                      go={props.go}
                      tools={
                        <>
                          <IconBtn icon="i-up" class="vt-step" label={t("settings.vaultList.previousItem")} disabled={!step(-1)} onClick={() => step(-1)?.()} />
                          <IconBtn icon="i-arrow-d" class="vt-step" label={t("settings.vaultList.nextItem")} disabled={!step(1)} onClick={() => step(1)?.()} />
                          <IconBtn icon="i-x" class="vt-shut" label={t("settingsInline.setupSheet.close")} onClick={shut} />
                        </>
                      }
                    />
                  )}
                </Show>
              </div>
            </aside>
          )}
        </Show>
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
    <div class="um-int-tabs vt-tabs" role="tablist" aria-label={t("settingsInline.detail.vault")} data-scroll-x="" ref={(el) => (strip = el)} onKeyDown={keys} onScroll={fade}>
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

const FIX: Readonly<Record<SourceNeed["act"], string>> = { get credential() { return t("settings.vaultSources.updateCredential"); }, get conflicts() { return t("settings.vaultSources.resolve2"); }, get move() { return t("settingsInline.detail.move2"); }, get review() { return t("settings.vaultSources.review"); } };

/** What needs the owner: one source and its fix, or how many do and the way to them. */
function NeedStrip(props: { needs: SourceNeed[]; onFix: (n: SourceNeed) => void; onAll: () => void }): JSX.Element {
  const one = () => (props.needs.length === 1 ? props.needs[0]! : null);
  return (
    <section class="vt-strip" data-vault="attention" aria-label={t("settings.vaultList.needsAttention")}>
      <Show
        when={one()}
        fallback={
          <>
            <span class="vt-strip-m">
              <For each={props.needs.slice(0, 3)}>{(n) => <ManagerMark provider={n.source.provider} size={28} />}</For>
            </span>
            <span class="vt-strip-t">
              <span class="vt-strip-n">{t("settings.vaultList.sources", { n: props.needs.length })}</span>
              <span class="vt-strip-s fault">{t("settings.vaultList.needAttention")}</span>
            </span>
            <Btn class="vt-strip-b" onClick={props.onAll}>
              {t("settings.vaultSources.review")}
            </Btn>
          </>
        }
      >
        {(n) => (
          <>
            <ManagerMark provider={n().source.provider} size={28} />
            <span class="vt-strip-t">
              <span class="vt-strip-n">{n().source.label}</span>
              <span class="vt-strip-s fault">{syncSaid(n().words)}</span>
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
    <section class="vt-strip" data-vault="connect" aria-label={t("settings.vaultList.connectPasswordManager")}>
      <span class="vt-strip-m">
        <For each={["onepassword", "bitwarden", "proton_pass"] as const}>{(p) => <ManagerMark provider={p} size={28} />}</For>
      </span>
      <span class="vt-strip-t">
        <span class="vt-strip-n">{t("settings.vaultList.bringPasswords")}</span>
        <span class="vt-strip-s">{t("settings.vaultList.syncManagerUse")}</span>
      </span>
      <Btn class="vt-strip-b" onClick={props.onConnect}>
        {t("settingsInline.pillRouter.connect")}
      </Btn>
    </section>
  );
}

const EMPTY: Readonly<Record<VaultTab, { words: string; add?: { kind: SecretKind; label: string } }>> = {
  all: { get words() { return t("settings.vaultList.nothingHereYet"); } },
  passwords: { get words() { return t("settings.vaultList.noPasswords"); }, add: { kind: "password", get label() { return t("settings.vaultList.addPassword"); } } },
  cards: { get words() { return t("settings.vaultList.noCards"); }, add: { kind: "card", get label() { return t("settings.vaultList.addCard"); } } },
  keys: { get words() { return t("settings.vaultList.noKeys"); }, add: { kind: "api_key", get label() { return t("settings.vaultList.addApiKey"); } } },
};
/** Nothing to list: why, and the press that helps. `within`: a tab or a filter holds something back, so all of it is offered. */
function Nothing(props: { typed: string; tab: VaultTab; within: boolean; onAll: () => void; onAdd: (kind: string) => void }): JSX.Element {
  const at = () => EMPTY[props.tab] ?? EMPTY.all;
  return (
    <div class="vt-none" data-vault="none">
      <p>{props.typed ? t("settings.vaultList.noMatches", { typed: props.typed }) : at().words}</p>
      <Show when={props.within} fallback={<Show when={!props.typed && at().add}>{(a) => <Btn onClick={() => props.onAdd(a().kind)}>{a().label}</Btn>}</Show>}>
        <Btn onClick={props.onAll}>{props.typed ? t("settings.vaultList.searchEverything") : t("settings.vaultList.showEverything")}</Btn>
      </Show>
    </div>
  );
}

// ---- The table ----

/** A row's check, or the one over them all: a round box, its press the whole cell. `some`: part of them. */
function Check(props: { on: boolean; some?: boolean; label: string; onChange: () => void }): JSX.Element {
  let box: HTMLInputElement | undefined;
  createEffect(
    () => !!props.some && !props.on,
    (some) => {
      if (box) box.indeterminate = some;
    },
  );
  return (
    <label class="vt-ck" data-on={props.on || props.some ? "" : undefined}>
      <input type="checkbox" ref={(el) => (box = el)} checked={props.on} aria-label={props.label} onChange={() => props.onChange()} />
      <span class="vt-ck-b" aria-hidden="true">
        <Ic i={props.some && !props.on ? "i-minus" : "i-check"} class="u-ic" />
      </span>
    </label>
  );
}

/** The columns' names, each a press that sorts by it, on the rows' own template. */
function Heads(props: { all: number; chosen: number; onAll: () => void; from: boolean }): JSX.Element {
  const Head = (p: { by: SortBy; class: string; children: string }) => (
    <th role="columnheader" scope="col" class={p.class} aria-sort={sort().by === p.by ? (sort().down ? "descending" : "ascending") : undefined}>
      <button type="button" class="vt-h-b" onClick={() => setSort((s) => ({ by: p.by, down: s.by === p.by ? !s.down : false }))}>
        <span>{p.children}</span>
        <Ic i={sort().by === p.by && sort().down ? "i-arrow-d" : "i-up"} class="u-ic" />
      </button>
    </th>
  );
  return (
    <thead role="rowgroup">
      <tr class="vt-h" role="row">
        <td role="cell" class="vt-c-ck">
          <Check on={props.all > 0 && props.chosen === props.all} some={props.chosen > 0} label={t("settings.vaultList.selectAll")} onChange={props.onAll} />
        </td>
        <Head by="name" class="vt-c-name">
          {t("settingsInline.devices.name")}
        </Head>
        <Head by="account" class="vt-c-acc">
          {t("settingsInline.harnesses.account")}
        </Head>
        <th role="columnheader" scope="col" class="vt-c-key">
          {t("settings.vaultList.agentsAsk")}
        </th>
        <Head by="access" class="vt-c-alw">
          {t("settingsInline.detailParts.access")}
        </Head>
        <Show when={props.from}>
          <Head by="source" class="vt-c-src">
            {t("settingsInline.harnesses.source")}
          </Head>
        </Show>
      </tr>
    </thead>
  );
}

/** A synced entry's state where it is not synced and well: a word beside its name. */
const State = (props: { e: VaultEntry }): JSX.Element => <Show when={stateOf(props.e)}>{(w) => <span class={syncStateBad(props.e) ? "vt-r-st fault" : "vt-r-st"}>{w()}</span>}</Show>;

/**
 * Words with a shorter way to say them where their column is narrow (`--vt-w-alw`, vault-list.css): one is drawn, the whole
 * is read out. Three or more named (`long`) are said the short way sooner.
 */
const Fits = (props: { words: string; short: string }): JSX.Element => (
  <Show when={props.short && props.short !== props.words} fallback={props.words}>
    <span class="vt-fit-w" data-long={props.words.split(", ").length > 2 ? "" : undefined}>
      {props.words}
    </span>
    <span class="vt-fit-s">
      <span aria-hidden="true">{props.short}</span>
      <span class="u-sr">{props.words}</span>
    </span>
  </Show>
);

/** One entry: on a desktop and a tablet its facts in the columns; on a phone its mark, two lines, and what is out of the ordinary. */
function EntryRow(props: { x: Line; a: Allowed; sources: VaultSource[]; from: boolean; /** Every source has a mark, so one with none keeps its room. An agent's is a chip, and nothing lines up with that. */ marks: boolean; on: boolean; current: boolean; picking: boolean; onMark: () => void; onOpen: () => void }): JSX.Element {
  const e = () => props.x.e;
  const title = () => entryTitle(e());
  // Its Copy is made as the row is first pointed at or stood on: hundreds of rows are drawn as a letter is typed, and none
  // of theirs is seen till then.
  const [near, setNear] = createSignal(false, { ownedWrite: true });
  const cells = () => (
    <>
      <td role="cell" class={e().kind === "card" ? "vt-c-acc num" : "vt-c-acc"}>
        {e().kind === "card" ? syncSaid(props.x.facts.account) : props.x.facts.account}
      </td>
      <td role="cell" class="vt-c-key">
        <code>{e().name}</code>
        <Show when={near()}>
          <CopyBtn text={e().name} label={t("settings.licenses.copy", { name: e().name })} icon />
        </Show>
      </td>
      <td role="cell" class="vt-c-alw">
        <Show when={props.a.who} fallback={props.a.hidden ? <Fits words={t("settings.vaultList.hiddenProjects")} short={t("settings.vaultList.hidden")} /> : props.a.has ? syncSaid(ACCESS_WORDS.ask_each_time) : ""}>
          <span class="vt-who">
            <Show when={vaultLockOn()}>
              <span class="u-sr">{t("settings.vaultList.paused")}{" "}</span>
            </Show>
            <span class="vt-who-t">
              <Fits words={props.a.who} short={props.a.brief} />
            </span>
            <Show when={props.a.cap}>
              <span class="num">{props.a.cap}</span>
            </Show>
            <Show when={vaultLockOn()}>
              <Ic i="i-pause" class="u-ic" />
            </Show>
          </span>
        </Show>
      </td>
      <Show when={props.from}>
        <td role="cell" class="vt-c-src">
          <Show when={agentMade(e())} fallback={<Show when={vaultSyncEnabled() && fromManager(e()) && e().provider} fallback={<Show when={props.marks}>{<span class="vt-gl" aria-hidden="true" />}</Show>}>{(p) => <ManagerGlyph provider={p()} />}</Show>}>
            <AuthorChip by="agent" />
          </Show>
          <span class="vt-src-t">{props.x.from}</span>
        </td>
      </Show>
    </>
  );
  return (
    <tr class="vt-r" role="row" data-secret={e().name} data-sync={vaultSyncEnabled() ? e().sync_state : undefined} data-on={props.on ? "" : undefined} aria-current={props.current ? "true" : undefined} onPointerEnter={(p) => p.pointerType === "mouse" && setNear(true)} onFocusIn={() => setNear(true)}>
      <Show when={!phone() || props.picking}>
        <td role="cell" class="vt-c-ck">
          <Check on={props.on} label={t("settings.vaultList.select", { title: title() })} onChange={props.onMark} />
        </td>
      </Show>
      <th role="rowheader" scope="row" class="vt-c-name">
        <button type="button" class="vt-r-b" data-detail-key={`vault:${e().name}`} onClick={() => (props.picking ? props.onMark() : props.onOpen())}>
          <Show
            when={phone()}
            fallback={
              <>
                <EntryMark entry={e()} size={28} />
                <span class="vi-t vt-name-n">{title()}</span>
              </>
            }
          >
            <VaultItem e={e()} size={36} tag={agentMade(e()) ? t("settings.vaultList.agent", { from: props.x.from }) : undefined} />
          </Show>
          <State e={e()} />
          <Show when={phone()}>
            <span class="vt-r-e">
              <Show when={props.a.who || props.a.hidden}>
                <span class="vt-r-a">{props.a.who ? (vaultLockOn() ? t("settingsInline.projectPage.paused") : t("settings.vaultList.always")) : t("settings.vaultList.hidden")}</span>
              </Show>
              <Show when={props.from}>
                <span class="vt-r-src">
                  <FromMark e={e()} sources={props.sources} />
                </span>
              </Show>
            </span>
          </Show>
        </button>
      </th>
      <Show when={!phone()}>{cells()}</Show>
    </tr>
  );
}

/** The end of what is drawn, while there is more: seen from a screen away, it draws on. */
function More(props: { onSeen: () => void }): JSX.Element {
  let el: HTMLDivElement | undefined;
  let io: IntersectionObserver | undefined;
  onSettled(() => {
    if (!el) return;
    const scrolls = (x: HTMLElement | null): HTMLElement | null => (!x ? null : /auto|scroll/.test(getComputedStyle(x).overflowY) ? x : scrolls(x.parentElement));
    io = new IntersectionObserver((seen) => seen.some((s) => s.isIntersecting) && props.onSeen(), { root: scrolls(el.parentElement), rootMargin: "800px 0px" });
    io.observe(el);
  });
  onCleanup(() => io?.disconnect());
  return <div class="vt-more" aria-hidden="true" ref={(x) => (el = x)} />;
}

/** What became of a run through several: those the hub took, why the first it did not was refused, why the run stopped short. */
interface Ran {
  took: string[];
  why: string;
  over: string;
}
/** Grants on their way at once. Items are deleted one at a time, so Cancel stops at the one that is out. */
const GRANTS_AT_ONCE = 6;

/**
 * What is done to all that are picked: whether the Assistant asks each time, for those that have a grant (a card, a login);
 * and Delete, only where every one is the owner's own, as a synced one is deleted in its manager. Whose grant it is and how
 * many of those picked have one stand over the presses at every width.
 *
 * Both are a run through a list (`each`): what is not yet sent stays unsent once it is cancelled, the bar is left (its page,
 * its tab, the vault locked), the hub is another one or the line is down. What was done, and why no more, is always said.
 * Those done are let go of; those not done stay picked.
 */
function BulkBar(props: { chosen: VaultEntry[]; all: number; allowed: (e: VaultEntry) => Allowed; onAll: () => void; /** Done with: no longer picked. */ onTook: (names: readonly string[]) => void; /** Deleted. */ onGone: (names: readonly string[]) => void; onDone: () => void }): JSX.Element {
  const m = useModel();
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [asking, setAsking] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  /** What a delete under way set out to delete: its dialog keeps its words as they go. */
  const [deleting, setDeleting] = createSignal<readonly VaultEntry[]>([], { ownedWrite: true });
  // The run under way, and why it is to stop. Beside `busy`, whose new value is read only once its update has run: a second
  // press in the same moment starts nothing.
  let run: { over: string } | null = null;
  let left = false;
  const stop = (over: string) => {
    if (run && !run.over) run.over = over;
  };
  onCleanup(() => {
    left = true;
    stop("stopped");
  });
  onCleanup(onHubSwitch(() => stop(t("settings.vaultList.hubChanged"))));
  // One that is out as the line drops is sent again on the next, and answered: nothing after it is, once it is back.
  createEffect(
    () => status()?.line === "open",
    (up) => {
      if (!up) stop(t("settings.vaultList.connectionLost"));
    },
  );
  /** Does `one` to each of `list`, `lanes` at once, each as the vault has it when its turn comes. `not`: why the run stops at it. */
  const each = async (list: readonly VaultEntry[], lanes: number, one: (e: VaultEntry) => Promise<Wrote>, not: (e: VaultEntry) => string = () => ""): Promise<Ran> => {
    const mine = (run = { over: "" });
    setBusy(true);
    const took: string[] = [];
    let no = "";
    let next = 0;
    const lane = async () => {
      while (next < list.length) {
        if (!mine.over && !lineUp()) mine.over = t("settings.vaultList.connectionLost");
        if (mine.over) return;
        const was = list[next]!;
        const e = untrack(vaultEntries)?.find((x) => x.name === was.name) ?? was;
        const bar = not(e);
        if (bar) return void (mine.over = bar);
        next++;
        const said = await one(e);
        if (said === true) took.push(e.name);
        else if (said && !no) no = said;
      }
    };
    await Promise.all(Array.from({ length: Math.min(lanes, list.length) }, lane));
    run = null;
    // Left because the vault locked under it: that is why.
    return { took, why: no, over: mine.over === "stopped" && untrack(vaultShut) ? t("settings.vaultList.vaultLocked") : mine.over };
  };
  /** Fewer than all: how many, and why no more. */
  const short = (ran: Ran, of: number, done: string) => toast({ text: [t("settings.vaultList.of", { n: ran.took.length, of, done }), ran.over].filter(Boolean).join(factComma()), tone: "fault" });

  const grantable = () => props.chosen.filter((e) => props.allowed(e).assistant);
  const grant = async (mode: PolicyMode) => {
    if (busy() || run) return;
    if (!lineUp()) return void toast({ text: noLine(), tone: "fault" });
    const list = grantable();
    // Each made to the policy as it stands when its turn comes, as a change on its own page is (`vaultWrites.ts`).
    const ran = await each(list, GRANTS_AT_ONCE, (e) =>
      editPolicy(e.name, () => (m.workspace() ? policyStanding(m.workspace(), e.name, e.kind === "card" ? null : (e.source_id ?? null)) : null), (p) => ({ ...p, assistant: { ...p.assistant, mode } })),
    );
    setBusy(false);
    const words = syncSaid(ACCESS_WORDS[mode]);
    if (ran.took.length === list.length) {
      toast({ text: t(mode === "blanket" && untrack(vaultLockOn) ? "settings.vaultList.setPaused" : "settings.vaultList.setTo", { n: list.length, words }) });
      if (!left) props.onDone();
      return;
    }
    if (!left) props.onTook(ran.took);
    if (!ran.took.length && !ran.over && ran.why) return void toast({ text: ran.why, tone: "fault" });
    short(ran, list.length, t("settings.vaultList.set", { words }));
  };

  /** The owner's own among them: one that came to be synced while it was picked is deleted in its manager. */
  const own = () => props.chosen.filter((e) => !e.source_id);
  createEffect(
    () => asking() && !busy() && !own().length,
    (none) => {
      if (none) setAsking(false);
    },
  );
  const cancel = () => {
    stop("cancelled");
    setAsking(false);
    setWhy("");
  };
  const del = async () => {
    if (busy() || run) return;
    if (!lineUp()) return void setWhy(noLine());
    const list = own();
    if (!list.length) return void setAsking(false);
    setWhy("");
    setDeleting(list);
    const ran = await each(
      list,
      1,
      async (e) => {
        try {
          const a = await vaultSend("secret.delete", { name: e.name }).answer;
          return a.ok || plainWords(String((a as { reason?: unknown }).reason ?? ""), t("settings.skills.notDeleted")) || t("settings.skills.notDeleted");
        } catch {
          return t("settings.skills.notDeleted");
        }
      },
      (e) => (e.source_id ? t("settings.vaultList.syncedNow", { entryTitle: entryTitle(e) }) : ""),
    );
    // Gone from the list only once that is read again (with the line down, as one opens). The address goes first, so it is
    // never one that is not found.
    if (ran.over !== "hub changed") {
      props.onGone(ran.took);
      const read = refreshVault(true);
      if (lineUp()) await read;
    }
    if (!left) {
      setBusy(false);
      setAsking(false);
    }
    if (ran.took.length < list.length) {
      if (!left) props.onTook(ran.took);
      return void short(ran, list.length, "deleted");
    }
    toast({ text: t("settings.skills.deleted", { n: list.length }) });
    if (!left) props.onDone();
  };
  const going = () => (busy() && deleting().length ? deleting() : own());
  const many = () => going().length;
  /** One whose sync could not be read may still be in its manager, and come back: said of those alone. */
  const lead = () => {
    const back = going().filter((e) => e.provenance_unread);
    if (!back.length) return t("settings.vaultList.theyLeaveVaultTheirPermissions");
    if (back.length < many()) return t("settings.vaultList.theyLeaveVaultSomeMayReturn");
    return back.length === 1 ? leavesUnread(back[0]!) : t("settings.vaultList.theyLeaveVaultMayReturn");
  };
  return (
    <>
      <div class="vt-bulk-at">
        <div class="vt-bulk" role="toolbar" aria-label={t("settings.vaultList.selectedItems")} aria-busy={busy() ? "true" : undefined}>
          <bdi class="vt-bulk-n num">{t("settings.vaultList.selected", { n: props.chosen.length })}</bdi>
          <Show when={phone()}>
            <Btn kind="quiet" class="vt-bulk-all" onClick={props.onAll}>
              {props.all > 0 && props.chosen.length === props.all ? t("settings.vaultList.selectNone") : t("settings.vaultList.selectAll")}
            </Btn>
          </Show>
          <Show when={grantable().length}>
            <span class="vt-bulk-g" role="group" aria-label={t("settings.vaultList.personalAssistant")}>
              <span class="vt-bulk-k">
                <span>{t("settings.vaultList.personalAssistant")}</span>
                <Show when={grantable().length < props.chosen.length}>
                  <span class="num">{t("settings.updates.of", { n: grantable().length, n2: props.chosen.length })}</span>
                </Show>
              </span>
              <Btn aria-disabled={busy() ? "true" : undefined} onClick={() => void grant("ask_each_time")}>
                {syncSaid(ACCESS_WORDS.ask_each_time)}
              </Btn>
              {/* While a Vault password is on it is kept and does nothing, as on an item's own page (`PausedRow`). */}
              <Btn icon={vaultLockOn() ? "i-pause" : undefined} class="vt-bulk-free" aria-label={vaultLockOn() ? t("settings.vaultList.paused2", { blanket: syncSaid(ACCESS_WORDS.blanket) }) : undefined} title={vaultLockOn() ? t("settings.vaultList.vaultPassword") : undefined} aria-disabled={busy() ? "true" : undefined} onClick={() => void grant("blanket")}>
                {syncSaid(ACCESS_WORDS.blanket)}
              </Btn>
            </span>
          </Show>
          <Show when={props.chosen.length && props.chosen.every((e) => !e.source_id)}>
            <Btn kind="danger" class="vt-bulk-d" aria-disabled={busy() ? "true" : undefined} onClick={() => !busy() && setAsking(true)}>
              {t("settings.skills.delete3")}
            </Btn>
          </Show>
          <IconBtn icon="i-x" class="vt-bulk-x" label={t("settings.vaultList.clearSelection")} onClick={props.onDone} />
        </div>
      </div>
      <Confirm
        open={asking()}
        title={t(many() === 1 ? "settings.vaultList.deleteItems.one" : "settings.vaultList.deleteItems.many", { many: many() })}
        lead={lead()}
        ok={t("settings.skills.delete3")}
        danger
        busy={busy()}
        why={why()}
        onOk={() => void del()}
        onCancel={cancel}
      />
    </>
  );
}

// ---- The password managers ----

/** The password managers: where each syncs from, how much it holds, when it last did, how it stands. */
function SourceLedger(props: { sources: VaultSource[]; needs: SourceNeed[]; now: number; go: GoTo; onAdd: () => void }): JSX.Element {
  const { nameOf } = useOwnerMachines();
  const need = (s: VaultSource) => props.needs.find((n) => n.source.id === s.id);
  const state = (s: VaultSource) => syncSaid(need(s)?.words ?? HEALTH_WORDS[sourceHealth(s)]);
  const last = (s: VaultSource) => syncSaid(lastSyncWords(s.status.last_pull_at, props.now));
  const open = (s: VaultSource) => props.go("vault", ["sources", s.id]);
  return (
    <Show
      when={props.sources.length}
      fallback={
        <div class="vt-none vt-none-src" data-vault="none">
          <span class="vt-strip-m">
            <For each={["onepassword", "bitwarden", "proton_pass", "keepassxc"] as const}>{(p) => <ManagerMark provider={p} size={36} />}</For>
          </span>
          <p>{t("settings.vaultList.noPasswordManagerConnected")}</p>
          <Btn kind="pri" onClick={props.onAdd}>
            {t("settingsInline.pillRouter.connect")}
          </Btn>
        </div>
      }
    >
      <Show
        when={!phone()}
        fallback={
          <LRows label={t("settings.multiSource.sources")} class="vt-rows">
            <For each={props.sources} keyed={(s) => s.id}>
              {(s) => (
                <LRow
                  lead={<ManagerMark provider={s().provider} size={36} />}
                  name={s().label}
                  line={
                    <span class="vt-pl">
                      <span>{t(s().status.item_count === 1 ? "settings.vaultList.items.one" : "settings.vaultList.items.many", { itemCount: String(s().status.item_count) })}</span>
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
        <table class="us-table vt-table-src" aria-label={t("settings.multiSource.sources")}>
          <thead>
            <tr>
              <th scope="col">{t("settingsInline.devices.name")}</th>
              <th scope="col" class="vt-c-from">
                {t("settings.vaultList.syncs")}
              </th>
              <th scope="col" class="vt-c-n num">
                {t("settings.vaultSources.items")}
              </th>
              <th scope="col" class="vt-c-last">
                {t("settings.vaultSources.lastSync")}
              </th>
              <th scope="col" class="vt-c-st">
                {t("settingsInline.updates.status")}
              </th>
              <td class="end" />
            </tr>
          </thead>
          <tbody>
            <For each={props.sources} keyed={(s) => s.id}>
              {(s) => (
                <tr data-source={s().id}>
                  <th scope="row">
                    <button type="button" class="us-table-b vt-name" data-detail-key={`vault:src:${s().id}`} aria-label={`${s().label}${factComma()}${state(s())}`} onClick={() => open(s())}>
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
          {t("settings.vaultList.connectPasswordManager")}
        </Btn>
      </LActs>
    </Show>
  );
}
