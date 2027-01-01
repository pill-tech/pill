// Settings → Integrations, the area's first page (INTEGRATIONS_UNIFIED_SPEC 5.1, 5.2; Direction C, waves/active #19564).
//
// A wide, cardless ledger (1040px). The search and Add custom plugin first, side by side, so both are in sight on a
// phone however much is connected; then one row of tabs: Added first while anything is (and not there at all
// while nothing is), then the eight categories. Under them the one panel: what is connected and whether it is working,
// in one table of built-ins, the member's plugins and the custom connections made before Wave B, what needs the member
// first (and a connection whose integration has left the catalog or is held back from it, with its Disconnect: it has
// no page to do it from); or a category's shelf, its groups under hairline heads in two balanced columns. What is typed
// puts the tabs and the panel away and lists what it finds; emptying it brings them back as they were. The search and
// the chosen tab outlive the page, so a member who opens an integration and comes back finds both as they left them.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useRows } from "../../sync";
import { hasFeature } from "../../features";
import { Ic, str } from "../../ui";
import { Btn, Confirm, Search, phone, toast } from "../../kit";
import { doneToast, whySays } from "./lateAnswer";
import { LPage, LRow, LRows } from "../DetailParts";
import { connHealth, runsOnLabel } from "../connections";
import { gitLabel, gitReason, gitRows } from "../Git";
import type { GoTo } from "../areaPage";
import type { Backend } from "./catalog";
import { placesUsing, usePlaces } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { browserOnline, disconnect, disconnectAll, integrationRows, leftAfter, useCatalog, useListsPlugins, useMachines, usePlugins, useShipped } from "./api";
import type { CatalogList } from "./api";
import { CATEGORIES, FIRST_CATEGORY, HOSTED_SERVER, REMOVED, UNLISTED, YOUR_SERVER, cap, catalogId, categoryOf, count, entryOf, findableEntry, findablePlugin, findableRemoved, health, inCategory, liveRoutine, listedMachine, pagelessName, pluginHealth, profilesSay, removedHosts, removedLead, removedLeft, removedOf, resultsSay, retiredName, runsOn, said, search, triggerIn, triggersSay, unlistedOf, STATUS_WORD, statusHint, statusShort, withReason, backendsProfilesSay, backendsRunOn, foldBackends, isUnifiedChild, namedApart, profileMachine, profilesNow, shownProfiles, unifiedChildrenOf } from "./catalog";
import { StopsRows, UNHEARD_HOST, hostsIn, routineNames, routinesUsing, stopsWith } from "./Detail";
import type { StopGroup } from "./Detail";
import { CatRow, IntegrationIcon, RowTitle } from "./parts";
import type { IconKind } from "./parts";
import type { AccessPolicyRow, CategoryId, ConnectionRow, Entry, Health, Machine, PluginRow, ProfileRow, Tier } from "./types";
import "../../i18n/catalogs/en/settings";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { factComma } from "../commas";

// ------------------------------------------------------------------ what outlives the page

/** A tab of the first page: Added (its id `connected`), or one of the eight categories. */
export type TabId = "connected" | CategoryId;

const [query, setQuery] = createSignal("", { ownedWrite: true });
const [chosen, setChosen] = createSignal<TabId>(FIRST_CATEGORY, { ownedWrite: true });
/** Whether the member chose a tab (a press, an arrow key, a category's address): until then Added leads. */
const [userPicked, setUserPicked] = createSignal(false, { ownedWrite: true });

/**
 * The tab shown: until the member picks one, Connected while anything is connected, else the first category. Connected
 * once picked, and then emptied (the last one removed), falls back to the first category: its tab is gone.
 */
export function activeTabOf(picked: boolean, tab: TabId, connected: number): TabId {
  if (!picked) return connected > 0 ? "connected" : FIRST_CATEGORY;
  if (tab === "connected" && connected === 0) return FIRST_CATEGORY;
  return tab;
}

/** A tab the member chose: kept for the page's next visit. */
function pickTab(id: TabId) {
  setChosen(id);
  setUserPicked(true);
}

/** `…/all/<category>`: that category chosen on the first page, the search emptied. False for a category not there. */
export function chooseCategory(id: string | undefined): boolean {
  const c = categoryOf(id);
  if (!c) return false;
  pickTab(c.id);
  setQuery("");
  return true;
}

// ------------------------------------------------------------------ what is connected

/**
 * A legacy Git account's state, as its own page says it: Connected, Needs attention when it is failing, with why (a fault,
 * so it sorts first and the sidebar's count of it is seen here), or Disconnected while it is not checked yet.
 */
export function gitState(g: Row): Health {
  if (g.state === "failing") return { word: STATUS_WORD.attention, fault: true, why: "", status: gitReason(g.reason) };
  // Not checked yet: listed, never counted as connected (`readyHealth`).
  return g.state === "ok" ? { word: STATUS_WORD.connected, fault: false, why: "" } : { word: STATUS_WORD.disconnected, fault: false, why: "", status: t("settingsInline.harnesses.notCheckedYet"), notYet: true };
}

/**
 * The Git accounts made before Wave B that no profile has taken over yet (a profile's `git_config.legacy_git_account`
 * names the one it migrated, or the member's own it moved onto): once the hub moves them, none is left to show twice.
 * Given the `catalog`, only a profile whose integration the catalog has hides its account: one moved onto a forge it
 * lacks (an Other forge's `git` profile, which `builtInStates` drops) stays listed, with its own state, never hidden.
 */
export function gitLeft(accounts: readonly Row[], profiles: readonly ProfileRow[], catalog?: readonly Entry[]): Row[] {
  const shown = catalog ? profiles.filter((p) => !!entryOf(catalog, p.integration_id)) : profiles;
  const taken = new Set(shown.map((p) => str(p.git_config?.legacy_git_account)).filter(Boolean));
  return accounts.filter((g) => !taken.has(str(g.id)));
}

/** One row of the Connected table: a built-in's connection, a plugin, a custom connection or a Git account from before Wave B. */
export interface ConnectedRow {
  key: string;
  name: string;
  /** Custom (`plugin`) for a member's plugin and a custom connection from before Wave B; a built-in's own tier. */
  tier?: Tier;
  /** Its icon: a custom plugin's own (`svg`), a built-in's by its catalog id, else the glyph of its kind. */
  icon: { id?: string; kind?: IconKind; svg?: string };
  profiles: string;
  on: string;
  triggers: string;
  state: Health;
  /** Its page, under `…/integrations`. */
  path: string[];
  /** Its connection, where its integration has left the catalog or is held back from it: no page to open, so its row disconnects it. */
  removed?: ConnectionRow;
}

/** The profiles of one connection (the record keys them by the catalog id or the manifest's). */
const profilesFor = (all: readonly ProfileRow[], k: ConnectionRow, e: Entry): ProfileRow[] => all.filter((p) => p.integration_id === k.integration_id || p.integration_id === e.id || p.integration_id === e.manifestId);

/**
 * Each built-in connection the catalog knows, with its entry, profiles and state; one shown under another (Dia under
 * Your Browser) folded into it, so the pair is one row, one state (their worst) and one count (`foldBackends`).
 * `machinesLoaded` as `health` reads it.
 */
export function builtInStates(catalog: readonly Entry[], connections: readonly ConnectionRow[], profiles: readonly ProfileRow[], machines: readonly Machine[], now = Date.now(), perLease = hasFeature("vault_lease"), machinesLoaded = true) {
  const each = connections.flatMap((k): Backend[] => {
    const e = entryOf(catalog, k.integration_id);
    if (!e) return [];
    const ps = shownProfiles(e.id, profilesNow(e, k, profilesFor(profiles, k, e), machines));
    const named = namedApart(ps, (p) => listedMachine(machines, profileMachine(k, p), machinesLoaded));
    return [{ e, k, ps, named, state: health(e, k, named, machines, now, (p) => browserOnline(e.id, p), perLease, machinesLoaded) }];
  });
  return foldBackends(catalog, each);
}

/** A built-in's Connected row: one backend's own words, or several folded into one entry's (Your Browser and Dia). */
function builtInRow(x: ReturnType<typeof builtInStates>[number], m: readonly Machine[], triggers: string, loaded: boolean): ConnectedRow {
  const { e, k, ps, state, members } = x;
  const folded = unifiedChildrenOf(e.id).length > 0;
  const profiles = folded ? backendsProfilesSay(members) : ps.length ? profilesSay(ps) : "";
  const on = folded ? backendsRunOn(members, m, loaded) : runsOn(e, k, ps, m, loaded);
  return { key: `int:${e.id}`, name: e.name, tier: e.tier, icon: { id: e.id }, profiles, on, triggers, state, path: [e.id] };
}

/** The catalog once the hub's own answer is in it: before then what it lacks may only not have been said yet. */
const saidBy = (catalog: CatalogList): Entry[] | undefined => (catalog.loaded() ? catalog() : undefined);

/**
 * The states the Settings sidebar counts (2): every built-in connection's, one whose integration has left the catalog
 * or is held back from it among them, and every plugin's. The custom connections from before Wave B are counted by
 * `integrationsWaiting` as they always were.
 */
export function waveStates(): Health[] {
  const r = integrationRows();
  const machines = useMachines();
  const m = machines();
  const loaded = machines.loaded();
  const catalog = useCatalog();
  return [...builtInStates(catalog(), r.connections(), r.profiles(), m, undefined, undefined, loaded).map((x) => x.state), ...usePlugins()().map((p) => pluginHealth(p, m, loaded)), ...unlistedOf(r.connections(), saidBy(catalog)).map(() => UNLISTED), ...removedOf(r.connections(), useShipped()()).map(() => REMOVED)];
}

/** The row of a connection whose integration has left the catalog. */
export function removedRow(k: ConnectionRow, all: readonly ProfileRow[], machines: readonly Machine[], loaded = true): ConnectedRow {
  const ps = all.filter((p) => p.integration_id === k.integration_id);
  const on = said(removedHosts(k, ps).on.map((id) => listedMachine(machines, id, loaded)).filter(Boolean), "machines");
  return { key: `gone:${k.id}`, name: retiredName(k.integration_id), icon: { kind: "retired" }, profiles: ps.length ? profilesSay(ps) : "", on, triggers: "", state: REMOVED, path: [], removed: k };
}

/**
 * The row of a connection made before its built-in was held back (`unlistedOf`): its own name and icon, and where it
 * runs when called, since it still can be.
 */
export function unlistedRow({ k, e }: { k: ConnectionRow; e: Entry }, all: readonly ProfileRow[], machines: readonly Machine[], routines: readonly Row[], places: readonly PlaceRef[], loaded = true): ConnectedRow {
  const ps = all.filter((p) => p.integration_id === k.integration_id);
  return { key: `gone:${k.id}`, name: e.name, icon: { id: e.id }, profiles: ps.length ? profilesSay(ps) : "", on: runsOn(e, k, ps, machines, loaded), triggers: triggersSay(e, triggersUsed(routines, e, places)), state: UNLISTED, path: [], removed: k };
}

/** The triggers of `e` its live routines (`liveRoutine`, in `places`) use, by trigger id, each once however many it sets off. */
export const triggersUsed = (routines: readonly Row[], e: Pick<Entry, "id" | "manifestId">, places: ReadonlyArray<Pick<PlaceRef, "key">>): string[] => [
  ...new Set(routines.filter((r) => liveRoutine(r, places)).flatMap((r) => triggerIn(r, e) ?? [])),
];

/** The Added list's groups: what needs the member, what works, what is not connected; one with no page of its own (`removed`) after them all. */
export const stateRank = (h: Pick<Health, "word">): number => {
  const at = [STATUS_WORD.attention, STATUS_WORD.connected, STATUS_WORD.disconnected].indexOf(h.word);
  return at < 0 ? 3 : at;
};

function useConnected() {
  const catalog = useCatalog();
  const plugins = usePlugins();
  const machines = useMachines();
  const shipped = useShipped();
  const places = usePlaces();
  const r = integrationRows();
  const routines = useRows("routine", () => ({ kind: "routine", order: [{ field: "name" }] }));
  const nodes = useRows("node", () => ({ kind: "node" }));
  const git = gitRows();
  const rows = createMemo((): ConnectedRow[] => {
    const m = machines();
    const here = machines.loaded();
    const built = builtInStates(catalog(), r.connections(), r.profiles(), m, undefined, undefined, here).map((x): ConnectedRow => builtInRow(x, m, triggersSay(x.e, triggersUsed(routines(), x.e, places())), here));
    const own = plugins().map((p): ConnectedRow => ({ key: `plugin:${p.id}`, name: p.name, tier: "plugin", icon: { kind: "plugin", ...(p.iconSvg ? { svg: p.iconSvg } : {}) }, profiles: "", on: p.node ? listedMachine(m, p.node, here) : "", triggers: "", state: pluginHealth(p, m, here), path: ["plugins", p.id] }));
    const legacy = r.legacy().map((c): ConnectedRow => {
      const l = connHealth(c);
      // A custom connection is the member's own, as a plugin is: Custom too.
      return { key: `con:${str(c.id)}`, name: str(c.name), tier: "plugin", icon: { kind: "legacy" }, profiles: "", on: runsOnLabel(c, nodes()), triggers: "", state: { word: l.word, fault: !!l.bad, why: l.line, ...(l.notYet ? { notYet: true } : {}) }, path: [str(c.id)] };
    });
    const accounts = gitLeft(git.accounts(), r.profiles(), catalog()).map((g): ConnectedRow => ({ key: `git:${str(g.id)}`, name: gitLabel(g), icon: { kind: "git" }, profiles: t("settingsInline.git.gitAccount"), on: "", triggers: "", state: gitState(g), path: ["git", str(g.id)] }));
    const unlisted = unlistedOf(r.connections(), saidBy(catalog)).map((x) => unlistedRow(x, r.profiles(), m, routines(), places(), here));
    const removed = removedOf(r.connections(), shipped()).map((k) => removedRow(k, r.profiles(), m, here));
    // Grouped by state, what needs the member first; in a group, the order they were read in.
    return [...built, ...own, ...legacy, ...accounts, ...unlisted, ...removed].map((x, i) => ({ x, i })).sort((a, b) => stateRank(a.x.state) - stateRank(b.x.state) || a.i - b.i).map(({ x }) => x);
  });
  /** Each built-in's state on its catalog row, by catalog id. */
  const states = createMemo(() => new Map(builtInStates(catalog(), r.connections(), r.profiles(), machines(), undefined, undefined, machines.loaded()).map((x) => [x.e.id, x.state] as const)));
  const loaded = () => r.loaded() && r.legacyLoaded() && git.loaded();
  return { catalog, plugins, machines, routines, rows, states, loaded };
}

/**
 * A Connected row's second line on a phone: "Work and Personal, on Mac Studio"; a plugin "On Mac mini". Profiles keep
 * their own case (a Git login "dev-sam" stays as it is); only "On" is capitalized, where no profile comes before it. A
 * machine's own words keep their case ("Mac Studio"), as a server's address does; "Any machine", "Your server" and
 * "Hosted server" are phrases, so they read "on any machine", "on your server" and "on a hosted server". A profile named
 * after its machine (Docker's "Mac Studio") is said once: "On Mac Studio". A hosted server's row says its profiles alone:
 * its address is on its page, and would wrap the line here.
 */
export function connectedSecond(r: Pick<ConnectedRow, "profiles" | "on" | "tier">): string {
  if (r.tier === "remote" && r.profiles) return r.profiles;
  const on = r.on === HOSTED_SERVER() ? t("settings.area.hostedServer") : r.on === YOUR_SERVER() || /^Any /.test(r.on) ? r.on.charAt(0).toLowerCase() + r.on.slice(1) : r.on;
  const profiles = r.profiles && r.profiles !== r.on ? r.profiles : "";
  const where = on ? t("settings.area.on", { on }) : "";
  return profiles ? [profiles, where].filter(Boolean).join(factComma()) : cap(where);
}

/**
 * That line with its state's reason. The reason takes the machine's place ("Work, signed out"), so the line stays short and
 * no machine's name is cut in two; the machine is on its page. Where the machine is what does not answer, it stays.
 */
export function phoneLine(r: Pick<ConnectedRow, "profiles" | "on" | "state" | "tier">): string {
  const why = statusShort(r.state);
  return withReason(connectedSecond(!why || why.startsWith(t("settingsInline.catalog.notAnswering")) ? r : { profiles: r.profiles, on: "" }), why);
}

/** The Disconnect a row with no page to open ends with. */
function LeaveBtn(props: { row: ConnectedRow; leave: (k: ConnectionRow) => void }): JSX.Element {
  return (
    <Btn aria-label={t("settingsInline.area.disconnect", { name: props.row.name })} aria-haspopup="dialog" onClick={() => props.leave(props.row.removed!)}>
      {t("settingsInline.agentManagedSandboxes.disconnect2")}
    </Btn>
  );
}

/** Such a row among what a search finds: its state under its name, and its Disconnect. */
function RemovedLine(props: { row: ConnectedRow; leave: (k: ConnectionRow) => void }): JSX.Element {
  return <LRow class="um-int-row" lead={<IntegrationIcon id={props.row.icon.id} kind={props.row.icon.kind} />} name={<RowTitle name={props.row.name} />} line={props.row.state.word} end={<LeaveBtn row={props.row} leave={props.leave} />} detailKey={props.row.key} />;
}

/**
 * The Connected table: each row's icon, its name with its tier chip, its profiles, where it runs, its triggers (a
 * column only while any row has one) and its state, why it is so on hover; fewer columns in a narrow column
 * (integrations.css), never the chip. The kit's rows on a phone, each with its icon, its chip and its reason in its
 * second line. A row with no page (`ConnectedRow.removed`) opens nothing: it ends with its Disconnect (on a phone its
 * state is its second line, which leaves the button its room).
 */
function ConnectedTable(props: { rows: ConnectedRow[]; open: (path: string[]) => void; leave: (k: ConnectionRow) => void }): JSX.Element {
  // No routine uses a trigger of any of them: the column would be empty, so it is not drawn.
  const triggers = () => !props.rows.every((r) => !r.triggers);
  return (
    <Show
      when={!phone()}
      fallback={
        <LRows label={t("settings.area.addedIntegrations")} class="um-int-conn-rows">
          <For each={props.rows} keyed={(r) => r.key}>
            {(r) => (
              <LRow
                class="um-int-row"
                lead={<IntegrationIcon id={r().icon.id} kind={r().icon.kind} svg={r().icon.svg} size={28} />}
                name={<RowTitle name={r().name} tier={r().tier} />}
                line={(r().removed ? r().state.word : phoneLine(r())) || undefined}
                value={r().removed ? undefined : r().state.word || undefined}
                fault={r().state.fault}
                end={r().removed ? <LeaveBtn row={r()} leave={props.leave} /> : undefined}
                onOpen={r().removed ? undefined : () => props.open(r().path)}
                detailKey={r().key}
              />
            )}
          </For>
        </LRows>
      }
    >
      <div class="um-int-conn">
        <table class="us-table" aria-label={t("settings.area.addedIntegrations")}>
          <thead>
            <tr>
              <th scope="col">{t("settingsInline.integrations.integration")}</th>
              <th scope="col" class="um-int-c-prof">
                {t("settingsInline.detail.profiles")}
              </th>
              <th scope="col" class="um-int-c-on">
                {t("settingsInline.channels.runs")}
              </th>
              <Show when={triggers()}>
                <th scope="col" class="um-int-c-trig">
                  {t("settingsInline.detail.triggers")}
                </th>
              </Show>
              <th scope="col" class="um-int-c-st">
                {t("settingsInline.updates.status")}
              </th>
              <td class="end" />
            </tr>
          </thead>
          <tbody>
            <For each={props.rows} keyed={(r) => r.key}>
              {(r) => (
                // The name's press covers the whole row (.us-table-b::after), so the hover is the row's: a title on the
                // state's cell alone would never show.
                <tr title={statusHint(r().state) || undefined}>
                  <th scope="row">
                    <Show
                      when={!r().removed}
                      fallback={
                        <span class="um-int-still">
                          <IntegrationIcon id={r().icon.id} kind={r().icon.kind} size={26} />
                          <RowTitle name={r().name} />
                        </span>
                      }
                    >
                      <button type="button" class="us-table-b" data-detail-key={r().key} onClick={() => props.open(r().path)}>
                        <IntegrationIcon id={r().icon.id} kind={r().icon.kind} svg={r().icon.svg} size={26} />
                        <RowTitle name={r().name} tier={r().tier} />
                      </button>
                    </Show>
                  </th>
                  <td class="um-int-c-prof">{r().profiles}</td>
                  <td class="um-int-c-on">{r().on}</td>
                  <Show when={triggers()}>
                    <td class="um-int-c-trig">{r().triggers}</td>
                  </Show>
                  {/* A retired row's word and its Disconnect share the last two cells: in the chevrons' own cell the
                      button would take its width from every row's name. */}
                  <Show
                    when={r().removed}
                    fallback={
                      <>
                        <td class={r().state.fault ? "um-int-c-st fault" : "um-int-c-st"}>{r().state.word}</td>
                        <td class="end">
                          <Ic i="i-chev" class="ic s" />
                        </td>
                      </>
                    }
                  >
                    <td class="um-int-c-do" colspan="2">
                      <span class="um-int-do">
                        <span class="um-int-do-w">{r().state.word}</span>
                        <LeaveBtn row={r()} leave={props.leave} />
                      </span>
                    </td>
                  </Show>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </Show>
  );
}

// ------------------------------------------------------------------ rows

/**
 * A plugin's row (5.2): the plugin's glyph, its name with Custom after it (always: a fault or a search's other name
 * never puts it away), and at its end its fault's word, or `by`, the other name a search found it by.
 */
function PluginLine(props: { plugin: PluginRow; by?: string; onOpen: () => void }): JSX.Element {
  const machines = useMachines();
  const s = () => pluginHealth(props.plugin, machines(), machines.loaded());
  const value = () => props.by || (s().fault ? s().word : "");
  return (
    <LRow
      class="um-int-row"
      lead={<IntegrationIcon kind="plugin" svg={props.plugin.iconSvg} />}
      name={<RowTitle name={props.plugin.name} tier="plugin" />}
      line={props.plugin.line || undefined}
      value={value() || undefined}
      fault={!props.by && s().fault}
      onOpen={props.onOpen}
      detailKey={`plugin:${props.plugin.id}`}
    />
  );
}

// ------------------------------------------------------------------ the catalog, read in place (5.2)

/** The nearest ancestor that scrolls, else the window. */
function scrollerOf(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const o = getComputedStyle(p).overflowY;
    if ((o === "auto" || o === "scroll") && p.scrollHeight > p.clientHeight) return p;
  }
  return null;
}

/** A tab of the row: its words, its count, and its press. */
interface Tab {
  id: TabId;
  name: string;
  n: number;
}

function Browse(props: { catalog: readonly Entry[]; plugins: readonly PluginRow[]; states: ReadonlyMap<string, Health>; rows: ConnectedRow[]; leave: (k: ConnectionRow) => void; go: GoTo }): JSX.Element {
  let strip: HTMLDivElement | undefined;
  let shelf: HTMLDivElement | undefined;
  const open = (path: string[]) => props.go("integrations", path);
  const mine = (cat: string) => props.plugins.filter((p) => p.cat === cat);
  const size = (cat: string) => inCategory(props.catalog, cat).length + mine(cat).length;
  const active = createMemo(() => activeTabOf(userPicked(), chosen(), props.rows.length));
  /** Added first while anything is added (else not there at all; its id stays `connected`), then the eight categories in their order. */
  const tabs = createMemo((): Tab[] => [
    // Listed while there is any row (one not ready yet keeps its fix reachable). Its pill counts the rows listed under
    // it, as every other tab's does; the Settings sidebar's "N connected" counts the ready ones alone (`readyHealth`).
    ...(props.rows.length ? [{ id: "connected" as const, name: t("settingsInline.nodeSpotlightModel.added"), n: props.rows.length }] : []),
    ...CATEGORIES.map((c) => ({ id: c.id, name: c.name, n: size(c.id) })),
  ]);
  const now = () => categoryOf(active()) ?? CATEGORIES[0]!;
  const next = () => CATEGORIES[CATEGORIES.indexOf(now()) + 1];

  /** The chosen category's groups that hold something; a plugin whose group is not one of them goes under "Other". */
  const parts = createMemo(() => {
    const c = now();
    const built = inCategory(props.catalog, c.id);
    const own = mine(c.id);
    if (!c.groups.length) return [{ id: "all", name: "", built, own }];
    const known = new Set(c.groups.map((g) => g.id));
    return [
      ...c.groups.map((g) => ({ id: g.id, name: g.name, built: built.filter((e) => e.group === g.id), own: own.filter((p) => p.group === g.id) })),
      { id: "other", name: t("settings.nodeStorageModel.other"), built: built.filter((e) => !known.has(e.group ?? "")), own: own.filter((p) => !known.has(p.group ?? "")) },
    ].filter((p) => p.built.length + p.own.length > 0);
  });

  /** Where the shelf starts under the fold, a press on a tab brings its first 120px into sight, and no further. */
  const peek = () =>
    requestAnimationFrame(() => {
      if (!shelf) return;
      const box = scrollerOf(shelf);
      const room = (box ? box.getBoundingClientRect().bottom : window.innerHeight) - shelf.getBoundingClientRect().top;
      if (room < 120) (box ?? window).scrollBy({ top: 120 - room });
    });
  const pick = (id: TabId, pressed = false) => {
    if (id === active()) return;
    pickTab(id);
    if (pressed) peek();
  };
  /** "Next": the next category, the focus on its first row, the shelf's top in sight. */
  const lead = (id: CategoryId) => {
    pick(id);
    requestAnimationFrame(() => {
      shelf?.querySelector<HTMLElement>("button.us-row")?.focus({ preventScroll: true });
      shelf?.scrollIntoView({ block: "start" });
    });
  };
  // The row fades at an edge it can still scroll to (`data-fade`: start, end or both), so a tab cut there reads as more
  // to come; none while it fits.
  // The strip and each tab are watched: a tab that grows ("Added 9" to "10", a font come in) moves the edge too.
  let sized: ResizeObserver | undefined;
  const fade = () => {
    if (!strip) return;
    const max = strip.scrollWidth - strip.clientWidth;
    const at = Math.abs(strip.scrollLeft);
    strip.dataset.fade = max <= 1 ? "" : at <= 1 ? "end" : at >= max - 1 ? "start" : "both";
  };
  // Gone once the strip is disposed: a frame queued before that never observes it again.
  let gone = false;
  const watch = () => {
    if (gone || !strip?.isConnected) return;
    sized?.disconnect();
    sized ??= new ResizeObserver(fade);
    sized.observe(strip);
    for (const t of strip.querySelectorAll(".um-int-tab")) sized.observe(t);
    fade();
  };
  onSettled(watch);
  onCleanup(() => {
    gone = true;
    sized?.disconnect();
  });
  // Keyed on how many tabs there are (Added come or gone), never on each new list of them.
  const tabCount = createMemo(() => tabs().length);
  createEffect(tabCount, () => {
    requestAnimationFrame(watch);
  });
  // The row scrolls sideways: the tab shown is kept in sight in it (an address that chose the last category, Next),
  // moving the row alone and never the page.
  createEffect(active, (id) => {
    requestAnimationFrame(() => {
      if (gone || !strip?.isConnected) return;
      const el = strip.querySelector<HTMLElement>(`#um-int-tab-${id}`);
      if (!el) return;
      // Clear of the 24px fade at either edge (the strip's scroll-padding).
      const b = strip.getBoundingClientRect();
      const r = el.getBoundingClientRect();
      const pad = 24;
      if (r.left < b.left + pad) strip.scrollLeft -= b.left + pad - r.left;
      else if (r.right > b.right - pad) strip.scrollLeft += r.right - (b.right - pad);
      fade();
    });
  });
  // The arrow keys walk the row (either pair: the row is one line), Home and End go to its ends. The panel follows
  // the focus, so holding one key reads the whole catalog.
  const keys = (e: KeyboardEvent) => {
    if (!strip) return;
    const els = [...strip.querySelectorAll<HTMLButtonElement>(".um-int-tab")];
    const i = els.indexOf(document.activeElement as HTMLButtonElement);
    if (i < 0) return;
    const side = getComputedStyle(strip).direction === "rtl" ? -1 : 1;
    const step: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, ArrowRight: side, ArrowLeft: -side };
    const to = e.key === "Home" ? 0 : e.key === "End" ? els.length - 1 : e.key in step ? i + step[e.key]! : -1;
    if (to < 0 || to >= els.length) return;
    e.preventDefault();
    const t = tabs()[to];
    if (!t) return;
    els[to]!.focus();
    els[to]!.scrollIntoView({ inline: "nearest", block: "nearest" });
    pick(t.id);
  };

  const builtRow = (e: Entry) => <CatRow entry={e} health={props.states.get(e.id)} onOpen={() => open([e.id])} />;
  const ownRow = (p: PluginRow) => <PluginLine plugin={p} onOpen={() => open(["plugins", p.id])} />;
  return (
    <div class="um-int-browse">
      <div class="um-int-tabs" role="tablist" aria-label={t("settings.area.categories")} data-scroll-x="" ref={(el) => (strip = el)} onKeyDown={keys} onScroll={fade}>
        <For each={tabs()} keyed={(t) => t.id}>
          {(one) => (
            <button
              type="button"
              class="um-int-tab"
              role="tab"
              id={`um-int-tab-${one().id}`}
              aria-controls="um-int-shelf"
              aria-selected={active() === one().id ? "true" : "false"}
              tabindex={active() === one().id ? 0 : -1}
              aria-label={t(one().n === 1 ? "settings.area.integrations.one" : "settings.area.integrations.many", { name: one().name, n: one().n })}
              onClick={() => pick(one().id, true)}
            >
              <span class="um-int-tab-t">{one().name}</span>
              <span class="um-int-tab-n">{one().n}</span>
            </button>
          )}
        </For>
      </div>
      <div class="um-int-shelf" role="tabpanel" id="um-int-shelf" data-tab={active()} aria-labelledby={`um-int-tab-${active()}`} ref={(el) => (shelf = el)}>
        <Show
          when={active() === "connected"}
          fallback={
            <>
              <div class="um-int-parts">
                <For each={parts()} keyed={(p) => `${now().id}:${p.id}`}>
                  {(p) => (
                    <section class="um-int-part">
                      <Show when={p().name}>
                        <h2 class="um-int-part-h">{p().name}</h2>
                      </Show>
                      <LRows class="um-int-grid">
                        <For each={p().built} keyed={(e) => e.id}>
                          {(e) => builtRow(e())}
                        </For>
                        <For each={p().own} keyed={(x) => x.id}>
                          {(x) => ownRow(x())}
                        </For>
                      </LRows>
                    </section>
                  )}
                </For>
              </div>
              <Show when={next()}>
                {(n) => (
                  <div class="um-int-next">
                    <LRows>
                      <LRow lead={t("settings.area.next")} name={n().name} onOpen={() => lead(n().id)} detailKey="cat-next" />
                    </LRows>
                  </div>
                )}
              </Show>
            </>
          }
        >
          <ConnectedTable rows={props.rows} open={open} leave={props.leave} />
        </Show>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ one with no page: its integration left the catalog, or is held back

/**
 * What its confirm says, read as it opens and again as each list it reads comes (`leavingNow`), never after: the record
 * lets go of all of it while the confirm still closes.
 */
interface Leaving {
  k: ConnectionRow;
  /** How many of those lists had come when it was read. */
  come: number;
  name: string;
  lead: string;
  /** The machines that may keep a sign-in (`removedHosts`). */
  hosts: string[];
  groups: StopGroup[];
}

/** What the confirm says now: as last read, unless another row is asked about or more of what it reads has come since. */
export const leavingNow = (was: Leaving | undefined, k: ConnectionRow | null, come: number, saidOf: (k: ConnectionRow) => Omit<Leaving, "k" | "come">): Leaving | undefined =>
  k && (k !== was?.k || come > was.come) ? { ...saidOf(k), k, come } : was;

/** What stops with it: the places that use it and the routines that need it, found by its ids, never by its name. */
export function removedStops(k: ConnectionRow, profiles: readonly ProfileRow[], places: readonly PlaceRef[], policies: readonly AccessPolicyRow[], routines: readonly Row[]): Leaving["groups"] {
  const e = { id: catalogId({ id: k.integration_id }), manifestId: k.integration_id };
  return stopsWith(placesUsing(places, policies, k.integration_id, profiles).map((pl) => pl.name), routineNames(routinesUsing(routines, e, places)));
}

/**
 * What its confirm says goes (`removedLead`). One held back still ships, so its sign-ins are where the hub wipes them:
 * each on its profile's own machine, else on the connection's; of a retired one only what its lone profile names is known.
 */
export function leavingLead(k: ConnectionRow, profiles: readonly ProfileRow[], machines: readonly Machine[]): string {
  const e = unlistedOf([k], [])[0]?.e;
  const on = e && e.tier !== "remote" ? removedHosts(k, profiles).maybe : profiles.length === 1 ? removedHosts(k, profiles).on : [];
  return removedLead(profiles, on, machines);
}

/**
 * The confirm before a connection with no page goes (its integration left the catalog, or is held back from it): what
 * stops, as an integration's own page says it. One held back still ships, so it goes as from that page (`disconnectAll`),
 * and what a machine would not forget is said. A retired one by `integration.disconnect` alone: the hub wipes each profile
 * off its machine and lets go of the sign-ins it keeps from the record, while a profile's secrets are cleared by name only
 * for an integration the catalog has.
 *
 * One confirm serves every such row, and Cancel works while a disconnect is out (offline it waits for the line). So what
 * is out is kept by connection, and an answer closes the confirm or says why in it only while it asks of that one.
 */
function LeaveRemoved(props: { k: ConnectionRow | null; routines: readonly Row[]; onClose: () => void }): JSX.Element {
  const rows = integrationRows();
  const machines = useMachines();
  const places = usePlaces();
  /** The connections whose disconnect is out, by id. */
  const [out, setOut] = createSignal<readonly string[]>([]);
  /** Why one was refused, for the opening it was said in alone (`k` is a new object each time): opened again, it says nothing. */
  const [refused, setRefused] = createSignal<{ k: ConnectionRow; why: string } | null>(null);
  // Disconnected, its row and the button that opened this go: the focus then goes to the tab shown, or to the search.
  let gone = false;
  const leavingOf = (k: ConnectionRow): Omit<Leaving, "k" | "come"> => {
    const ps = rows.profiles().filter((p) => p.integration_id === k.integration_id);
    return { name: pagelessName(k.integration_id), lead: leavingLead(k, ps, machines()), hosts: removedHosts(k, ps).maybe, groups: removedStops(k, ps, places(), rows.policies(), props.routines) };
  };
  const come = () => Number(rows.profilesLoaded()) + Number(rows.policiesLoaded());
  const about = createMemo((was?: Leaving) => leavingNow(was, props.k, come(), (k) => untrack(() => leavingOf(k))));
  const busy = () => out().includes(about()?.k.id ?? "");
  const why = () => (refused()?.k === about()?.k ? (refused()?.why ?? "") : "");
  const close = (left: boolean) => {
    gone = left;
    props.onClose();
  };
  const go = async () => {
    const a = about();
    // Never over a list still on its way: a sign-in not known of yet would be left behind.
    if (!a || busy() || !rows.profilesLoaded()) return;
    const { k } = a;
    const { id } = k;
    // Read before the call: the record lets go of them as soon as it is answered.
    const held = unlistedOf([k], [])[0]?.e;
    const ps = rows.profiles().filter((p) => p.integration_id === k.integration_id);
    const at = hostsIn(machines, removedHosts(k, ps).maybe) || UNHEARD_HOST();
    setRefused(null);
    setOut((ids) => [...ids, id]);
    const done = held ? await disconnectAll(k.integration_id, id, ps, { pair: held.auth === "extension_pair", node: k.default_node_id }) : await disconnect(id);
    setOut((ids) => ids.filter((x) => x !== id));
    const asking = props.k?.id === id ? props.k : null;
    if (!done.ok) return void (asking && setRefused({ k: asking, why: whySays(done.reason, t("settingsInline.agentManagedSandboxes.notDisconnected")) }));
    if (asking) close(true);
    if (held && "left" in done) {
      return void toast(doneToast(t("settingsInline.detail.disconnected.yes", { name: a.name }), leftAfter(held, k, ps, done, at)));
    }
    const left = removedLeft(a.hosts, machines(), machines.loaded());
    toast(left ? t("settings.area.disconnected", { name: a.name, left }) : t("settingsInline.detail.disconnected.yes", { name: a.name }));
  };
  return (
    <Confirm
      open={!!props.k}
      title={t("settingsInline.profile.disconnect", { name: about()?.name ?? "" })}
      lead={about()?.lead ?? ""}
      ok={t("settingsInline.agentManagedSandboxes.disconnect2")}
      danger
      busy={busy() || !rows.profilesLoaded()}
      why={why()}
      onOk={() => void go()}
      onCancel={() => close(false)}
      returnTo={() => (gone ? (document.querySelector<HTMLElement>('.um-int-tab[aria-selected="true"]') ?? document.querySelector<HTMLElement>(".um-int-top input")) : null)}
    >
      <StopsRows groups={about()?.groups ?? []} />
    </Confirm>
  );
}

// ------------------------------------------------------------------ the page

/** `…/integrations`: the search and Add custom plugin, then the tabs (Added first while anything is) and their panel. */
export function IntegrationsRoot(props: { go: GoTo }): JSX.Element {
  const k = useConnected();
  const typed = () => query().trim();
  // One shown under another (Dia under Your Browser) is found as that one: its parent's names and tags say it.
  const shelved = createMemo(() => k.catalog().filter((e) => !isUnifiedChild(e.id)));
  const removed = createMemo(() => k.rows().filter((r) => r.removed));
  const findable = createMemo(() => [...shelved().map(findableEntry), ...k.plugins().map(findablePlugin), ...removed().map((r) => findableRemoved(r.key, r.removed!))]);
  const found = createMemo(() => (typed() ? search(findable(), typed()) : []));
  const byKey = createMemo(() => new Map<string, Entry | PluginRow | ConnectedRow>([...k.catalog().map((e) => [e.id, e] as const), ...k.plugins().map((p) => [`plugin:${p.id}`, p] as const), ...removed().map((r) => [r.key, r] as const)]));
  const add = () => props.go("integrations", ["plugins", "add"]);
  const open = (path: string[]) => props.go("integrations", path);
  const [leaving, setLeaving] = createSignal<ConnectionRow | null>(null, { ownedWrite: true });
  const leave = (c: ConnectionRow) => setLeaving({ ...c });
  // Ready once what is connected is read (the record's rows and the hub's answer for the member's plugins), or after
  // 1.5s at most whatever has come. Once ready it stays so: a reconnect's catch-up, a row arriving or going offline
  // never takes the tabs and their panel away again.
  const answered = useListsPlugins();
  const [waited, setWaited] = createSignal(false, { ownedWrite: true });
  const cap = setTimeout(() => setWaited(true), 1500);
  onCleanup(() => clearTimeout(cap));
  const ready = createMemo((was?: boolean) => !!was || waited() || (k.loaded() && answered() !== undefined));
  return (
    <LPage wide>
      <div class="um-int-root">
        <div class="um-int-top">
          <Search label={t("settings.area.searchIntegrations")} placeholder={t("settings.area.searchIntegrations")} value={query()} onInput={setQuery} controls="um-int-found" />
          <Btn icon="i-plus" onClick={add}>
            {t("settings.integrations.addCustomPlugin")}
          </Btn>
        </div>
        <p class="u-sr" role="status">
          {typed() ? resultsSay(found().length) : ""}
        </p>
        <div class="um-int-found" id="um-int-found">
          <Show when={typed()}>
            <Show
              when={found().length}
              fallback={<p class="us-none">{t("settings.area.noIntegrationMatchesCanAdd", { typed: typed() })}</p>}
            >
              <LRows label={t("settings.area.results")}>
                <For each={found()} keyed={(f) => f.key}>
                  {(f) => {
                    const item = () => byKey().get(f().key);
                    return (
                      <Show when={item()}>
                        {(x) => {
                          const it = x();
                          if (f().key.startsWith("gone:")) return <RemovedLine row={it as ConnectedRow} leave={leave} />;
                          return f().key.startsWith("plugin:") ? (
                            <PluginLine plugin={it as PluginRow} by={f().by} onOpen={() => open(["plugins", (it as PluginRow).id])} />
                          ) : (
                            <CatRow entry={it as Entry} health={k.states().get((it as Entry).id)} by={f().by || undefined} onOpen={() => open([(it as Entry).id])} />
                          );
                        }}
                      </Show>
                    );
                  }}
                </For>
              </LRows>
            </Show>
          </Show>
        </div>
        {/* What is typed puts the tabs and their panel away: they are not drawn until the field is empty again. Until what
            is connected has been read, neither is drawn, so a cold load never shows the first category and then swaps
            to Connected under the member's finger (unless the member already chose a tab). */}
        <Show when={!typed()}>
          <Show when={ready() || userPicked()} fallback={<div class="um-int-browse" aria-busy="true" />}>
            <Browse catalog={shelved()} plugins={k.plugins()} states={k.states()} rows={k.rows()} leave={leave} go={props.go} />
          </Show>
        </Show>
        <LeaveRemoved k={leaving()} routines={k.routines()} onClose={() => setLeaving(null)} />
      </div>
    </LPage>
  );
}
