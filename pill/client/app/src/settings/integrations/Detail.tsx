// Settings → Integrations: one integration's page (INTEGRATIONS_UNIFIED_SPEC 7.1; the preview's `int-4-detail.js`).
//
// Before it is connected: its line, what sets it apart, the one way in ("Connect", or "Add Web Browser" where there
// is no account), how it is set up (SetupGuide.tsx), what it could wake an agent on and what would run. Where no machine
// can keep it, a note says so in the primary's place, with "Add a machine" under it.
//
// Once it is, in this order: Health (a fact a row: its state, what it affects, when it was last checked, what ends by
// itself, its access level; the fix as the section's action), Profiles (each with its account or its machine, and its
// level), Access (each project and Personal & Home, each row opening that place's sheet), Signs in for (the connections
// that sign in through this tool), Runs on (the machine, moved only after a confirm; or, for an entry that keeps a
// machine for each profile, the "Other machines and sandboxes" switch, drawn only where every machine that keeps it
// holds calls from elsewhere in its own sandbox: Ruling 42), Triggers, What they wake, What runs, and Disconnect last,
// with what stops listed in its confirm.
//
// A paired browser (Your Browser, `extension_pair`) keeps this order and says four things its own way: Health ends in
// "Test connection" (each browser tested in turn, so the one that did not answer is named) and says when it was last
// checked; a profile is a browser, with its machine under its name; the section's action is "Pair another browser";
// and its "Runs on" is the switch alone. Whether a browser answers is what its machine's checklist and the tests say.
//
// Disconnecting forgets each profile's secrets on its machine first, and revokes each browser's pairing.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Btn, Confirm, Spin, toast } from "../../kit";
import { Ic, str } from "../../ui";
import { useRows } from "../../sync";
import { hasFeature } from "../../features";
import { countdown } from "../../asks/spendApproval";
import { LChoice, LSwitch } from "../Form";
import type { LOption } from "../Form";
import { stopLine } from "../Overlay";
import type { Stop } from "../Overlay";
import { LActs, LDanger, LEmpty, LPage, LRow, LRows, LSection } from "../DetailParts";
import type { GoTo } from "../areaPage";
import { gitLabel, gitRows } from "../Git";
import { plainWords } from "../../shell/refusals";
import { browserIdOf, browserOnline, connectionOf, disconnectAll, hostBlocked, hostConnected, integrationRows, lastTested, leftAfter, nodeCapabilities, noteTested, pairPoll, pairStep, profilesOf, sandboxesIntegrations, secretLeaseLock, setAutoReauth, testProfiles, triggerRuntime, updateConnection, useCatalog, useMachines, useRules } from "./api";
import type { HostBlocked } from "./api";
import { lastErrorSays } from "./lastError";
import { doneToast, lateAnswer, refusedId, refusedToast, whySays } from "./lateAnswer";
import { AUTH_STATE_WORD, inEnglishName, EACH_MACHINE as EACH, VAULT_LOCKED, VAULT_OPEN, isGitForge, isLeaseVault, listedTriggers, vaultAtRest, accessKey, accessSays, authStateOf, authTone, autoReauthEligible, autoReauthState, cap, checkedAt, checkedSays, count, eachMachine, eligible, entryOf, failingProfiles, health, healthError, healthErrorDetails, hostedByHub, howSays, hubIn, hubName, levelWord, licenseSays, liveRoutine, machineIn, needs, policyFor, profileMachine, profileSignsIn, profilesSay, routinePlace, said, serverRow, signsInWith, profilesNeeded, triggerIn, vaultOpenUntil, versionSays, statusHint, STATUS_WORD, withReason, accessLevelSays, profileLocked, vaultShut, unifiedChildrenOf, browsersIn, profilesNow, accessWaits, listedMachine, workingLevel } from "./catalog";
import { useCameOnce } from "./rows";
import type { ConnectionRow, Entry, Health, Machine, ProfileRow, Trigger, Fact, ThreadGrantRow } from "./types";
import { openSetup } from "./launch";
import { Apart, ErrorDetailsRow, FactRows, IntegrationIcon, ToolSays } from "./parts";
import { SetupGuide, guided } from "./SetupGuide";
import { AccessRows } from "./AccessRows";
import { AccessSheet, placesUsing, toolAccessSays, usePlaces, who, wroteOf } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { TriggerRoutineSheet } from "./TriggerRoutineSheet";
import { StripeLinkWallet } from "./StripeLinkWallet";
import { LINK_ID } from "./stripeLink";
import { BrowserDetail } from "./BrowserDetail";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { colon, semicolon } from "../commas";
import { fullStop, joinSentences, nameGap } from "../../i18n/join";

// ------------------------------------------------------------------ words (pure: the unit tests read them)

/** A sentence from a catalog line: its own full stop. */
export const sentence = (s: string): string => (s && !/[.!?。！？]$/.test(s.trim()) ? s.trim() + fullStop(s) : s.trim());

/** Each profile keeps its own machine (Rulings 8 and 43): Your Browser, Docker, Tailscale and iMessage, drawn alike. */
export const EACH_MACHINE: ReadonlySet<string> = EACH;
/** The one rule (`eachMachine` in catalog.ts), as this page names it. */
export const keepsEach = (e: Pick<Entry, "id" | "perMachine"> & Partial<Pick<Entry, "local" | "auth">>): boolean => eachMachine(e);

/**
 * What coming back to a profile is called, and the word for having left: allow, pair, or sign in again. A vault is
 * signed in to again as any other is, never unlocked here: it unlocks each time in Inbox (NI-W4).
 */
export function againWords(e: Pick<Entry, "auth">): [fix: string, gone: string] {
  if (e.auth === "local_permission") return [t("settingsInline.setupSheet.allowAgain2"), t("settingsInline.catalog.notAllowed")];
  if (e.auth === "extension_pair") return [t("settingsInline.catalog.pairAgain"), t("settingsInline.catalog.notPaired")];
  return [t("settingsInline.deviceConnections.signAgain"), t("settingsInline.deviceConnections.signedOut")];
}

/**
 * A profile's word at the end of its row: its level while it is signed in, else Needs attention (in the fault colour) or
 * Disconnected, with the reason ("Signed out", "Locked") as `detail` for the row's second line. `perLease`: the hub offers a vault's
 * unlock per lease (`vault_lease`), so a vault at rest reads as any profile signed in. Its level is the one it works at
 * (`workingLevel`), as its own page and Health's Access level say it.
 */
export function profileState(e: Pick<Entry, "auth" | "tier"> & Partial<Pick<Entry, "levels">>, k: ConnectionRow | undefined, p: ProfileRow, machines: readonly Machine[], online?: boolean, perLease = false): { word: string; fault: boolean; detail?: string } {
  const at = profileMachine(k, p);
  const m = machines.find((x) => x.id === at);
  const wrong = (detail: string, fault = true) => ({ word: fault ? STATUS_WORD.attention : STATUS_WORD.disconnected, fault, detail });
  if (e.tier !== "remote" && m && m.heard !== false && !m.connected) return wrong(t("settingsInline.catalog.notAnswering"));
  if (p.auth_state === "expired") return wrong(againWords(e)[1]);
  if (e.auth === "extension_pair" && online === false) return wrong(t("settingsInline.catalog.notAnswering"));
  if (p.auth_state === "permission_revoked") return wrong(t("settingsInline.catalog.notAllowed"));
  // Every other state the record keeps says itself (IH-1); only a profile signed in shows its level, a vault at rest
  // among them where it unlocks per lease.
  if (!(perLease && isLeaseVault(e)) && profileLocked(k, p)) return wrong(AUTH_STATE_WORD.locked, false);
  const st = authStateOf(p);
  if (st !== "ok" && !(perLease && vaultAtRest(e, p))) return wrong(AUTH_STATE_WORD[st], authTone(st) === "fault");
  return { word: levelWord(e.levels?.length ? workingLevel({ levels: e.levels }, p) : p.capability_tier), fault: false };
}

/** Reasons that are the one profile's own: with a single profile the word says it all, its name nothing more. */
const ONE_PROFILE_SAYS = (): ReadonlySet<string> => new Set([t("settingsInline.deviceConnections.signedOut"), t("settingsInline.catalog.notPaired"), t("settingsInline.catalog.notAllowed"), AUTH_STATE_WORD.missing_binary, AUTH_STATE_WORD.unreachable, AUTH_STATE_WORD.unchecked]);

/**
 * The line under Health's Status: why it is not connected, in a word or two ("Signed out"). Whose it is, and which machine,
 * are rows of their own (`Health.facts`). Nothing while it is connected.
 */
export function healthDetailLine(h: Pick<Health, "word" | "status" | "why" | "line" | "facts">, profileCount: number): string | undefined {
  if (h.word === STATUS_WORD.connected) return undefined;
  if (h.line) return h.line;
  if (h.status && (h.facts || (profileCount <= 1 && ONE_PROFILE_SAYS().has(h.status)))) return h.status;
  return statusHint(h) || undefined;
}

/** The machines that keep it: each profile's own where it keeps one for each, else the connection's. */
export function hostsOf(e: Pick<Entry, "id" | "perMachine"> & Partial<Pick<Entry, "local" | "auth">>, k: ConnectionRow | undefined, profiles: readonly ProfileRow[]): string[] {
  if (keepsEach(e) && profiles.length) return [...new Set(profiles.map((p) => profileMachine(k, p)).filter(Boolean))];
  return k?.default_node_id ? [k.default_node_id] : [];
}

/**
 * Ruling 42: the "Other machines and sandboxes" switch is drawn only where every machine that keeps it holds a call
 * from elsewhere in its own sandbox. `cannot`: the machines that do not, for the sentence said in its place.
 */
export function othersGate(hosts: readonly string[], sandboxes: (node: string) => boolean): { open: boolean; cannot: string[] } {
  const cannot = hosts.filter((h) => !sandboxes(h));
  return { open: hosts.length > 0 && !cannot.length, cannot };
}

/**
 * Whether a call from elsewhere lets it in on one machine that keeps it, as the hub decides it: a machine that is gone
 * (no longer listed, once the machines have come) never does; a tool waits on that machine's sandbox (Ruling 42),
 * which may hold an offline tool alone; an MCP server is reached through Pill's bridge and does not, as a plugin's does
 * not (`pluginLetsIn`).
 */
export function entryLetsIn(e: Pick<Entry, "raw">, node: string, machines: readonly Pick<Machine, "id">[], loaded: boolean, sandboxes: (node: string, offline: boolean) => boolean | undefined): boolean {
  if (loaded && !machines.some((m) => m.id === node)) return false;
  return e.raw?.runtime?.mode === "stdio_mcp" || sandboxes(node, e.raw?.runtime?.offline === true) === true;
}

/** Who may use an entry that only threads on its own machine use, in one sentence. */
export function othersSays(e: Pick<Entry, "auth">, on: boolean, names: readonly string[]): string {
  const pair = e.auth === "extension_pair";
  if (on) return pair ? t("settingsInline.detail.agentsOtherMachinesCloudSandboxes") : t("settingsInline.detail.agentsOtherMachinesCloudSandboxes2", { said: said(names) || t("settingsInline.git.machine") });
  if (names.length === 1) return t("settingsInline.detail.onlyThreadsCanUse", { names: names[0]! });
  return pair ? t("settingsInline.detail.onlyThreadsBrowsersOwnMachine") : t("settingsInline.detail.onlyThreadsProfilesOwnMachine");
}

/** A machine that keeps it, not listed yet before the machines have come: never named, never said to be gone. */
export const UNHEARD_HOST = () => t("settingsInline.git.machine");

/** Why a machine that keeps it shuts others out: `hostBlocked`'s reason, or `gone` where it is no longer listed. */
export type ShutWhy = HostBlocked | "gone";

/**
 * Said in the switch's place where a machine that keeps it is not let open yet (Ruling 42), each for its own reason: a
 * machine that is offline or has not been heard from yet is never said to be one that cannot, and one that is gone is
 * counted, never named. `names`: the machines still listed that keep it; with none, who may use it goes unsaid.
 * `triggersOf`: its name where the owner's switch is on and its triggers run outside the sandbox (`triggersOutside`), else
 * "". The hub then still runs them for a thread on another machine where that machine cannot sandbox, so "only threads on
 * it" would be untrue: what threads elsewhere can still use is said in its place, next to the machine it is true of. It
 * names who uses them, as the Triggers just below may say that Pill starts no routine from them, and whose they are, as
 * "its" would be the machine's.
 */
export function othersCannot(e: Pick<Entry, "auth">, blocked: ReadonlyArray<{ name: string; why: ShutWhy }>, names: readonly string[], triggersOf = ""): string {
  // No machine keeps it yet: there is nothing to let other machines reach.
  if (!blocked.length) return t("settingsInline.detail.onceProfileMachineOtherMachines", { othersSays: othersSays(e, false, names) });
  // "its machine" said once (r5, M5): two machines not listed yet, before the machines have come, are both that. Two
  // machines listed under one name stay two. The gone are counted, never named, so each counts.
  const of = (why: ShutWhy) =>
    blocked
      .filter((b) => b.why === why)
      .map((b) => b.name)
      .filter((n, i, all) => n !== UNHEARD_HOST() || all.indexOf(n) === i);
  const lines: string[] = [];
  const gone = blocked.filter((b) => b.why === "gone").length;
  if (gone) lines.push(gone === 1 ? t("settingsInline.detail.machineKeepsGoneSoOther") : t("settingsInline.detail.machinesKeepGoneSoOther", { gone }));
  const cannot = of("cannot");
  if (cannot.length) lines.push(t(cannot.length === 1 ? "settingsInline.detail.cannotHoldCallsOtherMachines.one" : "settingsInline.detail.cannotHoldCallsOtherMachines.many", { said: cap(said(cannot)) }));
  const run = !!triggersOf && cannot.length > 0;
  if (run) lines.push(t("settingsInline.detail.threadsElsewhereOnlyTriggers", { name: triggersOf }));
  const offline = of("offline");
  if (offline.length) {
    const one = offline.length === 1;
    lines.push(t(one ? "settingsInline.detail.offlineSoPillCannotConfirm.yes" : "settingsInline.detail.offlineSoPillCannotConfirm.no", { said: cap(said(offline)) }));
  }
  const unknown = of("unknown");
  if (unknown.length) lines.push(t("settingsInline.detail.pillHasNotHeardYet", { said: said(unknown) }));
  // No machine still listed keeps it (its one machine is gone): no "who may use it" to say.
  return joinSentences(...lines, names.length && !run ? othersSays(e, false, names) : "");
}

/**
 * Whether a tool's triggers run outside its machine's sandbox (the hub's `unconfined`). The manifest's own triggers:
 * `Entry.triggers` leaves out those an agent alone subscribes to (Uber's), from any machine.
 */
export const triggersOutside = (e: Partial<Pick<Entry, "raw">>): boolean => e.raw?.runtime?.mode !== "stdio_mcp" && !!e.raw?.runtime?.unconfined && !!e.raw.triggers?.length;

/**
 * Whether other machines and sandboxes reach it: on by default, for every entry, a machine's own (Docker, Dia) included.
 * The owner's `proxy_allowed: false` on its connection is the only off; a manifest can no longer shut it.
 */
export const othersOn = (k: Pick<ConnectionRow, "proxy_allowed"> | undefined): boolean => k?.proxy_allowed !== false;

/**
 * The confirm before other machines may use it again. A machine's own entry (Docker, Tailscale, Dia) says it acts with
 * that machine's own access (Rulings 36, 42), and how a call from elsewhere runs there: a tool's held in its sandbox, but
 * for its triggers where the hub runs them outside it (`unconfined`), an MCP server's on that machine through Pill's
 * bridge (never sandboxed). So does one that is on any machine but runs outside the sandbox (Uber's triggers). Any other
 * says only who can then reach it.
 */
export function othersAsk(e: Pick<Entry, "auth" | "name"> & Partial<Pick<Entry, "local" | "raw">>, profiles: number): { title: string; lead: string } {
  const need = t(profiles ? "settingsInline.detail.theyStillNeedAccessProfile.yes" : "settingsInline.detail.theyStillNeedAccessProfile.no");
  const mcp = e.raw?.runtime?.mode === "stdio_mcp";
  const outside = mcp ? !!e.raw?.runtime?.unconfined : triggersOutside(e);
  const how = t(mcp ? "settingsInline.detail.machineThroughPill" : outside ? "settingsInline.detail.hereSandboxedNotTriggers" : "settingsInline.detail.hereThroughPillHeldSandbox");
  const lead =
    e.auth === "extension_pair"
      ? t("settingsInline.detail.agentsRunAnotherMachineCloud")
      : e.local || outside
        ? t("settingsInline.detail.actsMachinesOwnAccessAgents", { name: e.name, how, need })
        : t("settingsInline.detail.agentsRunAnotherMachineCloud2", { need });
  return { title: t("settingsInline.detail.letOtherMachinesUse", { name: e.name }), lead };
}

/**
 * The confirm before a move: a sign-in is never copied, so it is made again on the machine it moves to. `from` is the
 * machine it leaves, by name; left empty where that machine is gone (nothing is left there to remove). Off a gone machine
 * with no sign-in, the title says where it goes: the lead is only what moves along with it ("Slack moves with it."), and
 * with nothing along there is none (Review 1 #25097 m3, #38746 m-a).
 */
export function moveSays(e: Pick<Entry, "name">, from: string, to: string, signs: number, along: readonly string[]): { title: string; lead: string } {
  const first = signs
    ? t(signs > 1 ? "settingsInline.detail.signAgainOnceEachProfile.yes" : "settingsInline.detail.signAgainOnceEachProfile.no", { to })
    : from
      ? t("settingsInline.detail.addedRemoved", { name: e.name, to, from })
      : "";
  const more = along.length ? t(along.length === 1 ? "settingsInline.detail.moves.one" : "settingsInline.detail.moves.many", { said: said(along, "integrations") }) : "";
  return { title: t("settingsInline.detail.move", { name: e.name, to }), lead: [first, more].filter(Boolean).join(" ") };
}

/**
 * The confirm before it is disconnected (or removed, where it has no profile), and its first sentence: the sign-ins that
 * go, counting only the profiles that sign in. With none, that it goes from its machine; a hosted server is on no
 * machine, so there the title and what stops say it all.
 */
export function leaveSays(e: Pick<Entry, "auth" | "name" | "tier"> & Partial<Pick<Entry, "raw" | "setup">>, k: Pick<ConnectionRow, "way"> | undefined, profiles: ReadonlyArray<Pick<ProfileRow, "provider">>, host: string): { title: string; lead: string; ok: string } {
  const n = profiles.length;
  const signed = profiles.filter((p) => profileSignsIn(e, p, k)).length;
  const verb = n ? t("settingsInline.agentManagedSandboxes.disconnect2") : t("settingsInline.settings.remove3");
  let lead: string;
  if (e.auth === "extension_pair" && n)
    lead = t(n === 1 ? "settingsInline.detail.workAgentsHaveOpenThere.one" : "settingsInline.detail.workAgentsHaveOpenThere.many", { v: n === 1 ? t("settingsInline.detail.pairingRevoked", { host }) : t("settingsInline.detail.pairingsRevoked", { n }) });
  else if (signed) lead = t("settingsInline.detail.removed", { v: signed === 1 ? t("settingsInline.detail.sign") : t("settingsInline.detail.signIns", { signed }), host });
  else lead = hostedByHub(e) ? "" : t("settingsInline.detail.removes", { host });
  return { title: t(n ? "settingsInline.profile.disconnect" : "settingsInline.detailParts.remove", { name: e.name }), lead, ok: verb };
}

/**
 * Health's action: the fix, worded for one profile or for the first of several ("Sign in: Work"). A sign-in not done
 * yet ("Sign in", "Pair", "Allow"): an Unchecked profile (a setup left before it finished) signs in again as itself,
 * and a connection with no profile yet starts its first.
 */
export function healthFix(e: Pick<Entry, "auth">, h: Health, profiles: readonly ProfileRow[]): { label: string; profile?: ProfileRow } | null {
  if (!h.fix || h.fix === t("settingsInline.auth.testConnection")) return null;
  if (h.fix === t("settingsInline.harnesses.sign2") || h.fix === t("settingsInline.catalog.pair") || h.fix === t("settingsInline.places.allow3")) {
    const open = profiles.filter((p) => authStateOf(p) === "unchecked");
    const first = open[0];
    return { label: open.length > 1 ? `${h.fix}${colon()}${first!.name}` : h.fix, ...(first ? { profile: first } : {}) };
  }
  const wrong = (p: ProfileRow) =>
    h.fix === t("settingsInline.setupSheet.allowAgain2") ? p.auth_state === "permission_revoked" : p.auth_state === "expired";
  const out = profiles.filter(wrong);
  const first = out[0] ?? profiles[0];
  const fix = h.fix === t("settingsInline.setupSheet.allowAgain2") ? t("settingsInline.setupSheet.allowAgain2") : againWords(e)[0];
  return { label: out.length > 1 ? `${fix.replace(/ again$/, "")}${colon()}${first!.name}` : fix, profile: first };
}

/** "Last checked" on an integration's page: the newest check of any profile, the connection's, or this screen's test. */
export function lastCheckedOf(integration: string, k: Pick<ConnectionRow, "last_tested_at"> | undefined, profiles: readonly ProfileRow[], now = Date.now()): string {
  return checkedSays(lastTested(integration, Math.max(k?.last_tested_at ?? 0, ...profiles.map(checkedAt))), now);
}

/**
 * "Last error" on an integration's page, where a check failed: the failing profile's error, named by the profile where
 * there are several. Null where none did, or where it only says again what the page does: the state (`errorSaysMore`), or
 * the line under Status, `why` (`lastErrorSays`), as the profile's own page leaves it out.
 */
export function lastErrorOf(profiles: readonly ProfileRow[], why = ""): { name: string; text: string; details: string } | null {
  for (const p of failingProfiles(profiles)) {
    const details = healthErrorDetails(p);
    // Of several, the line is about the ones signed out: another's error is never said by it.
    const text = lastErrorSays(healthError(p), profiles.length < 2 || p.auth_state === "expired" ? why : "", !!details);
    if (text) return { name: profiles.length > 1 ? t("settingsInline.detail.lastError", { name: p.name }) : t("settingsInline.detail.lastError2"), text, details };
  }
  return null;
}

/** What a test of every profile said, as a toast: passed, or the profiles that did not, or the hub's one reason. */
export function testedSays(tried: readonly ProfileRow[], failed: ReadonlyArray<{ profile: ProfileRow; reason: string }>): { text: string; fault: boolean } {
  if (!failed.length) return { text: t("settingsInline.detail.testPassed"), fault: false };
  if (tried.length > 1) return { text: t("settingsInline.detail.testFailed", { said: said(failed.map((f) => f.profile.name), "profiles") }), fault: true };
  return { text: plainWords(failed[0]!.reason, t("settingsInline.detail.testFailed2")) || t("settingsInline.detail.testFailed2"), fault: true };
}

/** A stretch of time: "42 minutes", "2 hours". */
export function span(ms: number): string {
  const m = Math.max(1, Math.round(ms / 60_000));
  return m < 90 ? t(m === 1 ? "settingsInline.detail.minutes.one" : "settingsInline.detail.minutes.many", { n: m }) : t(Math.round(m / 60) === 1 ? "settingsInline.nodeStorageModel.hours.one" : "settingsInline.nodeStorageModel.hours.many", { n: Math.round(m / 60) });
}

/** Whether a vault stands open for a time its connection kept: not run out, and no profile of it locked. */
const vaultStandsOpen = (k: Pick<ConnectionRow, "vault_state"> | undefined, profiles: readonly Pick<ProfileRow, "auth_state">[], now = Date.now()): boolean =>
  k?.vault_state?.state === "unlocked" && !vaultShut(k, now) && !profiles.some((p) => p.auth_state === "locked");

/**
 * What ends by itself, as rows: a vault's own lock, then the access given to threads for once ("Allow once"). Only what
 * the record keeps an end for: a sign-in has none there, so nothing is said of when it runs out. `profiles`: those the
 * page is about.
 */
export function endsOf(e: Pick<Entry, "id">, k: Pick<ConnectionRow, "vault_state"> | undefined, profiles: readonly Pick<ProfileRow, "id" | "auth_state">[], grants: readonly ThreadGrantRow[], now = Date.now()): Fact[] {
  const out: Fact[] = [];
  const v = k?.vault_state;
  if (v?.state === "unlocked" && vaultStandsOpen(k, profiles, now))
    out.push(v.until_ms ? { name: t("settingsInline.detail.autoLock"), value: t("settingsInline.detail.in", { span: span(v.until_ms - now) }) } : { name: t("settingsInline.detail.autoLock"), value: t("settingsInline.advancedWords.off") });
  const once = grants.filter((g) => g.integration_id === e.id && g.expires_at > now && (!g.profile || profiles.some((p) => p.id === g.profile)));
  if (once.length) {
    const left = span(Math.min(...once.map((g) => g.expires_at)) - now);
    const threads = new Set(once.map((g) => g.thread)).size;
    out.push(threads > 1 ? { name: t("settingsInline.detail.oneTimeAccess"), line: t(threads === 1 ? "settingsInline.places.threads3.one" : "settingsInline.places.threads3.many", { n: threads }), value: t("settingsInline.detail.firstExpires", { left }) } : { name: t("settingsInline.detail.oneTimeAccess"), value: t("settingsInline.detail.expires", { left }) });
  }
  return out;
}

/** The stores an extension comes from, as the end of a sentence: "the Chrome Web Store or Edge Add-ons". */
export const storesSay = (e: Pick<Entry, "setup">): string => [...new Set((e.setup.extension_pair?.stores ?? []).map((q) => q.label))].map((l, i) => (i ? l : t("settingsInline.detail.the", { l }))).join(t("settingsInline.catalog.or"));

/** The integrations a tool signs in for: the connected ones whose sign-in needs it (Web Browser for Slack and Uber). */
export function leaning(catalog: readonly Entry[], e: Pick<Entry, "id" | "manifestId">, connections: readonly ConnectionRow[]): Entry[] {
  const needsIt = (x: Entry) => [x.setup, ...(x.setup.providers ?? [])].some((w) => (w.requires_integrations ?? []).some((r) => r === e.manifestId || r === e.id));
  return catalog.filter((x) => x.id !== e.id && needsIt(x) && !!connectionOf(connections, x.id));
}

/** The tool an integration signs in with, where it has one (the sign-in sheet's `companion` reads the same). */
export { signsInWith };

// ------------------------------------------------------------------ parts shared with a profile's and a plugin's page

/** One kind of what stops, each by name; `note`: what becomes of them ("Won't run"). */
export type StopGroup = Stop & { items: string[] };

/** The places that lose it and the routines that stop with it, as every confirm here says them. */
export const stopsWith = (places: string[], routines: string[]): StopGroup[] => [
  { name: t("settingsInline.places.places"), items: places, note: t("settingsInline.detail.accessRemoved") },
  { name: t("settingsInline.detail.routines"), items: routines, note: t("settingsInline.detail.wontRun") },
];

/** The names of routines, for `stopsWith`. */
export const routineNames = (routines: readonly Row[]): string[] => routines.map((r) => str(r.name)).filter(Boolean);

/** What stops when something goes: one row for each kind, what becomes of them and their names under it, how many at its end. */
export function StopsRows(props: { groups: readonly StopGroup[] }): JSX.Element {
  const shown = () => props.groups.filter((g) => g.items.length);
  return (
    <Show when={shown().length} fallback={<p class="us-none">{t("settingsInline.detail.nothingUsesNow")}</p>}>
      <ul class="us-rows us-stops" aria-label={t("settingsInline.detail.whatStops")}>
        <For each={shown()}>
          {(g) => (
            <li>
              <div class="us-row">
                <span class="us-row-t">
                  <span class="us-row-n">{g.name}</span>
                  <span class="us-row-s">{stopLine(g)}</span>
                </span>
                <span class="us-row-e">
                  <span class="us-row-v num">{String(g.items.length)}</span>
                </span>
              </div>
            </li>
          )}
        </For>
      </ul>
    </Show>
  );
}

/** Its triggers its page lists and this hub runs: one that polls an MCP tool only where the hub says it does. */
const triggersHere = (e: Entry): Trigger[] => listedTriggers(e).filter((t) => !t.tool || hasFeature("integration_mcp_triggers"));

/** The live routines (`liveRoutine`, in `places`) one of its triggers wakes (`triggerIn`), each with that trigger and its place. */
export function wakesOf(routines: readonly Row[], e: Pick<Entry, "id" | "manifestId" | "triggers">, places: ReadonlyArray<Pick<PlaceRef, "key">>): Array<{ routine: Row; trigger: Trigger | undefined; place: string }> {
  return routines.flatMap((r) => {
    const id = triggerIn(r, e);
    return id === undefined || !liveRoutine(r, places) ? [] : [{ routine: r, trigger: e.triggers.find((t) => t.id === id), place: routinePlace(r) }];
  });
}

/** The live routines that stop with an integration: one of its triggers wakes them, or their check calls it first (`profilesNeeded`). */
export const routinesUsing = (routines: readonly Row[], e: Pick<Entry, "id" | "manifestId">, places: ReadonlyArray<Pick<PlaceRef, "key">>): Row[] =>
  routines.filter((r) => liveRoutine(r, places) && profilesNeeded(r, e).length > 0);

const useRoutines = () => useRows("routine", () => ({ kind: "routine", order: [{ field: "name" }] }));

/** `routinesUsing`, kept current. */
export function useRoutinesUsing(e: () => Pick<Entry, "id" | "manifestId">) {
  const routines = useRoutines();
  const places = usePlaces();
  return createMemo(() => routinesUsing(routines(), e(), places()));
}

/**
 * A section of rows of a plain fact each: "What runs". Connected, a hosted server's is the one its `profiles` reach (the
 * Connected list says the same), and where their sign-in is kept, if they sign in: the hub, never a paired machine.
 */
export function WhatRuns(props: { entry: Entry; k?: ConnectionRow; profiles?: readonly ProfileRow[]; go: GoTo; also?: readonly Entry[] }): JSX.Element {
  const catalog = useCatalog();
  const machines = useMachines();
  const e = () => props.entry;
  const need = () => (e().tier === "remote" ? undefined : signsInWith(catalog(), e()));
  const ext = () => (e().auth === "extension_pair" ? e().setup.extension_pair : undefined);
  /** Another tool the page's entry runs too (Dia's, under Your Browser): its own rows, after the entry's. */
  const also = () => props.also ?? [];
  const alsoRow = (x: Entry) => <LRow find={`Tool for ${inEnglishName(x).replace(/ Browser$/, "")}`} name={t("settingsInline.setupKinds.tool2", { name: x.name.replace(/ Browser$/, "") })} line={x.runs.by ? t("settingsInline.detail.by", { by: x.runs.by }) : undefined} end={<ToolSays entry={x} />} />;
  const ver = () => versionSays(e());
  const server = () => serverRow(e(), props.profiles);
  return (
    <LSection find="What runs" name={t("settingsInline.detail.whatRuns")} id="int-runs">
      <Show
        when={e().tier !== "remote"}
        fallback={
          <LRows label={t("settingsInline.detail.whatRuns")}>
            {/* Where it runs, never who runs it: an integration's name is not always its operator's (Frame.io is Adobe's). */}
            <Show when={server().address} fallback={<LRow find="Server" name={t("settingsInline.git.server")} value={server().says} />}>
              <LRow find="Server" name={t("settingsInline.git.server")} end={<code title={server().says}>{server().says}</code>} />
            </Show>
            <Show when={props.profiles?.some((p) => profileSignsIn(e(), p, props.k))}>
              <LRow find="Sign-in kept on" name={t("settingsInline.setupSheet.signKept")} value={hubName(machines())} />
            </Show>
            <LRow find="Source" name={t("settingsInline.harnesses.source")} value={t("settingsInline.detail.cannotInspect")} />
          </LRows>
        }
      >
        <LRows label={t("settingsInline.detail.whatRuns")}>
          <LRow find="Tool" name={t("settingsInline.setupKinds.tool")} line={e().runs.by ? t("settingsInline.detail.by", { by: e().runs.by! }) : undefined} end={<ToolSays entry={e()} />} />
          <Show when={ext()}>
            {(x) => <LRow find="Extension" name={t("settingsInline.detail.extension")} line={`${x().extension_name ? t("settingsInline.detail.from", { extensionName: x().extension_name! }) : t("settingsInline.detail.from2")} ${storesSay(e())}`} value={t("settingsInline.detail.updatedByBrowser")} />}
          </Show>
          <For each={[...also()]} keyed={(x) => x.id}>
            {(x) => alsoRow(x())}
          </For>
          <LRow find="Source" name={t("settingsInline.harnesses.source")} value={[...new Set([e(), ...also()].map(licenseSays))].join(semicolon())} />
          <LRow find="Version" name={t("settingsInline.updates.version")} line={ver().line} value={ver().value} />
          <Show when={need()}>{(n) => <LRow find="Signs in with" name={t("settingsInline.git.signs")} value={n().name} onOpen={() => props.go("integrations", [n().id])} />}</Show>
        </LRows>
      </Show>
    </LSection>
  );
}

/** The Git accounts made before Wave B that the hub has not moved into a profile yet: each opens its old page. */
function LegacyGit(props: { entry: Entry; profiles: readonly ProfileRow[]; go: GoTo }): JSX.Element {
  const git = gitRows();
  const waiting = () => {
    if (!isGitForge(props.entry.id)) return [];
    const moved = new Set(props.profiles.map((p) => p.git_config?.legacy_git_account).filter(Boolean));
    return git.accounts().filter((g) => str(g.forge) === props.entry.id && !moved.has(str(g.id)));
  };
  return (
    <For each={waiting()} keyed={(g) => str(g.id)}>
      {(g) => <LRow name={gitLabel(g())} line={t("settingsInline.detail.gitSettings")} onOpen={() => props.go("integrations", ["git", str(g().id)])} detailKey={`git:${str(g().id)}`} />}
    </For>
  );
}

// ------------------------------------------------------------------ the page

/** One integration's page, connected or not. */
export function IntegrationDetail(props: { id: string; go: GoTo }): JSX.Element {
  const catalog = useCatalog();
  const rows = integrationRows();
  const entry = createMemo(() => entryOf(catalog(), props.id));
  return (
    <Show
      when={entry()}
      fallback={
        <LPage>
          <LEmpty text={t("settingsInline.settings.nothingAddress")} />
        </LPage>
      }
    >
      {(e) => (
        // Your Browser, with Dia among its browsers: one page for both, connected either way (BrowserDetail.tsx).
        <Show when={!unifiedChildrenOf(e().id).length} fallback={<BrowserDetail entry={e()} go={props.go} />}>
          <Show when={connectionOf(rows.connections(), e().id)} fallback={rows.loaded() ? <Offer entry={e()} go={props.go} /> : null}>
            {(k) => <Connected entry={e()} k={k()} go={props.go} />}
          </Show>
        </Show>
      )}
    </Show>
  );
}

/**
 * Its head, flat on the page: its icon on the column's start edge, then its line and what sets it apart; and, where it
 * is offered, the one way in at the column's end edge (under the words on a narrow column).
 */
export function Head(props: { entry: Entry; go: GoTo; act?: boolean; children?: JSX.Element }): JSX.Element {
  const catalog = useCatalog();
  return (
    <div class="um-int-intro">
      <div class="um-int-intro-in">
        <IntegrationIcon id={props.entry.id} size={36} />
        <div class="um-int-intro-copy">
          <Show when={sentence(props.entry.line)}>{(l) => <p class="um-int-lead">{l()}</p>}</Show>
          <Apart entry={props.entry} catalog={catalog()} onGo={(id) => props.go("integrations", [id])} class="um-int-about" />
        </div>
        <Show when={props.act}>
          <div class="um-int-intro-act">{props.children}</div>
        </Show>
      </div>
    </div>
  );
}

/** Not connected: the one way in, what it could wake, and what would run. */
export function Offer(props: { entry: Entry; go: GoTo; also?: readonly Entry[] }): JSX.Element {
  const machines = useMachines();
  const rows = integrationRows();
  const e = () => props.entry;
  const can = () => e().tier === "remote" || eligible(e(), machines()).some((n) => n.ok);
  return (
    <LPage>
      {/* Before the machines have come, none is said to be missing: the way in stands in its place, not to be pressed yet,
          so nothing under it moves as they do. `um-int-connect` is one that can be pressed. */}
      <Head entry={e()} go={props.go} act={can() || !machines.loaded()}>
        <Btn kind="pri" class={can() ? "um-int-connect" : undefined} disabled={!can()} onClick={() => can() && openSetup({ integration: e().id })}>
          {e().auth === "none" ? t("settingsInline.deviceConnections.add", { name: e().name }) : t("settingsInline.pillRouter.connect")}
        </Btn>
      </Head>
      <Show when={machines.loaded() && !can()}>
        <p class="u-note fault um-int-stuck">
          <Ic i="i-fault" class="u-ic" />
          <span>{t("settingsInline.setupSheet.needsScreenConnectedNone.no", { name: e().name, needs: needs(e()) })}</span>
        </p>
        <LActs>
          <Btn onClick={() => props.go("places")}>{t("settingsInline.setupSheet.addMachine")}</Btn>
        </LActs>
      </Show>
      <Show when={isGitForge(e().id)}>
        <LegacySection entry={e()} profiles={profilesOf(rows.profiles(), e().id)} go={props.go} />
      </Show>
      <Show when={guided(e())}>
        <LSection find="Setup" name={t("settingsInline.places.setup")} id="int-setup">
          <SetupGuide entry={e()} />
          {/* A browser of its own backend (Dia) asks for more than an extension: what, and its steps, under the entry's. */}
          <For each={(props.also ?? []).filter((x) => guided(x))} keyed={(x) => x.id}>
            {(x) => <SetupGuide entry={x()} />}
          </For>
        </LSection>
      </Show>
      <Show when={triggersHere(e()).length}>
        <LSection find="Triggers" name={t("settingsInline.detail.triggers")} id="int-triggers">
          <LRows label={t("settingsInline.detail.triggers")}>
            <For each={triggersHere(e())} keyed={(t) => t.id}>
              {(t) => <LRow name={t().name} value={howSays(t())} />}
            </For>
          </LRows>
        </LSection>
      </Show>
      <WhatRuns entry={e()} go={props.go} also={props.also} />
    </LPage>
  );
}

/** The old Git accounts, on a page with no profiles yet: their own section, drawn only while there are any. */
function LegacySection(props: { entry: Entry; profiles: readonly ProfileRow[]; go: GoTo }): JSX.Element {
  const git = gitRows();
  const any = () => git.accounts().some((g) => str(g.forge) === props.entry.id && !props.profiles.some((p) => p.git_config?.legacy_git_account === str(g.id)));
  return (
    <Show when={any()}>
      <LSection find="Profiles" name={t("settingsInline.detail.profiles")} id="int-profiles">
        <LRows label={t("settingsInline.detail.profiles")}>
          <LegacyGit entry={props.entry} profiles={props.profiles} go={props.go} />
        </LRows>
      </LSection>
    </Show>
  );
}

/** Connected: its health, profiles, who may use it, where it runs, what it wakes, what runs, and the way out. */
function Connected(props: { entry: Entry; k: ConnectionRow; go: GoTo }): JSX.Element {
  const rows = integrationRows();
  const machines = useMachines();
  const places = usePlaces();
  const catalog = useCatalog();
  const e = () => props.entry;
  const kept = createMemo(() => profilesOf(rows.profiles(), e().id));
  const profiles = createMemo(() => profilesNow(e(), props.k, kept(), machines()));
  /** No profile is known of yet: once they have come, a first one added or a line that drops takes nothing back. */
  const came = useCameOnce(rows.profilesLoaded);
  const reading = () => !profiles().length && !came();
  const online = (p: ProfileRow) => browserOnline(e().id, p);
  const h = createMemo(() => health(e(), props.k, profiles(), machines(), Date.now(), online, hasFeature("vault_lease"), machines.loaded()));
  const along = createMemo(() => leaning(catalog(), e(), rows.connections()));
  const routines = useRoutines();
  const wakes = createMemo(() => wakesOf(routines(), e(), places()));

  // The two sheets this page opens: a place's access, and a new routine from a trigger.
  const [place, setPlace] = createSignal<PlaceRef | null>(null);
  const [placeOpen, setPlaceOpen] = createSignal(false);
  let placeRow: (() => HTMLElement | null) | undefined;
  const [trigger, setTrigger] = createSignal<Trigger | null>(null);
  const [routineOpen, setRoutineOpen] = createSignal(false);

  return (
    <LPage>
      <Head entry={e()} go={props.go} />
      <Show when={e().auth === "extension_pair"} fallback={<HealthSection entry={e()} k={props.k} profiles={profiles()} h={h()} />}>
        <PairHealth entry={e()} k={props.k} profiles={profiles()} h={h()} />
      </Show>
      <ProfilesSection entry={e()} k={props.k} profiles={profiles()} go={props.go} />
      <Show when={e().id === LINK_ID}>
        <StripeLinkWallet k={props.k} profiles={profiles()} />
      </Show>
      <LSection find="Access" name={t("settingsInline.detailParts.access")} id="int-access">
        <AccessRows
          of={e().name}
          places={places()}
          says={(pl) => {
            const policy = policyFor(rows.policies(), pl.place, e().id);
            if (profiles().length) return accessSays(policy, profiles());
            return accessWaits(policy, !reading()) ? "" : toolAccessSays(policy, e().levels);
          }}
          alike={(pl) => accessKey(policyFor(rows.policies(), pl.place, e().id), profiles(), profiles().length > 0 || e().levels.length > 0, !reading())}
          onOpen={(pl, row) => {
            placeRow = row;
            setPlace(pl);
            setPlaceOpen(true);
          }}
        />
      </LSection>
      <Show when={along().length}>
        <LSection find="Signs in for" name={t("settingsInline.detail.signs")} id="int-leans">
          <LRows label={t("settingsInline.detail.signs")}>
            <For each={along()} keyed={(x) => x.id}>
              {(x) => {
                const k = () => connectionOf(rows.connections(), x().id);
                const ps = () => profilesOf(rows.profiles(), x().id);
                const s = () => health(x(), k(), ps(), machines(), Date.now(), undefined, false, machines.loaded());
                return <LRow name={x().name} line={profilesSay(ps()) || undefined} value={s().fault ? s().word : undefined} fault={s().fault} onOpen={() => props.go("integrations", [x().id])} />;
              }}
            </For>
          </LRows>
        </LSection>
      </Show>
      {/* A hosted server runs on no machine of the member's: What runs says where it is. */}
      <Show when={e().tier !== "remote"}>
        <RunsOn entry={e()} k={props.k} profiles={profiles()} along={along()} />
      </Show>
      <Show when={triggersHere(e()).length}>
        <LSection find="Triggers" name={t("settingsInline.detail.triggers")} id="int-triggers">
          <LRows label={t("settingsInline.detail.triggers")}>
            <For each={triggersHere(e())} keyed={(t) => t.id}>
              {(one) => (
                <LRow
                  name={one().name}
                  line={howSays(one())}
                  end={
                    // A hub from before such routines would refuse one.
                    !triggerRuntime() ? undefined : <Btn
                      aria-label={t("settingsInline.detail.createRoutine", { name: one().name })}
                      aria-haspopup="dialog"
                      onClick={() => {
                        setTrigger(one());
                        setRoutineOpen(true);
                      }}
                    >
                      {t("settingsInline.detail.createRoutine2")}
                    </Btn>
                  }
                />
              )}
            </For>
          </LRows>
        </LSection>
      </Show>
      <Show when={wakes().length}>
        <LSection find="What they wake" name={t("settingsInline.detail.whatTheyWake")} id="int-wakes">
          <LRows label={t("settingsInline.detail.whatTheyWake")}>
            <For each={wakes()} keyed={(w) => str(w.routine.id)}>
              {(w) => (
                <LRow
                  find={str(w().routine.name) || "A routine"} name={str(w().routine.name) || t("settingsInline.detail.routine")}
                  line={w().trigger?.name}
                  value={places().find((pl) => pl.key === w().place)?.name}
                />
              )}
            </For>
          </LRows>
        </LSection>
      </Show>
      <WhatRuns entry={e()} k={props.k} profiles={profiles()} go={props.go} />
      <Leave entry={e()} k={props.k} profiles={profiles()} along={along()} routines={routineNames(routinesUsing(routines(), e(), places()))} go={props.go} />
      <Show when={place()}>
        {(pl) => <AccessSheet open={placeOpen()} onClose={() => setPlaceOpen(false)} integration={e().id} name={e().name} levels={e().levels} profiles={profiles()} place={pl()} returnTo={() => placeRow?.() ?? null} />}
      </Show>
      <Show when={trigger()}>{(t) => <TriggerRoutineSheet open={routineOpen()} onClose={() => setRoutineOpen(false)} entry={e()} trigger={t()} profiles={profiles()} />}</Show>
    </LPage>
  );
}

/**
 * Locks each vault profile now, on its machine too (`integration.secret_lease_lock` by `vault_profile_id`): every
 * active lease it lent is revoked with it. Done when every one locked; else why the first did not, in words.
 */
export async function lockVaults(profiles: readonly Pick<ProfileRow, "id">[]): Promise<{ ok: true } | { ok: false; why: string }> {
  const answers = await Promise.all(profiles.map((p) => secretLeaseLock({ vault_profile_id: p.id })));
  const refused = answers.find((a) => !a.ok);
  return refused && !refused.ok ? { ok: false, why: plainWords(refused.reason, t("settingsInline.detail.notLocked")) || t("settingsInline.detail.notLocked") } : { ok: true };
}

/** How long a vault still stands open for a lease in Inbox (`4:32`), moving once a second while it does; none: locked. */
function useVaultLeft(vault: () => { integration: string; profiles: readonly Pick<ProfileRow, "id">[] }): () => string {
  const asks = useRows("ask", () => ({ kind: "ask", where: { state: "open" } }));
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  const until = createMemo(() => vaultOpenUntil(asks(), vault().integration, vault().profiles, now()));
  createEffect(
    () => until() !== null,
    (open) => {
      if (!open) return;
      setNow(Date.now());
      const tick = setInterval(() => setNow(Date.now()), 1000);
      return () => clearInterval(tick);
    },
  );
  return () => (until() === null ? "" : countdown(until(), now()));
}

/**
 * A password vault's state (NI-W4): `Locked` as a chip with `Unlocks each time in Inbox` under the row's name, or, while
 * an unlock of one lease runs, that it is open and its countdown, as the lease's own card says it. Lock now at its end
 * (every lease it lent revoked, and the vault locked on its machine). Never an unlock: that is per lease, in Inbox.
 * Drawn only where the hub offers `vault_lease`.
 */
export function VaultRow(props: { integration: string; profiles: readonly Pick<ProfileRow, "id">[] }): JSX.Element {
  const left = useVaultLeft(() => props);
  const [busy, setBusy] = createSignal(false);
  const lockNow = async () => {
    if (busy() || !props.profiles.length) return;
    setBusy(true);
    const r = await lockVaults(props.profiles);
    setBusy(false);
    if (r.ok) toast(VAULT_LOCKED.word);
    else toast({ text: r.why, tone: "fault" });
  };
  return (
    <LRow
      find="Vault" name={t("settingsInline.detail.vault")}
      class="um-int-vault"
      line={left() ? undefined : VAULT_LOCKED.how}
      value={
        <span class="um-int-vault-st">
          <Show
            when={left()}
            fallback={
              <span class="u-chip">
                <Ic i="i-lock" class="u-ic" />
                {VAULT_LOCKED.word}
              </span>
            }
          >
            <span class="u-chip">
              <Ic i="i-key" class="u-ic" />
              {VAULT_OPEN.word}
            </span>
            <span class="u-chip" title={`${VAULT_OPEN.left} ${left()}`}>
              <Ic i="i-clock" class="u-ic" />
              <span class="num">{left()}</span>
            </span>
          </Show>
        </span>
      }
      end={
        <button type="button" class="u-btn um-int-lock" aria-busy={busy() ? "true" : undefined} disabled={busy() || !props.profiles.length} onClick={() => void lockNow()}>
          <span class="um-int-lock-w">{t("settingsInline.detail.lockNow")}</span>
          <Show when={busy()}>
            <Spin label={t("settingsInline.detail.locking")} />
          </Show>
        </button>
      }
    />
  );
}

/**
 * Health: the state, why, and what it is about, when it was last checked, why its last check failed, what ends by itself, its
 * access level, and the fix as the section's one action; with nothing to fix, Test connection (every runtime, a hosted
 * server's by the hub). A password vault has its Vault row under them (`VaultRow`): how it stands now, and Lock now
 * (every profile locked, every lease revoked). Where the assistant may sign it in again by itself, the member's switch
 * for that ends it.
 */
function HealthSection(props: { entry: Entry; k: ConnectionRow; profiles: readonly ProfileRow[]; h: Health }): JSX.Element {
  const fix = () => healthFix(props.entry, props.h, props.profiles);
  const rows = integrationRows();
  // A vault at rest is connected, with no line of its own (`healthDetailLine`): its Vault row alone says `Locked`, and that
  // it `Unlocks each time in Inbox`.
  const vault = () => hasFeature("vault_lease") && isLeaseVault(props.entry) && props.profiles.length > 0;
  // Open for a time the connection kept: its Auto-lock row says so in the Vault row's place.
  const open = () => vaultStandsOpen(props.k, props.profiles);
  const [testing, setTesting] = createSignal(false);
  const test = async () => {
    if (testing()) return;
    setTesting(true);
    const tried = [...props.profiles];
    const failed = await testProfiles(props.entry, props.k, tried);
    setTesting(false);
    const told = testedSays(tried, failed);
    if (told.fault) toast({ text: told.text, tone: "fault" });
    else toast(told.text);
  };
  const action = () => {
    const f = fix();
    if (f) return { label: f.label, onPress: () => openSetup({ integration: props.entry.id, again: f.profile?.id }) };
    if (!props.profiles.length) return undefined;
    return { label: t("settingsInline.auth.testConnection"), busy: testing() ? t("settingsInline.deviceConnections.testing") : undefined, onPress: () => void test() };
  };
  /** Unchecked, with the sign-in as the section's action: Test connection stays on the Status row, for one that is fine. */
  const testToo = () => props.h.status === AUTH_STATE_WORD.unchecked && !!fix() && props.profiles.length > 0;
  const line = () => healthDetailLine(props.h, props.profiles.length);
  const err = () => lastErrorOf(props.profiles, line());
  return (
    <LSection find="Health" name={t("settingsInline.detail.health")} id="int-health" action={action()}>
      <LRows label={t("settingsInline.detail.health")}>
        <LRow
          find="Status" name={t("settingsInline.updates.status")}
          line={line()}
          value={testing() ? <Spin label={t("settingsInline.deviceConnections.testing")} /> : props.h.word}
          fault={!testing() && props.h.fault}
          end={
            testToo() && !testing() ? (
              <button type="button" class="u-btn" onClick={() => void test()}>
                {t("settingsInline.auth.testConnection")}
              </button>
            ) : undefined
          }
        />
        <FactRows facts={props.h.facts ?? []} />
        <Show when={props.profiles.length}>
          <LRow find="Last checked" name={t("settingsInline.detail.lastChecked")} value={testing() ? undefined : lastCheckedOf(props.entry.id, props.k, props.profiles)} />
        </Show>
        <Show when={err()}>
          {(e) => (
            <>
              <LRow name={e().name} line={e().text} class="um-int-err" />
              <ErrorDetailsRow details={e().details} />
            </>
          )}
        </Show>
        <FactRows facts={endsOf(props.entry, props.k, props.profiles, rows.grants())} />
        <Show when={vault() && !open()}>
          <VaultRow integration={props.entry.id} profiles={props.profiles} />
        </Show>
        <Show when={accessLevelSays(props.entry, props.profiles)}>{(l) => <LRow find="Access level" name={t("settingsInline.detail.accessLevel")} value={l()} />}</Show>
        <Show when={autoReauthEligible(props.entry)}>
          <AutoReauthSwitch entry={props.entry} />
        </Show>
      </LRows>
    </LSection>
  );
}

/** The words of Assistant auto re-sign-in, the same on the integration's page and a profile's. */
export const AUTO_REAUTH = {
  get name() { return t("settingsInline.detail.assistantAutoReSign"); },
  get all() { return t("settingsInline.detail.workspaceStandingRule"); },
  get some() { return t("settingsInline.detail.someProfiles"); },
  help: (name: string) => t("settingsInline.detail.assistantSignsAgainWhenSigns", { name }),
} as const;

/** The switch's line: what is on, the whole integration or some profiles alone; none while off. */
export const autoReauthLine = (at: "all" | "some" | "off"): string | undefined => (at === "all" ? AUTO_REAUTH.all : at === "some" ? AUTO_REAUTH.some : undefined);

/**
 * Assistant auto re-sign-in: the member's standing approval (`integration.auto_reauth:<id>`, or a profile's own
 * `:<slug>`). On, the assistant signs it in again by itself when a check finds it signed out; off, it raises one sign-in
 * ask in Inbox. It reads On wherever the hub would let the assistant act (a profile's approval alone says Some profiles),
 * and Off removes every approval for it. Held until the rules have come, so it never adds a second one.
 */
function AutoReauthSwitch(props: { entry: Entry }): JSX.Element {
  const rules = useRules();
  const at = () => autoReauthState(rules.rows(), props.entry.id);
  return (
    <LSwitch
      name={AUTO_REAUTH.name}
      line={autoReauthLine(at())}
      help={AUTO_REAUTH.help(props.entry.name)}
      checked={at() !== "off"}
      disabled={!rules.loaded()}
      onChange={async (v) => wroteOf(await setAutoReauth(props.entry, v, rules.rows(), rules.loaded()))}
    />
  );
}

/** How often a paired browser's page asks its machine which browsers answer. */
export const PAIR_LOOK_MS = 10_000;

/** A paired browser's health: tested on the spot, each paired browser opening and closing a window. */
function PairHealth(props: { entry: Entry; k: ConnectionRow; profiles: readonly ProfileRow[]; h: Health }): JSX.Element {
  const rows = integrationRows();
  const [testing, setTesting] = createSignal(false);
  // Each browser's machine's checklist as the page opens, then every 10 seconds while it is open: which browsers answer
  // now. Each profile is named (with 2+ browsers the hub needs it, and each may be on a machine of its own). A sheet
  // opened over the page (Pair another browser) leaves the page mounted, so one look at the start goes stale.
  const look = () => {
    for (const p of props.profiles) void pairPoll(props.entry.id, p.id);
  };
  look();
  const looking = setInterval(look, PAIR_LOOK_MS);
  onCleanup(() => clearInterval(looking));
  const out = () => props.profiles.filter((p) => p.auth_state === "expired");
  /** The action comes back with the focus, unless the member has moved on meanwhile. */
  const refocus = () =>
    requestAnimationFrame(() => {
      const a = document.activeElement;
      if (a && a !== document.body) return;
      const btns = [...document.querySelectorAll<HTMLElement>('section[data-sec-name="Health"] :is(.us-sec-a, .us-add)')];
      btns.find((b) => b.offsetParent !== null)?.focus({ preventScroll: true });
    });
  const test = async () => {
    if (testing()) return;
    setTesting(true);
    // Each browser in turn, its profile named (with 2+ browsers the hub needs it), so the toast can name the one that
    // did not answer. A profile bound to no browser yet is tested as its own (the hub tests the one it keeps, if any).
    const tried = props.profiles.filter((p) => p.auth_state !== "expired");
    const mute: ProfileRow[] = [];
    let why = "";
    for (const p of tried) {
      const id = browserIdOf(p);
      const a = await pairStep(props.entry.id, "test", { profile: p.id, ...(id ? { browser_id: id } : {}) });
      if (!a.ok) {
        if (id) mute.push(p);
        why ||= a.reason || " ";
      }
    }
    noteTested(props.entry.id, mute.map(browserIdOf), Date.now(), tried.map(browserIdOf).filter(Boolean));
    setTesting(false);
    refocus();
    if (mute.length) toast({ text: t("settingsInline.detail.didNotAnswer", { said: said(mute.map((p) => p.name), "browsers") }), tone: "fault" });
    else if (why) toast({ text: plainWords(why.trim(), t("settingsInline.auth.notTested")) || t("settingsInline.auth.notTested"), tone: "fault" });
    else toast(t("settingsInline.detail.answered", { said: said(tried.map((p) => p.name), "browsers") }));
  };
  const action = () => {
    if (testing()) return undefined;
    const o = out();
    if (o.length) return { label: o.length > 1 ? t("settingsInline.detail.pair", { name: o[0]!.name }) : t("settingsInline.catalog.pairAgain"), onPress: () => openSetup({ integration: props.entry.id, again: o[0]!.id }) };
    if (props.profiles.length) return { label: t("settingsInline.auth.testConnection"), onPress: () => void test() };
    return undefined;
  };
  const checked = () => {
    // The newest the record keeps (each profile's own test, the connection's), else this screen's own test.
    return lastCheckedOf(props.entry.id, props.k, props.profiles);
  };
  return (
    <LSection find="Health" name={t("settingsInline.detail.health")} id="int-health" action={action()}>
      <LRows label={t("settingsInline.detail.health")}>
        <LRow
          find="Status" name={t("settingsInline.updates.status")}
          line={testing() ? undefined : healthDetailLine(props.h, props.profiles.length)}
          value={testing() ? <Spin label={t("settingsInline.deviceConnections.testing")} /> : props.h.word}
          fault={!testing() && props.h.fault}
        />
        <FactRows facts={props.h.facts ?? []} />
        <LRow find="Last checked" name={t("settingsInline.detail.lastChecked")} value={testing() ? undefined : checked()} />
        <Show when={!testing() && lastErrorOf(props.profiles, healthDetailLine(props.h, props.profiles.length))}>
          {(e) => (
            <>
              <LRow name={e().name} line={e().text} class="um-int-err" />
              <ErrorDetailsRow details={e().details} />
            </>
          )}
        </Show>
        <FactRows facts={endsOf(props.entry, props.k, props.profiles, rows.grants())} />
        <Show when={accessLevelSays(props.entry, props.profiles)}>{(l) => <LRow find="Access level" name={t("settingsInline.detail.accessLevel")} value={l()} />}</Show>
      </LRows>
    </LSection>
  );
}

/** A machine's name on its own, one that is not listed being gone only once the machines have come: "" before then. */
export const listedName = (machines: (() => readonly Machine[]) & { loaded: () => boolean }, id: string | undefined): string => listedMachine(machines(), id, machines.loaded());
/** The same inside a sentence, where something has to be said: "its machine" until the machines have come. */
export const listedIn = (machines: (() => readonly Machine[]) & { loaded: () => boolean }, id: string | undefined): string => (listedName(machines, id) ? machineIn(machines(), id) : UNHEARD_HOST());
/** Several of them in one sentence, those only looked for yet said once, as `othersCannot` says them. */
export const hostsIn = (machines: (() => readonly Machine[]) & { loaded: () => boolean }, ids: readonly string[]): string =>
  said(ids.map((id) => listedIn(machines, id)).filter((n, i, all) => n !== UNHEARD_HOST() || all.indexOf(n) === i), "machines");

/** The machine under a profile's name in its list: nothing where the profile is named after it, and so says it already. */
export const machineUnder = (name: string, machine: string): string => (machine === name ? "" : machine);

/** Profiles: each with its account (or its machine, where each keeps its own) and its level. */
function ProfilesSection(props: { entry: Entry; k: ConnectionRow; profiles: readonly ProfileRow[]; go: GoTo }): JSX.Element {
  const machines = useMachines();
  const git = gitRows();
  const pair = () => props.entry.auth === "extension_pair";
  const each = () => keepsEach(props.entry);
  const legacy = () =>
    isGitForge(props.entry.id) &&
    git.accounts().some((g) => str(g.forge) === props.entry.id && !props.profiles.some((p) => p.git_config?.legacy_git_account === str(g.id)));
  const can = () => props.entry.tier === "remote" || eligible(props.entry, machines()).some((n) => n.ok);
  const action = () =>
    can()
      ? {
          label: pair() ? t("settingsInline.setupSheet.pairAnotherBrowser") : t("settingsInline.detail.newProfile"),
          // Both add a profile: the phone's row keeps its plus for "Pair another browser" too.
          add: true,
          onPress: () => openSetup(pair() ? { integration: props.entry.id, stage: "working" } : { integration: props.entry.id }),
        }
      : undefined;
  const line = (p: ProfileRow) => (each() ? machineUnder(p.name, listedName(machines, profileMachine(props.k, p))) : [who(p), p.host].filter(Boolean).join(" on "));
  return (
    <Show when={props.profiles.length || legacy()}>
      <LSection find="Profiles" name={t("settingsInline.detail.profiles")} id="int-profiles" action={action()}>
        <LRows label={t("settingsInline.detail.profiles")}>
          <For each={[...props.profiles]} keyed={(p) => p.id}>
            {(p) => {
              const s = () => profileState(props.entry, props.k, p(), machines(), browserOnline(props.entry.id, p()), hasFeature("vault_lease"));
              return <LRow name={p().name} line={withReason(line(p()), s().detail) || undefined} value={s().word || undefined} fault={s().fault} onOpen={() => props.go("integrations", [props.entry.id, p().slug || p().id])} detailKey={`intp:${p().id}`} />;
            }}
          </For>
          <LegacyGit entry={props.entry} profiles={props.profiles} go={props.go} />
        </LRows>
      </LSection>
    </Show>
  );
}

/** Runs on: the machine, as a choice where there is one; or the switch for a machine's own entry (Ruling 42). */
export function RunsOn(props: { entry: Entry; k: ConnectionRow; profiles: readonly ProfileRow[]; along: readonly Entry[]; as?: string }): JSX.Element {
  const machines = useMachines();
  const catalog = useCatalog();
  const e = () => props.entry;
  // No machine named at all is said as that, never as one gone.
  const here = () => (props.k.default_node_id ? listedName(machines, props.k.default_node_id) : t("settingsInline.detail.noMachineYet"));
  /** The same, inside a sentence. */
  const hereIn = () => machineIn(machines(), props.k.default_node_id);
  const hosts = () => hostsOf(e(), props.k, props.profiles);

  // The machine's own entry: who else may use it is one switch, drawn only where every machine that keeps it can.
  const gate = () => othersGate(hosts(), (n) => entryLetsIn(e(), n, machines(), machines.loaded(), sandboxesIntegrations));
  const [asking, setAsking] = createSignal(false);
  const [askWhy, setAskWhy] = createSignal("");
  const [askBusy, setAskBusy] = createSignal(false);
  const allow = async () => {
    setAskBusy(true);
    const a = await updateConnection({ connection: props.k.id, proxy_allowed: true });
    setAskBusy(false);
    if (!a.ok) return void setAskWhy(whySays(a.reason, t("settingsInline.detail.notAllowed")));
    setAsking(false);
    toast(t("settingsInline.detail.otherMachinesCanUse"));
  };
  const flip = async (on: boolean) => {
    // Turning it on asks first, and the switch stays off until it is agreed; turning it off holds at once.
    if (on) {
      setAskWhy("");
      setAsking(true);
      return true;
    }
    return wroteOf(await updateConnection({ connection: props.k.id, proxy_allowed: false }));
  };

  // A machine to move to: every one that can keep it, and the one it is on. One that is gone (once the machines have
  // come) is shown first as itself, not to be chosen, so any machine still here can take it: the hub moves a
  // connection off a revoked machine (`integration.update`, checking only the machine moved to).
  const goneDefault = () => !!props.k.default_node_id && machines.loaded() && !machines().some((m) => m.id === props.k.default_node_id);
  const options = (): LOption[] => {
    const live = eligible(e(), machines())
      .filter((n) => n.ok || n.id === props.k.default_node_id)
      .map((n) => ({ value: n.id, name: n.name }));
    return goneDefault() ? [{ value: props.k.default_node_id!, name: here(), disabled: true }, ...live] : live;
  };
  const need = () => signsInWith(catalog(), e());
  const tied = () => !!need();
  const [moving, setMoving] = createSignal<string | null>(null);
  const [moveWhy, setMoveWhy] = createSignal("");
  const [moveBusy, setMoveBusy] = createSignal(false);
  const rows = integrationRows();
  // Every sign-in that is made again there: its own profiles, and those of the integrations that move with it.
  const signs = () => props.profiles.length + props.along.reduce((n, x) => n + profilesOf(rows.profiles(), x.id).length, 0);
  const asked = () => {
    const to = moving();
    // Off a machine that is gone, nothing is removed there: the confirm says only where it is added.
    const from = machines().some((m) => m.id === props.k.default_node_id) ? hereIn() : "";
    return to ? moveSays(e(), from, machineIn(machines(), to), signs(), props.along.map((x) => x.name)) : { title: "", lead: "" };
  };
  const move = async () => {
    const to = moving();
    if (!to) return;
    setMoveBusy(true);
    const a = await updateConnection({ connection: props.k.id, default_node: to });
    setMoveBusy(false);
    if (!a.ok) return void setMoveWhy(whySays(a.reason, t("settingsInline.sandboxes.notMoved")));
    setMoving(null);
    toast(t("settingsInline.detail.moved", { name: e().name, machineIn: machineIn(machines(), to) }));
  };

  // Who else may use it is the owner's switch on every entry a machine runs, a machine's own (Docker, Dia) included: on
  // by default, off only where the owner turned it off (`proxy_allowed: false`). Where a machine that keeps it cannot
  // hold a call from elsewhere in its own sandbox yet (Ruling 42), the hub refuses calls from elsewhere there and the
  // caption says why; a switch that is off cannot be turned on, and one that is on can still be turned off.
  const on = () => othersOn(props.k);
  // Each machine that keeps it shut, with its reason: away, not heard from yet, or one that said it cannot.
  const blocked = () =>
    gate().cannot.map((id) => {
      const m = machines().find((x) => x.id === id);
      // Gone only once the machines have come; before then an unlisted machine is "its machine", never one gone.
      const gone = !m && machines.loaded();
      return { name: m?.name ?? (gone ? machineIn(machines(), id) : UNHEARD_HOST()), why: gone ? ("gone" as const) : hostBlocked(nodeCapabilities(id), hostConnected(m)) };
    });
  // The machines still listed that keep it: one that is gone is never named in "Only threads on …", nor is one only
  // looked for yet ("It always runs on its machine"). Once they have come, an open gate has every one of them listed.
  const listed = () => hosts().flatMap((id) => machines().find((m) => m.id === id)?.name ?? []);
  const othersLine = () => (gate().open ? othersSays(e(), on(), listed()) : othersCannot(e(), blocked(), listed(), on() && triggersOutside(e()) ? e().name : ""));
  const Others = () => <LSwitch find="Other machines and sandboxes" name={t("settingsInline.setupSheet.otherMachinesSandboxes")} checked={on()} disabled={!gate().open && !on()} onChange={flip} />;
  // One of several under one page's Runs on (Your Browser's extension, and Dia): its row alone, named by its browsers,
  // with who may use it under the name.
  if (props.as !== undefined)
    return (
      <>
        <LSwitch name={props.as} line={gate().open ? t("settingsInline.setupSheet.otherMachinesSandboxes") : t("settingsInline.detail.otherMachinesSandboxes", { othersCannot: othersCannot(e(), blocked(), []) })} checked={on()} disabled={!gate().open && !on()} onChange={flip} />
        <Confirm
          open={asking()}
          title={t("settingsInline.detail.letOtherMachinesUse2", { browsersIn: browsersIn(props.as) })}
          lead={othersAsk(e(), props.profiles.length).lead}
          ok={t("settingsInline.places.allow3")}
          busy={askBusy()}
          why={askWhy()}
          onOk={() => void allow()}
          onCancel={() => setAsking(false)}
        />
      </>
    );

  return (
    <LSection find="Runs on" name={t("settingsInline.channels.runs")} id="int-host">
      <Show
        when={keepsEach(e())}
        fallback={
          <>
            <LRows label={t("settingsInline.channels.runs")}>
              <Show
                when={!e().local && !tied() && options().length > 1}
                fallback={<LRow find="Machine" name={t("settingsInline.projectPage.machine")} line={tied() ? t("settingsInline.detail.moves2", { name: need()!.name }) : undefined} value={here()} />}
              >
                <LChoice
                  find="Machine" name={t("settingsInline.projectPage.machine")}
                  value={props.k.default_node_id ?? ""}
                  options={options()}
                  onChange={(to) => {
                    // The choice goes back to the old machine until the move is agreed.
                    if (to !== props.k.default_node_id) {
                      setMoveWhy("");
                      setMoving(to);
                    }
                    return true;
                  }}
                />
              </Show>
              <Others />
            </LRows>
            <p class={gate().open ? "um-int-say" : "um-int-say um-int-cannot"}>{othersLine()}</p>
          </>
        }
      >
        <LRows label={t("settingsInline.channels.runs")}>
          <Others />
        </LRows>
        <p class={gate().open ? "um-int-say" : "um-int-say um-int-cannot"}>{othersLine()}</p>
      </Show>
      <Confirm
        open={asking()}
        title={othersAsk(e(), props.profiles.length).title}
        lead={othersAsk(e(), props.profiles.length).lead}
        ok={t("settingsInline.places.allow3")}
        busy={askBusy()}
        why={askWhy()}
        onOk={() => void allow()}
        onCancel={() => setAsking(false)}
      />
      <Confirm open={!!moving()} title={asked().title} lead={asked().lead} ok={t("settingsInline.detail.move2")} busy={moveBusy()} why={moveWhy()} onOk={() => void move()} onCancel={() => setMoving(null)} />
    </LSection>
  );
}

/** Disconnect, last: its confirm lists what stops (the integrations that sign in through it, the places, the routines). */
function Leave(props: { entry: Entry; k: ConnectionRow; profiles: readonly ProfileRow[]; along: readonly Entry[]; routines: readonly string[]; go: GoTo }): JSX.Element {
  const rows = integrationRows();
  const machines = useMachines();
  const places = usePlaces();
  const [asking, setAsking] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const host = () => {
    // A hosted server's sign-in is the hub's, whatever machine its connection names.
    if (hostedByHub(props.entry)) return hubIn(machines());
    const hosts = hostsOf(props.entry, props.k, props.profiles);
    // None named at all: its sign-in is Pill's to remove.
    return hostsIn(machines, hosts) || (props.k.default_node_id ? listedIn(machines, props.k.default_node_id) : "Pill");
  };
  const says = () => leaveSays(props.entry, props.k, props.profiles, host());
  const groups = () => [
    { name: t("settingsInline.projectParts.integrations"), items: props.along.map((x) => x.name) },
    ...stopsWith(placesUsing(places(), rows.policies(), props.entry.id, props.profiles).map((pl) => pl.name), [...props.routines]),
  ];
  const late = lateAnswer({ id: () => refusedId(props.entry.id), open: asking });
  const go = async () => {
    // Read before the call: the connection goes from under the page as soon as it is answered.
    const { entry, k, profiles } = props;
    // Never over a list still on its way: a pairing or a sign-in not known of yet would be left behind.
    if (!rows.profilesLoaded()) return;
    const at = host();
    const signed = profiles.length > 0;
    setBusy(true);
    const stayed = late.pressed();
    // Each profile's pairing revoked and its secrets forgotten on its machine, then the connection (P1-2).
    const a = await disconnectAll(entry.id, k.id, profiles, { pair: entry.auth === "extension_pair", node: k.default_node_id });
    const still = stayed();
    setBusy(false);
    if (!a.ok) {
      setWhy(whySays(a.reason, signed ? t("settingsInline.agentManagedSandboxes.notDisconnected") : t("settingsInline.places.notRemoved")));
      return late.refused([k.id], refusedToast(signed ? t("settingsInline.browserDetail.didNotDisconnect2", { name: entry.name }) : t("settingsInline.detail.notRemoved", { name: entry.name }), plainWords(a.reason, "")));
    }
    setAsking(false);
    // Its profiles went too, and so what a Remove of theirs was refused.
    late.done(...profiles.map((p) => refusedId(p.id)));
    const done = t(signed ? "settingsInline.detail.disconnected.yes" : "settingsInline.detail.disconnected.no", { name: entry.name });
    toast(doneToast(done, leftAfter(entry, k, profiles, a, at)));
    if (still) props.go("integrations");
  };
  /** "Remove" is for one with no profile, which is not known before they have come: until then it is "Disconnect". */
  const ok = () => (rows.profilesLoaded() ? says().ok : t("settingsInline.agentManagedSandboxes.disconnect2"));
  return (
    <>
      <LDanger
        label={`${ok()}${nameGap(ok(), props.entry.name)}${props.entry.name}`}
        disabled={!rows.profilesLoaded()}
        onPress={() => {
          // Opened again while it runs, it is the same press; one refused while this was closed says why once.
          if (!late.opened([props.k.id]) && !busy()) setWhy("");
          setAsking(true);
        }}
      />
      <Confirm open={asking()} title={says().title} lead={says().lead} ok={says().ok} danger busy={busy() || !rows.profilesLoaded()} why={why()} onOk={() => void go()} onCancel={() => setAsking(false)}>
        <StopsRows groups={groups()} />
      </Confirm>
    </>
  );
}
