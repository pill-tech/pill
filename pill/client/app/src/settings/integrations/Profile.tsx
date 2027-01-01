// Settings → Integrations: one profile's page (INTEGRATIONS_UNIFIED_SPEC 7.2; the preview's `int-4-profile.js`).
//
// - Sign-in ("Pairing" for a browser, "Permission" for a machine's own setting, "Health" where it signs in to
//   nothing): the account, the way in it took, its server, what was typed that is not secret, then its state, the
//   machine it is on, when it was last checked and what ends by itself, a fact a row; the fix as the section's action.
//   Its level is Can do's alone. A password vault (Bitwarden, OpenBao) says `Locked` and `Unlocks each time in Inbox`
//   on a Vault row, with Lock now (NI-W4).
// - Can do: its level, offered only among the levels the integration offers (#11966). Raising it signs in again, at
//   the level asked for, since the vendor must grant more: the choice goes back, and the level rises only once the
//   sign-in has answered. A profile that signs in to nothing is asked once and raised there. Lowering it applies at
//   once, but for a hosted MCP server's sign-in, which the hub lets go as the level drops: that is asked first, and the
//   profile then says Signed out with "Sign in again". Then "Add a limit", and what the level lets it do. A place it is
//   held lower in is set in Access, where every place is: it is not said twice.
// - Access: each place, and the level this profile has there; where a place uses the whole integration, it says so.
// - Git, for a GitHub or GitLab profile: how it clones, its SSH key, whether it may open pull requests, its server,
//   and where it came from when the hub moved it in from the Git settings. Pill makes no SSH key: SSH clones with the
//   key the machine already has, and says so.
// - Remove (or "Revoke pairing" for a browser): the pairing revoked, the sign-in's secrets forgotten on its machine,
//   then the profile. Removing the last profile disconnects the integration: its button and its confirm say so.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Confirm, Menu, Seg, Spin, toast } from "../../kit";
import type { Row } from "@pill/sync";
import { Ic, str } from "../../ui";
import { LChoice, LSwitch, LWords, uid } from "../Form";
import { LActs, LDanger, LEmpty, LPage, LRow, LRows, LSection } from "../DetailParts";
import type { GoTo } from "../areaPage";
import { gitLabel, gitRows } from "../Git";
import { hasFeature } from "../../features";
import { plainWords } from "../../shell/refusals";
import { browserAppOf, browserOnline, connectionOf, disconnectAll, integrationRows, lastTested, leftAfter, pairPoll, profileBySlug, profilesOf, profileUpdate, removeProfile, testProfiles, useCatalog, useMachines, useRules } from "./api";
import { AUTH_STATE_WORD, CAN, LEVEL_WORD, VAULT_LOCKED, shownProfileName, isGitForge, isLeaseVault, accessOf, authStateOf, authTone, autoReauthEligible, autoReauthOf, backendName, cap, checkedAt, checkedSays, clampLevel, entryOf, flowOf, healthError, healthErrorDetails, hubSignIn, levelWord, lowLevel, machineName, notYetWords, offeredLevels, policyFor, profileMachine, profileSignsIn, raiseNeeded, raisingNeedsSignIn, rankOf, said, signsIn, needsProfile, STATUS_WORD, statusWith, errorSaysMore, LOCKED_SAYS, MUTE_SAYS, hostedByHub, hubIn, hubName, profileLevel, profileLocked, profilesNow, seenFacts, shownAs, unifiedChildrenOf, unifiedIds, workingLevel } from "./catalog";
import type { ConnectionRow, Entry, GitProfileConfig, Level, Machine, ProfileRow, RawWay, StatusWord, Fact } from "./types";
import { storeNamed } from "./browserPick";
import { NOT_SIGNED_IN, lastErrorSays, saidHere } from "./lastError";
import { doneToast, lateAnswer, refusedId, refusedToast, whySays } from "./lateAnswer";
import { openIntegrations, openSetup } from "./launch";
import { ErrorDetailsRow, FactRows, Scopes, permissionsFor } from "./parts";
import { FULL, NONE, levelOption, levelsUpTo, namedLevel, setProfileAccess, usePlaces, wroteOf } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { AUTO_REAUTH, StopsRows, VaultRow, againWords, endsOf, listedIn, stopsWith, testedSays, useRoutinesUsing, routineNames } from "./Detail";
import type { StopGroup } from "./Detail";
import { doneSays, takeRefused } from "./BrowserDetail";
import { StripeLinkProfileWallet } from "./StripeLinkWallet";
import { LINK_ID } from "./stripeLink";
import "../../i18n/catalogs/en/settings";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { colon, sentences } from "../commas";

// ------------------------------------------------------------------ words (pure: the unit tests read them)

export { lastErrorSays, saidHere };

/** The level control's choices: the levels the integration offers, and no other (#11966). */
export const levelChoices = (e: Pick<Entry, "levels">): Array<{ value: Level; name: string }> => offeredLevels(e).map((l) => ({ value: l, name: LEVEL_WORD[l] }));

/**
 * What a change of level does: a raise asks for a sign-in first, or, where the profile signs in to nothing (`signsIn`
 * false), only asks; a lower one applies at once.
 */
export const levelChange = (from: Level | undefined, to: Level, signsIn = true): "sign-in" | "raise" | "now" | "same" =>
  from === to ? "same" : !raisingNeedsSignIn(from, to) ? "now" : signsIn ? "sign-in" : "raise";

/**
 * The confirm before a raise. `signsIn` false: nothing grants the level but the member, so no sign-in is spoken of. What
 * is said then is where else it counts: a place works at the lower of the profile's level and its own, so one set to
 * Every profile rises too, held to the most it was given; one given this profile by name keeps its level, "No access" too.
 */
export function raiseSays(e: Pick<Entry, "name">, p: Pick<ProfileRow, "name">, to: Level, signsIn = true): { title: string; lead: string; ok: string } {
  const title = t("settings.profile.raise", { name: p.name, levelWord: levelWord(to) });
  if (!signsIn) return { title, lead: t("settings.profile.placesEveryProfileAlsoRise"), ok: t("settingsInline.setupSheet.raise2") };
  return {
    title,
    lead: t("settings.profile.mustGrantMoreSoSigns", { name: e.name, name2: p.name }),
    ok: t("settingsInline.deviceConnections.signAgain"),
  };
}

/** The way in this profile took: one of several where the integration has them, else its one. */
export const wayOf = (e: Pick<Entry, "setup">, p: Pick<ProfileRow, "provider">): RawWay => {
  // A profile from before the integration's ways in were given signs in the one way it did then.
  const id = p.provider || e.setup.legacy_provider;
  return (id ? e.setup.providers?.find((w) => w.id === id) : undefined) ?? e.setup;
};

/**
 * Whether lowering this profile's level signs it out: a hosted MCP server's sign-in (`remote_mcp_oauth`) was granted at
 * the level it had, so the hub lets it go and the profile signs in again at the narrower one.
 */
export const lowerSignsOut = (e: Pick<Entry, "setup">, p: Pick<ProfileRow, "provider">): boolean =>
  String(wayOf(e, p).flow ?? e.setup.flow ?? "") === "remote_mcp_oauth" || hubSignIn(wayOf(e, p));

/** Whether the profile signs in through the hub's own hosted MCP sign-in, by the way it took (`wayOf`). */
const hostedSignIn = (e: Pick<Entry, "auth"> & Partial<Pick<Entry, "setup">>, p: Pick<ProfileRow, "provider">): boolean =>
  e.setup ? String(wayOf({ setup: e.setup }, p).flow ?? e.setup.flow ?? "") === "remote_mcp_oauth" : e.auth === "remote_mcp_oauth";

/**
 * What the hub itself says when it lets a program's own sign-in go (`oauth_pkce::SIGNED_OUT_REASON`, `NARROWED_REASON`):
 * the only reasons of such a profile ever shown. A test's output kept as its reason (a probe's stderr) never is.
 */
export const HUB_SIGN_OUT_REASONS = ["Sign-in ended, sign in again", "Level lowered, sign in again"];

/** The reason an expired profile's row may show: a hosted sign-in's own, or the hub's word for a program's sign-in. */
const shownReason = (e: Pick<Entry, "auth"> & Partial<Pick<Entry, "setup">>, p: Pick<ProfileRow, "provider" | "auth_reason">): string => {
  const reason = str(p.auth_reason).trim();
  if (hostedSignIn(e, p)) return NOT_SIGNED_IN.test(saidHere(reason)) ? "" : saidHere(reason);
  return e.setup && hubSignIn(wayOf({ setup: e.setup }, p)) && HUB_SIGN_OUT_REASONS.includes(reason) ? reason : "";
};

/** The confirm before a level is lowered where that signs the profile out. */
export function lowerSays(p: Pick<ProfileRow, "name">, to: Level): { title: string; lead: string; ok: string } {
  return {
    title: t("settings.profile.lower", { name: p.name, levelWord: levelWord(to) }),
    lead: t("settings.profile.signEndsSignAgain", { lowLevel: lowLevel(to) }),
    ok: t("settings.profile.lower2"),
  };
}

/**
 * What was typed that is not secret, as facts: the way's own fields that the profile kept. Never a secret: a name the
 * way lists among its secrets is never shown, whatever the profile holds under it.
 */
export function fieldFacts(way: RawWay, kept: Readonly<Record<string, string>> | undefined): Array<{ name: string; value: string; code: boolean }> {
  if (!kept) return [];
  const secret = new Set((way.secrets ?? []).map((s) => s.name));
  return (way.fields ?? [])
    .filter((f) => !secret.has(f.name) && typeof kept[f.name] === "string" && kept[f.name] !== "")
    .map((f) => {
      const v = kept[f.name]!;
      const label = f.options?.find((o) => o.value === v)?.label;
      return { name: f.label ?? f.name, value: label ?? v, code: !label && (!!f.code || f.type === "url" || f.type === "host") };
    });
}

/** The section's name: a browser's pairing, a machine's permission, or a sign-in; "Health" where there is none of them. */
export const signInTitle = (e: Pick<Entry, "auth"> & Partial<Pick<Entry, "setup">>, p: Pick<ProfileRow, "provider">, k?: Pick<ConnectionRow, "way">): string =>
  e.auth === "extension_pair" ? t("settingsInline.profile.pairing") : e.auth === "local_permission" ? t("settings.profile.permission") : profileSignsIn(e, p, k) ? t("settingsInline.profile.sign") : t("settingsInline.detail.health");

/**
 * A profile's sign-in, in words: its state (Connected, Needs attention, Disconnected), why ("Signed out", with what the
 * hub says of it where it says more), and the fix where one is the member's to make. `perLease`: the hub offers a
 * vault's unlock per lease (`vault_lease`), so one signed in reads Connected, as its integration does, and its Vault row
 * alone says it is `Locked` and how it unlocks.
 */
export function signInState(e: Pick<Entry, "auth" | "tier"> & Partial<Pick<Entry, "setup">>, k: ConnectionRow | undefined, p: ProfileRow, machines: readonly Machine[], online?: boolean, perLease = false): { word: StatusWord; why: string; fault: boolean; fix?: string } {
  const [fix, gone] = againWords(e);
  const at = profileMachine(k, p);
  const m = machines.find((x) => x.id === at);
  const pair = e.auth === "extension_pair";
  // The machine that is away is said by its own rows (`machineFacts`).
  if (e.tier !== "remote" && m && m.heard !== false && !m.connected) return { word: STATUS_WORD.attention, why: t("settingsInline.catalog.notAnswering"), fault: true };
  if (pair && online === false) return { word: STATUS_WORD.attention, why: MUTE_SAYS(), fault: true };
  if (p.auth_state === "expired") {
    // A hosted MCP server's sign-in run by the hub says why, where it says more than the word ("Level lowered, sign
    // in again"); any other kind's reason (a probe's own output) is never shown here.
    const reason = shownReason(e, p);
    return { word: STATUS_WORD.attention, why: reason && reason !== gone ? sentences(gone, reason) : gone, fault: true, fix: pair ? t("settingsInline.setupSheet.pairAgain", { name: p.name }) : fix };
  }
  // Offered the unlock per lease, a vault at rest is how one signed in stands: its Vault row says the lock.
  const leased = perLease && isLeaseVault(e);
  if (leased && (p.auth_state === "locked" || authStateOf(p) === "ok")) return { word: STATUS_WORD.connected, why: "", fault: false };
  // Else a setup left before it finished is Locked with the vault, and its sign-in is still offered.
  if (!leased && profileLocked(k, p)) return { word: STATUS_WORD.disconnected, why: statusWith(VAULT_LOCKED.word, LOCKED_SAYS()), fault: false, ...(authStateOf(p) === "unchecked" && signsIn(e, k) ? { fix: notYetWords(flowOf(e, k)).fix } : {}) };
  if (p.auth_state === "permission_revoked") return { word: STATUS_WORD.attention, why: t("settingsInline.catalog.notAllowed"), fault: true, fix: t("settingsInline.setupSheet.allowAgain2") };
  // Not installed, Unreachable, Unchecked (IH-1): each said as why, never Connected. Test connection is the way on;
  // an Unchecked one whose way signs in (a setup left before it finished) is offered its sign-in too, as the
  // integration's Health offers it (Review 1 note 5).
  const st = authStateOf(p);
  if (st === "unchecked" && signsIn(e, k)) return { word: STATUS_WORD.disconnected, why: AUTH_STATE_WORD[st], fault: false, fix: pair ? t("settingsInline.setupSheet.pairAgain", { name: p.name }) : notYetWords(flowOf(e, k)).fix };
  if (st !== "ok") {
    const fault = authTone(st) === "fault";
    return { word: fault ? STATUS_WORD.attention : STATUS_WORD.disconnected, why: AUTH_STATE_WORD[st], fault };
  }
  return { word: STATUS_WORD.connected, why: "", fault: false };
}

/**
 * The machine a profile is on, as rows, and when that was last seen where it is away. A hosted server's is the hub,
 * which keeps its sign-in: one that signs in to nothing (CoinGecko) has no row.
 * Nothing is said of a machine not listed yet before the machines have come (`loaded`).
 */
export function machineFacts(e: Pick<Entry, "tier" | "auth"> & Partial<Pick<Entry, "raw" | "setup">>, k: ConnectionRow | undefined, p: ProfileRow, machines: readonly Machine[], loaded: boolean, now = Date.now()): Fact[] {
  if (hostedByHub(e)) return !profileSignsIn(e, p, k) ? [] : [{ name: t("settingsInline.setupSheet.signKept"), value: hubName(machines) }];
  const at = profileMachine(k, p);
  if (!at) return [{ name: t("settingsInline.projectPage.machine"), value: t("settingsInline.detail.noMachineYet") }];
  const m = machines.find((x) => x.id === at);
  if (!m && !loaded) return [];
  const away = !!m && m.heard !== false && !m.connected;
  return [{ name: t("settingsInline.projectPage.machine"), value: machineName(machines, at) }, ...(away ? seenFacts(m.seen, now) : [])];
}

/**
 * The account a profile signs in as, or "" where its label only says again what the page's title and Machine row do: a
 * Dia is "Dia on Studio server" ("Dia Browser on …" from its older sheet), titled Dia, its Machine Studio server.
 * Where the integration is its machine's own (`local`: it has no account), Pill writes that label itself as it is
 * allowed, by the machine's name then: a machine renamed since keeps the old one there, so any name after "on" is the
 * Machine row's to say. Every other label ("Client work"), and every label under a name the member gave, stays.
 * `loaded`: the machines have come; until then such a label waits, so its row never comes and goes.
 */
export function accountSays(e: Pick<Entry, "id" | "name" | "local">, p: Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label">>, machine: string | undefined, loaded = true): string {
  const label = p.account_label ?? "";
  const titles = p.name === backendName(e) ? [p.name, e.name] : [p.name];
  return titles.some((t) => (machine && !e.local ? label === `${t} on ${machine}` : (machine || !loaded) && label.startsWith(`${t} on `))) ? "" : label;
}

/** Assistant auto re-sign-in on a profile's page: on for the whole integration, for this profile alone, or off. */
export function autoReauthSays(at: "integration" | "profile" | "off"): { value: string; line?: string } {
  if (at === "integration") return { value: t("settings.places.on"), line: t("settings.profile.allProfiles") };
  if (at === "profile") return { value: t("settings.places.on"), line: t("settings.profile.profile") };
  return { value: t("settingsInline.advancedWords.off") };
}

/**
 * What a last profile's Disconnect says goes: its integration, as its page is titled; but the browser alone where another
 * one shown under the same integration stays connected (`others`): "Disconnect Chrome", never "Disconnect Your Browser"
 * with Dia still there.
 */
export const goesAs = (e: Pick<Entry, "id" | "name">, p: Pick<ProfileRow, "name">, others: boolean): string => (others ? p.name : backendName(e));

/**
 * The confirm before a profile goes: the last one disconnects the integration; a browser's pairing is revoked. One that
 * signs in to nothing has no sign-in to remove, so none is said. Dia is "Dia", as its page is titled (`backendName`), and
 * a profile of that same name is not said to be its own only one: what goes is said alone. `others`: as `goesAs`.
 */
export function removeSays(e: Pick<Entry, "id" | "auth" | "name"> & Partial<Pick<Entry, "setup">>, k: Pick<ConnectionRow, "way"> | undefined, p: Pick<ProfileRow, "name" | "provider">, last: boolean, here: string, others = false): { title: string; lead: string; ok: string } {
  const stays = t("settings.profile.extensionStaysBrowserUntilRemove");
  const name = goesAs(e, p, others);
  if (e.auth === "extension_pair")
    return {
      title: last ? t("settingsInline.profile.disconnect", { name }) : t("settings.profile.revokeSPairing", { name: p.name }),
      lead: t("settings.profile.agentsCanNoLongerUse", { v: last && !others ? t("settings.profile.onlyBrowser", { name: p.name }) : "", name: p.name, here, stays }),
      ok: last ? t("settingsInline.agentManagedSandboxes.disconnect2") : t("settings.places.revoke"),
    };
  const goes = profileSignsIn(e, p, k) ? t("settings.profile.signRemoved", { here }) : "";
  const lead = (...parts: string[]) => parts.filter(Boolean).join(" ");
  if (last) return { title: t("settingsInline.profile.disconnect", { name }), lead: goes && p.name === name ? goes : lead(t("settings.profile.onlyProfile", { name: p.name }), goes), ok: t("settingsInline.agentManagedSandboxes.disconnect2") };
  return { title: t("settings.profile.removeProfile", { name: p.name }), lead: lead(goes, t("settings.profile.otherProfilesStay", { name })), ok: t("settingsInline.settings.remove3") };
}

/**
 * What stops with a profile: the last one takes the integration with it, so every one of its `routines`; one of several,
 * those that need that profile (`needsProfile`). A place that keeps another profile keeps its access, so only the last says it goes.
 */
export function profileStops(places: string[], routines: readonly Row[], e: Pick<Entry, "id" | "manifestId">, p: Pick<ProfileRow, "id" | "slug">, last: boolean): StopGroup[] {
  const [at, stopped] = stopsWith(places, routineNames(last ? routines : routines.filter((r) => needsProfile(r, e, p))));
  return last ? [at!, stopped!] : [{ name: at!.name, items: at!.items }, stopped!];
}

// ------------------------------------------------------------------ parts

/**
 * A row that ends in a segmented choice. The choice shown is the saved one: a choice the page puts off (a raise that
 * waits for a sign-in) goes back to it as soon as the change has been handled. Its line describes the choice, so one who
 * comes to it by keyboard hears why it stands as it does. `data-none`: the saved one is not among them, so none is taken.
 */
function SegRow<T extends string>(props: { name: string; line?: string; value: T; options: ReadonlyArray<{ value: T; name: string }>; onChange: (v: T) => unknown; disabled?: boolean }): JSX.Element {
  const lineId = uid("int-seg");
  const [shown, setShown] = createSignal<T | null>(null);
  const taken = () => shown() ?? props.value;
  const pick = (v: T) => {
    setShown(() => v);
    void Promise.resolve(props.onChange(v)).finally(() => setShown(null));
  };
  return (
    <li>
      <div class="us-row um-int-segrow" data-none={props.options.some((o) => o.value === taken()) ? undefined : ""}>
        <LWords name={props.name} line={props.line} lineId={lineId} />
        <span class="us-row-e">
          <Seg label={props.name} describedBy={props.line ? lineId : undefined} value={taken()} options={props.options} onChange={pick} disabled={props.disabled} />
        </span>
      </div>
    </li>
  );
}

// ------------------------------------------------------------------ Agent-managed sandboxes

/** The profile's choice for servers its agents make: asked first, else attached at once on a granted thread. */
export type AgentSandboxes = "ask" | "auto";

/** "Agent-managed sandboxes"' two choices, in order: asking first is the profile's own until changed. */
export const AGENT_SANDBOX_CHOICES: ReadonlyArray<{ value: AgentSandboxes; name: string }> = [
  { value: "ask", get name() { return t("settings.profile.askFirst"); } },
  { value: "auto", get name() { return t("settings.profile.autoAllow"); } },
];

/** The choice a profile stands at: `Auto-allow` only where it says so outright. */
export const agentSandboxesOf = (p: Pick<ProfileRow, "allow_agent_managed_nodes">): AgentSandboxes => (p.allow_agent_managed_nodes === true ? "auto" : "ask");

/** Whether a profile's page offers the choice: only an integration whose agents may attach servers they make. */
export const offersAgentSandboxes = (e: Pick<Entry, "agentManagedNode">): boolean => e.agentManagedNode === true;

/** "Agent-managed sandboxes": whether servers this profile's agents make attach at once or are asked first. */
function AgentSandboxesRow(props: { p: ProfileRow }): JSX.Element {
  const value = () => agentSandboxesOf(props.p);
  const change = async (v: AgentSandboxes) => {
    if (v === value()) return;
    const w = wroteOf(await profileUpdate({ profile: props.p.id, allow_agent_managed_nodes: v === "auto" }));
    if (w !== true) toast({ text: typeof w === "string" ? w : t("settingsInline.settings.notSaved"), tone: "fault" });
  };
  return (
    <LSection find="Servers" name={t("settings.agentManagedSandboxes.servers")} id="int-servers">
      <LRows label={t("settings.agentManagedSandboxes.servers")}>
        <SegRow name={t("settings.profile.agentManagedSandboxes")} line={t("settings.profile.skipPromptWhenAttachingServers")} value={value()} options={AGENT_SANDBOX_CHOICES} onChange={(v) => change(v)} />
      </LRows>
    </LSection>
  );
}

// ------------------------------------------------------------------ the page

/** One profile's page. */
export function ProfilePage(props: { id: string; profile: string; go: GoTo }): JSX.Element {
  const catalog = useCatalog();
  const rows = integrationRows();
  const machines = useMachines();
  const entry = createMemo(() => entryOf(catalog(), props.id));
  // By the name its row in the list and this page's title say it by: a Dia made as "Default", or named after its machine,
  // is "Dia" in every line and button here too; and by what its machine is called now.
  const profile = createMemo(() => {
    const row = entry() && profileBySlug(rows.profiles(), entry()!.id, props.profile);
    const p = row && profilesNow(entry()!, connectionOf(rows.connections(), entry()!.id), [row], machines())[0];
    const name = p ? shownProfileName(entry()!.id, p) : "";
    return p && name !== p.name ? { ...p, name } : p;
  });
  return (
    <Show
      when={entry() && profile()}
      fallback={
        <Show when={!entry() || rows.loaded()}>
          <LPage>
            <LEmpty text={entry() ? t("settings.profile.profileNoLongerHere") : t("settingsInline.settings.nothingAddress")} />
          </LPage>
        </Show>
      }
    >
      <Page entry={entry()!} p={profile()!} go={props.go} />
    </Show>
  );
}

function Page(props: { entry: Entry; p: ProfileRow; go: GoTo }): JSX.Element {
  const rows = integrationRows();
  const machines = useMachines();
  const places = usePlaces();
  const e = () => props.entry;
  const p = () => props.p;
  const k = () => connectionOf(rows.connections(), e().id);
  // A hosted server's sign-in is the hub's, whatever machine its connection names.
  const here = () => (hostedByHub(e()) ? hubIn(machines()) : listedIn(machines, profileMachine(k(), p())));
  const git = () => isGitForge(e().id) || !!p().git_config;
  return (
    <LPage>
      <SignIn entry={e()} k={k()} p={p()} />
      <Show when={e().id === LINK_ID}>
        <StripeLinkProfileWallet k={k()} p={p()} />
      </Show>
      <Show when={offeredLevels(e()).length}>
        {/* Its own for each profile: a level still being written answers in the confirm it was pressed in, or a toast. */}
        <Show when={p().id} keyed>
          <CanDo entry={e()} k={k()} p={p()} places={places()} />
        </Show>
      </Show>
      <Access entry={e()} p={p()} places={places()} />
      <Show when={offersAgentSandboxes(e())}>
        <AgentSandboxesRow p={p()} />
      </Show>
      <Show when={git()}>
        <Git entry={e()} p={p()} here={here()} />
      </Show>
      {/* Its own for each profile: a removal still on its way answers for the one it was pressed on. */}
      <Show when={p().id} keyed>
        <Remove entry={e()} k={k()} p={p()} here={here()} places={places()} go={props.go} />
      </Show>
    </LPage>
  );
}

/** Sign-in: who it is, how it got in, and whether it still is. */
function SignIn(props: { entry: Entry; k: ConnectionRow | undefined; p: ProfileRow }): JSX.Element {
  const rows = integrationRows();
  const machines = useMachines();
  const pair = () => props.entry.auth === "extension_pair";
  // A browser's page asks its machine once whether the browser answers: the row never says it.
  if (pair()) void pairPoll(props.entry.id, props.p.id);
  const way = () => wayOf(props.entry, props.p);
  const provider = () => {
    const id = props.p.provider || props.entry.setup.legacy_provider;
    return id ? props.entry.setup.providers?.find((w) => w.id === id)?.name : undefined;
  };
  const s = () => signInState(props.entry, props.k, props.p, machines(), pair() ? browserOnline(props.entry.id, props.p) : undefined, hasFeature("vault_lease"));
  const browser = () => {
    const app = browserAppOf(props.p).toLowerCase();
    const stores = props.entry.setup.extension_pair?.stores ?? [];
    // The store its app names exactly, else the longest one it holds ("Google Chrome Beta" is Chrome Beta).
    return (app && storeNamed(stores, app)?.name) || props.p.fields?.browser_name || props.p.name;
  };
  // With nothing to fix, the section's action tests this profile (every runtime; a hosted server's by the hub). A
  // paired browser is tested on the integration's page, each browser in turn.
  const [testing, setTesting] = createSignal(false);
  const test = async () => {
    if (testing()) return;
    setTesting(true);
    const failed = await testProfiles(props.entry, props.k, [props.p]);
    setTesting(false);
    const told = testedSays([props.p], failed);
    if (told.fault) toast({ text: told.text, tone: "fault" });
    else toast(told.text);
  };
  const action = () => {
    const fix = s().fix;
    if (fix) return { label: fix, onPress: () => openSetup({ integration: props.entry.id, again: props.p.id }) };
    if (pair()) return undefined;
    return { label: t("settingsInline.auth.testConnection"), busy: testing() ? t("settingsInline.deviceConnections.testing") : undefined, onPress: () => void test() };
  };
  const title = () => signInTitle(props.entry, props.p, props.k);
  const where = () => machineFacts(props.entry, props.k, props.p, machines(), machines.loaded());
  const account = () => accountSays(props.entry, props.p, where().find((f) => f.name === t("settingsInline.projectPage.machine"))?.value, machines.loaded());
  const testToo = () => authStateOf(props.p) === "unchecked" && !!s().fix && !pair();
  const checked = () => checkedSays(lastTested(`${props.entry.id}/${props.p.id}`, checkedAt(props.p)));
  const err = () => (errorSaysMore(props.p) ? healthError(props.p) : "");
  const lastError = () => err() && lastErrorSays(err(), s().why, !!healthErrorDetails(props.p));
  const rules = useRules();
  const reauth = () => autoReauthSays(autoReauthOf(rules.rows(), props.entry.id, props.p.slug));
  return (
    <LSection name={title()} id="int-sign-in" action={action()}>
      <LRows label={title()}>
        <Show
          when={pair()}
          fallback={
            <Show when={account()}>{(a) => <LRow find="Account" name={t("settingsInline.harnesses.account")} value={a()} />}</Show>
          }
        >
          <LRow find={props.entry.setup.extension_pair?.stores_label ?? "Browser"} name={props.entry.setup.extension_pair?.stores_label ?? t("settingsInline.profile.browser")} value={browser()} />
        </Show>
        <Show when={provider()}>{(n) => <LRow find="Signs in with" name={t("settingsInline.git.signs")} value={n()} />}</Show>
        <Show when={props.p.host}>{(h) => <LRow find="Server" name={t("settingsInline.git.server")} end={<code title={h()}>{h()}</code>} />}</Show>
        <For each={fieldFacts(way(), props.p.fields)}>{(f) => <LRow name={f.name} end={f.code ? <code title={f.value}>{f.value}</code> : undefined} value={f.code ? undefined : f.value} />}</For>
        <LRow
          find="Status" name={t("settingsInline.updates.status")}
          line={s().why || undefined}
          value={testing() ? <Spin label={t("settingsInline.deviceConnections.testing")} /> : s().word}
          fault={!testing() && s().fault}
          end={
            // Unchecked with its sign-in as the section's action: Test connection stays here, for one that is fine.
            testToo() && !testing() ? (
              <button type="button" class="u-btn" onClick={() => void test()}>
                {t("settingsInline.auth.testConnection")}
              </button>
            ) : undefined
          }
        />
        <FactRows facts={where()} />
        <LRow find="Last checked" name={t("settingsInline.detail.lastChecked")} value={testing() ? undefined : checked()} />
        <Show when={!testing() && lastError()}>
          {(e) => (
            <>
              <LRow find="Last error" name={t("settingsInline.detail.lastError2")} line={e()} class="um-int-err" />
              <ErrorDetailsRow details={healthErrorDetails(props.p)} />
            </>
          )}
        </Show>
        {/* A vault that unlocks per lease says how it stands on its own row: what the connection kept is not said beside it. */}
        <FactRows facts={endsOf(props.entry, hasFeature("vault_lease") && isLeaseVault(props.entry) ? undefined : props.k, [props.p], rows.grants())} />
        <Show when={hasFeature("vault_lease") && isLeaseVault(props.entry)}>
          <VaultRow integration={props.entry.id} profiles={[props.p]} />
        </Show>
        <Show when={autoReauthEligible(props.entry)}>
          <LRow name={AUTO_REAUTH.name} line={rules.loaded() ? reauth().line : undefined} value={rules.loaded() ? reauth().value : undefined} label={rules.loaded() ? `${AUTO_REAUTH.name}${colon()}${reauth().value}` : AUTO_REAUTH.name} onOpen={() => openIntegrations(props.entry.id)} />
        </Show>
      </LRows>
    </LSection>
  );
}

/** Can do: the level, the places it is held lower in, and what the level lets it do. */
function CanDo(props: { entry: Entry; k: ConnectionRow | undefined; p: ProfileRow; places: readonly PlaceRef[] }): JSX.Element {
  const rows = integrationRows();
  const offered = () => offeredLevels(props.entry);
  const own = () => profileLevel(props.entry, props.p);
  /** The level it works at: one kept above what is offered now (an old Admin) is held to the highest offered. */
  const held = () => clampLevel(props.entry, own()) ?? own();
  const lower = () => offered().filter((l) => rankOf(l) < rankOf(held()));
  /** The lowest level offered, where this profile is kept under them all: agents can run nothing on it until it is raised. */
  const raiseTo = () => raiseNeeded(props.entry, own()) ?? null;
  /** The level the choice shows: the one it works at, or its own, which is none of them, until it is raised. */
  const level = () => workingLevel(props.entry, props.p);
  const signsInAgain = () => profileSignsIn(props.entry, props.p, props.k);
  /**
   * What that means and what ends it, in the terms of what the row ends with. The level it is kept at is not said: nothing
   * here offers it. Said calmly, as every reason here is: red is a state's word alone.
   */
  const droppedLine = () => (raiseTo() ? t(offered().length > 1 ? "settings.profile.agentsCannotUntil.choose" : "settings.profile.agentsCannotUntil.raise") : undefined);
  const policy = (pl: PlaceRef) => policyFor(rows.policies(), pl.place, props.entry.id);
  // The places that name this profile, and the ones of those where it is held lower.
  const named = () => props.places.filter((pl) => !policy(pl)?.all_profiles && namedLevel(policy(pl), props.p, offered()) !== NONE);
  const limited = () => named().filter((pl) => rankOf(namedLevel(policy(pl), props.p, offered()) as Level) < rankOf(held()));
  const free = () => named().filter((pl) => !limited().includes(pl));

  const [raise, setRaise] = createSignal<Level | null>(null);
  const [lowering, setLowering] = createSignal<Level | null>(null);
  const [busy, setBusy] = createSignal(false);
  /** Why a level was refused, and which: the confirm of another never says it. */
  const [why, setWhy] = createSignal<{ to: Level; says: string } | null>(null);
  /** The level a confirm is open for: a raise or a lower one, never both. */
  const asked = () => raise() ?? lowering();
  const whyHere = () => (why()?.to === asked() ? (why()?.says ?? "") : "");
  /** The level last written, kept past Cancel: its answer is its own confirm's alone. */
  let writing: Level | null = null;
  const late = lateAnswer({ id: () => refusedId(`${props.p.id}:level`), open: () => asked() === writing });
  /** As a confirm opens for `to`: again while it is written, it is the same press; one refused while closed says why once. */
  const opening = (to: Level) => {
    if (!late.opened([to]) && !busy()) setWhy(null);
  };
  const change = async (to: Level) => {
    const how = levelChange(level(), to, signsInAgain());
    if (how === "same") return;
    // A raise is asked first: the choice goes back, and the level rises only once it is agreed to and, where the profile
    // signs in, the sign-in has answered.
    if (how !== "now") {
      opening(to);
      return void setRaise(to);
    }
    // A hosted MCP server's sign-in is let go as the level is lowered: asked first, the choice goes back meanwhile.
    if (lowerSignsOut(props.entry, props.p)) {
      opening(to);
      return void setLowering(to);
    }
    const a = await profileUpdate({ profile: props.p.id, capability_tier: to });
    if (!a.ok) toast({ text: plainWords(a.reason, t("settingsInline.settings.notSaved")) || t("settingsInline.settings.notSaved"), tone: "fault" });
  };
  /** Writes a level agreed to. A refusal is said by its own confirm, or in a toast once that is closed or the page left. */
  const write = async (to: Level, how: "raised" | "lowered") => {
    const { id, name } = props.p;
    writing = to;
    setBusy(true);
    // Only the toast's id is taken: nothing here leads anywhere, so where the member goes meanwhile is not asked.
    late.pressed()();
    const a = await profileUpdate({ profile: id, capability_tier: to });
    setBusy(false);
    if (!a.ok) {
      setWhy({ to, says: whySays(a.reason, t("settingsInline.settings.notSaved")) });
      return late.refused([to], refusedToast(how === "raised" ? t("settings.profile.notRaised", { name, levelWord: levelWord(to) }) : t("settings.profile.notLowered", { name, levelWord: levelWord(to) }), plainWords(a.reason, "")));
    }
    // Another level asked for meanwhile keeps its confirm.
    if (asked() === to) {
      setRaise(null);
      setLowering(null);
    }
    late.done();
    toast(how === "raised" ? t("settingsInline.setupSheet.raised", { name, levelWord: levelWord(to) }) : t("settings.profile.lowered", { name, levelWord: levelWord(to) }));
  };
  const confirmLower = () => {
    const to = lowering();
    if (to && !busy()) void write(to, "lowered");
  };
  const confirmRaise = () => {
    const to = raise();
    if (!to || busy()) return;
    if (!signsInAgain()) return void write(to, "raised");
    setRaise(null);
    // The sign-in is at the level asked for; the sheet writes it once that has answered.
    openSetup({ integration: props.entry.id, again: props.p.id, level: to });
  };
  const raising = () => (raise() ? raiseSays(props.entry, props.p, raise()!, signsInAgain()) : undefined);
  const limit = (pl: PlaceRef, v: string) => setProfileAccess(props.entry.id, pl.place, policy(pl), props.p, v === FULL ? own() : (v as Level), offered(), profilesOf(rows.profiles(), props.entry.id)).then((a) => wroteOf(a));
  const addLimit = (key: string) => {
    const pl = free().find((x) => x.key === key);
    const to = lower()[0];
    if (pl && to) void limit(pl, to).then((w) => w !== true && toast({ text: typeof w === "string" ? w : t("settingsInline.settings.notSaved"), tone: "fault" }));
  };
  /** What the level lets it do: none under the lowest level offered, where it can do nothing until raised, and never
      "Reads only" under the one level "Read-only", which says it twice. */
  const lines = () => {
    if (rankOf(own()) < rankOf(held())) return [];
    const words = permissionsFor(wayOf(props.entry, props.p), held());
    if (words.length) return words;
    return offered().length === 1 && held() === "read_only" ? [] : [CAN[held()]];
  };
  return (
    <LSection find="Can do" name={t("settingsInline.setupSheet.canDo")} id="int-can">
      <LRows label={t("settingsInline.setupSheet.canDo")}>
        {/* One level is said, not chosen. A profile kept under every level offered says so, with the way up: a button where
            one is offered, the choice itself (none of it taken) where there are several. */}
        <Show
          when={offered().length > 1}
          fallback={
            <LRow
              find="Level" name={t("settingsInline.profile.level")}
              value={raiseTo() ? undefined : levelWord(held())}
              line={droppedLine()}
              end={raiseTo() ? <button type="button" class="u-btn" onClick={() => void change(raiseTo()!)}>{t("settingsInline.setupSheet.raise", { levelWord: levelWord(raiseTo()!) })}</button> : undefined}
            />
          }
        >
          <SegRow name={t("settingsInline.profile.level")} value={level()} options={levelChoices(props.entry)} line={droppedLine()} onChange={(v) => change(v)} />
        </Show>
      </LRows>
      <Show when={limited().length}>
        <p class="um-int-say um-int-after">{t("settings.profile.heldLowerChangeUnderAccess", { said: said(limited().map((pl) => pl.name)) })}</p>
      </Show>
      <Scopes lines={lines()} label={t("settings.profile.whatLetsDo", { lowLevel: lowLevel(held()) })} />
      <Show when={lower().length && free().length}>
        <LActs>
          <Menu
            label={t("settings.profile.addLimit")}
            triggerClass="u-btn"
            trigger={
              <>
                <Ic i="i-plus" class="u-ic" />
                <span>{t("settings.profile.addLimit2")}</span>
              </>
            }
            items={free().map((pl) => ({ value: pl.key, label: pl.name }))}
            onSelect={addLimit}
          />
        </LActs>
      </Show>
      <Confirm
        open={!!raise()}
        title={raising()?.title ?? ""}
        lead={raising()?.lead ?? ""}
        ok={raising()?.ok ?? t("settingsInline.setupSheet.raise2")}
        busy={busy()}
        why={whyHere()}
        onOk={confirmRaise}
        onCancel={() => setRaise(null)}
      />
      <Confirm
        open={!!lowering()}
        title={lowering() ? lowerSays(props.p, lowering()!).title : ""}
        lead={lowering() ? lowerSays(props.p, lowering()!).lead : ""}
        ok={t("settings.profile.lower2")}
        busy={busy()}
        why={whyHere()}
        onOk={confirmLower}
        onCancel={() => setLowering(null)}
      />
    </LSection>
  );
}

/** Access: the places this profile reaches, and its level in each. */
function Access(props: { entry: Entry; p: ProfileRow; places: readonly PlaceRef[] }): JSX.Element {
  const rows = integrationRows();
  const offered = () => offeredLevels(props.entry);
  const policy = (pl: PlaceRef) => policyFor(rows.policies(), pl.place, props.entry.id);
  const whole = () => props.places.filter((pl) => policy(pl)?.all_profiles);
  const options = () => {
    const up = levelsUpTo(offered(), props.p.capability_tier);
    // "Can use" only where it offers no levels at all: a profile whose own level is under every offered one may be
    // given nothing here (the hub would refuse it, and the resolver gives it nothing).
    const can = offered().length ? [] : [{ value: props.p.capability_tier ?? "standard", name: t("settings.profile.canUse") }];
    return [{ value: NONE, name: t("settingsInline.catalog.noAccess") }, ...(up.length ? up.map(levelOption) : can)];
  };
  const value = (pl: PlaceRef) => {
    const v = namedLevel(policy(pl), props.p, offered());
    return v !== NONE && !offered().length ? (props.p.capability_tier ?? "standard") : v;
  };
  return (
    <LSection find="Access" name={t("settingsInline.detailParts.access")} id="int-reach">
      <LRows label={t("settings.profile.whoMayUse", { name: props.p.name })}>
        <For each={[...props.places]} keyed={(pl) => pl.key}>
          {(pl) => (
            <Show
              when={!policy(pl())?.all_profiles}
              fallback={<LRow name={pl().name} value={t("settingsInline.catalog.everyProfile", { lowLevel: lowLevel(accessOf(policy(pl()), [props.p])[0]?.level ?? policy(pl())?.max_capability_tier ?? "standard") })} />}
            >
              <LChoice name={pl().name} value={value(pl())} options={options()} onChange={(v) => setProfileAccess(props.entry.id, pl().place, policy(pl()), props.p, v as Level | typeof NONE, offered(), profilesOf(rows.profiles(), props.entry.id)).then((a) => wroteOf(a))} />
            </Show>
          )}
        </For>
      </LRows>
      <Show when={whole().length}>
        <p class="um-int-say um-int-after">{t(whole().length === 1 ? "settings.profile.usesEveryProfileOneToo.one" : "settings.profile.usesEveryProfileOneToo.many", { said: said(whole().map((pl) => pl.name)), name: backendName(props.entry) })}</p>
      </Show>
    </LSection>
  );
}

/** Git: how it clones, its key, pull requests, its server, and where it came from. */
function Git(props: { entry: Entry; p: ProfileRow; here: string }): JSX.Element {
  const accounts = gitRows();
  const git = (): GitProfileConfig => props.p.git_config ?? { forge: props.entry.id };
  const account = () => props.p.account_label || props.p.name;
  const readOnly = () => props.p.capability_tier === "read_only";
  const legacy = () => {
    const id = git().legacy_git_account;
    return id ? accounts.accounts().find((g) => str(g.id) === id) : undefined;
  };
  const save = (next: Partial<GitProfileConfig>) => profileUpdate({ profile: props.p.id, git: { ...git(), ...next } });
  const [askSsh, setAskSsh] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const clone = async (how: "https" | "ssh") => {
    if (how === (git().clone_mode ?? "https")) return;
    // SSH asks first where there is no key known yet: the choice goes back until it is agreed.
    if (how === "ssh" && !git().ssh_key_summary) {
      setWhy("");
      return void setAskSsh(true);
    }
    const a = await save({ clone_mode: how });
    if (!a.ok) toast({ text: plainWords(a.reason, t("settingsInline.settings.notSaved")) || t("settingsInline.settings.notSaved"), tone: "fault" });
  };
  /** SSH with the key the machine already has: Pill makes none, and says only what it did. */
  const useSsh = async () => {
    setBusy(true);
    const a = await save({ clone_mode: "ssh" });
    setBusy(false);
    if (!a.ok) return void setWhy(whySays(a.reason, t("settingsInline.settings.notSaved")));
    setAskSsh(false);
    toast(t("settings.profile.clonesSsh"));
  };
  return (
    <LSection find="Git" name={t("settings.profile.git")} id="int-git">
      <LRows label={t("settings.profile.git")}>
        <SegRow
          name={t("settings.profile.clone")}
          value={git().clone_mode ?? "https"}
          options={[
            { value: "https", name: "HTTPS" },
            { value: "ssh", name: "SSH" },
          ]}
          onChange={(v) => clone(v)}
        />
        <Show when={git().clone_mode === "ssh"}>
          <LRow find="SSH key" name={t("settings.profile.sshKey")} line={t("settings.profile.on", { here: props.here })} value={git().ssh_key_summary || t("settings.profile.machinesOwn")} />
        </Show>
        <LSwitch
          find="Pull requests" name={t("settings.profile.pullRequests")}
          line={readOnly() ? t("settings.profile.readOnlyCannotOpenThem") : undefined}
          checked={!readOnly() && !!git().prs_enabled}
          disabled={readOnly()}
          onChange={async (on) => wroteOf(await save({ prs_enabled: on }))}
        />
        <Show when={git().base_url}>{(u) => <LRow find="Server" name={t("settingsInline.git.server")} end={<code>{u()}</code>} />}</Show>
        <Show when={legacy()}>{(g) => <LRow find="Git account" name={t("settingsInline.git.gitAccount")} line={t("settingsInline.detail.gitSettings")} value={gitLabel(g())} />}</Show>
      </LRows>
      <Confirm
        open={askSsh()}
        title={t("settings.profile.cloneSsh")}
        lead={t("settings.profile.clonesOwnSshKeyPill", { here: cap(props.here), account: account(), here2: props.here })}
        ok={t("settings.profile.useSsh")}
        busy={busy()}
        why={why()}
        onOk={() => void useSsh()}
        onCancel={() => setAskSsh(false)}
      />
    </LSection>
  );
}

/** Remove (or revoke a browser's pairing), last: the last profile's confirm disconnects the integration. */
function Remove(props: { entry: Entry; k: ConnectionRow | undefined; p: ProfileRow; here: string; places: readonly PlaceRef[]; go: GoTo }): JSX.Element {
  const rows = integrationRows();
  const routines = useRoutinesUsing(() => props.entry);
  const [asking, setAsking] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const pair = () => props.entry.auth === "extension_pair";
  const last = () => profilesOf(rows.profiles(), props.entry.id).length <= 1;
  /** Dia still connected, on Chrome's page: Dia's own already goes by its own name. */
  const others = () => unifiedChildrenOf(props.entry.id).some((id) => !!connectionOf(rows.connections(), id));
  /**
   * Where the last one's Disconnect goes back to: Your Browser's page while another browser on it stays connected, from
   * Chrome's page or Dia's, as with one of two paired; else the list.
   */
  const back = (): string[] => {
    const page = shownAs(props.entry.id);
    return unifiedIds(page).some((id) => id !== props.entry.id && !!connectionOf(rows.connections(), id)) ? [page] : [];
  };
  const says = () => removeSays(props.entry, props.k, props.p, last(), props.here, others());
  const uses = () =>
    props.places
      .filter((pl) => {
        const pol = policyFor(rows.policies(), pl.place, props.entry.id);
        return !!pol && (pol.all_profiles || accessOf(pol, [props.p]).length > 0);
      })
      .map((pl) => pl.name);
  const groups = () => profileStops(uses(), routines(), props.entry, props.p, last());
  const late = lateAnswer({ id: () => refusedId(props.p.id), open: asking });
  const go = async () => {
    // Read before the call: the profiles change under the page as soon as it is answered.
    const { entry, k, p, here } = props;
    // Never over a list still on its way: one of two would be taken for the last, and the other's pairing left behind.
    if (!rows.profilesLoaded()) return;
    const name = goesAs(entry, p, others());
    const wasLast = last();
    const to = wasLast ? back() : [entry.id];
    const paired = pair();
    setBusy(true);
    const stayed = late.pressed();
    const node = profileMachine(k, p);
    // The pairing revoked and the sign-in's secrets forgotten on its machine first, then the row (P1-2).
    const a = wasLast && k ? await disconnectAll(entry.id, k.id, [p], { pair: paired, node }) : await removeProfile(entry.id, p, { pair: paired, node });
    const still = stayed();
    setBusy(false);
    if (!a.ok) {
      setWhy(whySays(a.reason, wasLast ? t("settingsInline.agentManagedSandboxes.notDisconnected") : paired ? t("settings.profile.notRevoked") : t("settingsInline.places.notRemoved")));
      return late.refused([p.id], refusedToast(wasLast ? t("settingsInline.browserDetail.didNotDisconnect2", { name }) : paired ? t("settings.profile.pairingNotRevoked", { name: p.name }) : t("settings.profile.profileNotRemoved", { name: p.name }), plainWords(a.reason, "")));
    }
    setAsking(false);
    // The last one takes the integration with it, and so what its own Disconnect was refused.
    late.done(...(wasLast ? [refusedId(entry.id)] : []));
    // Your Browser's page, or Dia's, gone by this one: a Disconnect there that stopped part way no longer stands as it
    // said ("Dia is still connected."). A sign-in it left behind still does, so that is said here instead.
    const earlier = wasLast && unifiedIds(shownAs(entry.id)).length > 1 ? takeRefused() : [];
    const done = wasLast ? t("settingsInline.detail.disconnected.yes", { name }) : paired ? t("settings.profile.sPairingRevoked", { name: p.name }) : t("settings.profile.profileRemoved", { name: p.name });
    const left = leftAfter(entry, k, [p], a, here);
    if (earlier.length) toast(doneSays(name, [...earlier, { names: p.name, one: true, left, of: entry.id }]));
    else toast(doneToast(done, left));
    if (still) props.go("integrations", to);
  };
  return (
    <>
      <LDanger
        label={rows.profilesLoaded() && last() ? t("settingsInline.area.disconnect", { name: goesAs(props.entry, props.p, others()) }) : pair() ? t("settings.profile.revokePairing") : t("settings.profile.removeProfile2")}
        disabled={!rows.profilesLoaded()}
        onPress={() => {
          // Opened again while it runs, it is the same press; one refused while this was closed says why once.
          if (!late.opened([props.p.id]) && !busy()) setWhy("");
          setAsking(true);
        }}
      />
      <Confirm open={asking()} title={says().title} lead={says().lead} ok={says().ok} danger busy={busy() || !rows.profilesLoaded()} why={why()} onOk={() => void go()} onCancel={() => setAsking(false)}>
        <StopsRows groups={groups()} />
      </Confirm>
    </>
  );
}
