// Integrations in a thread and in Inbox (INTEGRATIONS_UNIFIED_SPEC 8.2; preview int-5-thread.js): a thread asks to use
// an integration that is connected but that its place cannot use, or a profile of it the place cannot see. It is one
// ask, shown in two places: in its thread as a card, and in Inbox (its row, and its page at the ask's own address). An
// answer given in either place answers it in both, as both draw the same row (`useAccessRequest`).
//
// Everything but the reason is the hub's own record of what is asked: the title, the facts and the answers are drawn
// from the row's fields and never from the agent's words, so what a press grants is exactly what the card says.
//
//   open        the reason, the facts, "Grant to <place>" (the primary), "Allow once", "Deny"
//   answered    one line: the title and "Answered". Open, the facts, "You answered", and after a grant a row to the
//               profile's page in Settings. In Inbox, "You answered" is the last of the facts, and the way there a link
//
// The thread's card has no "Dismiss" beside "Deny" (Ruling 2): "Deny" is the way to say no, and leaving the card alone
// is the way to say nothing; folding it is its chevron's. Where the request comes from a thread on another machine or
// in a sandbox, for an integration whose owner turned "Other machines and sandboxes" off, the facts say so ("Other
// machines: Off, Mac Studio only"), and the switch beside them turns it on with the grant, in one write (`enable_proxy`).

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { createMenuController } from "@ui-sdk/solid/menu";
import { Btn, Toggle, toast } from "../../kit";
import { dismissToast } from "../../kit/Toast";
import { arriveFrom, handOff, handingOver } from "../../kit/handoff";
import { hapticNotify } from "../../platform/haptics";
import { Ic, cap } from "../../ui";
import { ago } from "../../kit/say";
import { goBack, hashOf, openThread, phone, place, previousPlace, settingsAt } from "../../route";
import { climb, type Crumb } from "../../shell/breadcrumbs";
import { ScreenTrail } from "../../shell/ScreenTrail";
import { trailThread } from "../../shell/useTrail";
import { useRow } from "../../sync";
import { useModel } from "../../model";
import { Options } from "../../asks/Options";
import { sameContent } from "../../asks/sameContent";
import { AskOrigin } from "../../asks/AskOrigin";
import { ProjectTag } from "../../asks/Provenance";
import { cameBackAt, comesBackAt, keepPlace, placeOf } from "../../asks/keepPlace";
import { provenance } from "../../asks/lead";
import { backToList, listPlace, openAsk } from "../../asks/openAsk";
import { collapseExpandedAsk, expandAsk, expandedFromSplit, isAskExpanded } from "../../asks/askExpand";
import { KEEP_LIVE, escapeTaken } from "../../asks/PinFrame";
import { QueueSteps, ReviewQueueBar, ReviewQueueKeys } from "../../asks/ReviewQueueBar";
import { leftAsk } from "../../asks/cleared";
import { advanced, clickStart, moved, nextOpen, openedFromList, pressCounts, pressSettled, pressTime, rememberQueue } from "../../asks/focusQueue";
import { inboxOrder, parkedAs, readyNext } from "../../asks/inboxOrder";
import { RQ_ARROWS, RQ_CONTROLS, RQ_POPUPS, RQ_PRIMARY, classifyReviewQueueKey, completeReviewQueue, exitReviewQueue, inPath, isQueueActedOn, isReviewQueueActive, nextReviewAsk, recordQueueAction, reviewQueuePosition, rqOptionInputs, unrecordQueueAction } from "../../asks/reviewQueue";
import { isPopoutWindow } from "../../shell/popout";
import { useParked, whileShown } from "../../thread/parked";
import { inboxBeside, inboxWide } from "../../shell/inboxSplit";
import { shownScreen } from "../../shell/shownPlace";
import { inboxScopeOf, matchesInboxScope } from "../../asks/inboxScope";
import type { InboxScopeId } from "../../asks/inboxScope";
import { sweepableTick } from "../../asks/inboxSweep";
import type { InboxSweep } from "../../asks/inboxSweep";
import { reqKey } from "../../asks/sweepApprove";
import { isLeaving, leave, stay } from "../../asks/leaving";
import { plainWords } from "../../shell/refusals";
import { connectionOf, fetchAccessRequest, hostBlocked, hostConnected, integrationRows, nodeCapabilities, profilesOf, requestLeft, resolveAccessRequest, revokeOnce, rowsToFollow, sandboxesIntegrations, setAccess, useAccessRequest, useCatalog, useMachines } from "./api";
import { connectedAs, levelWord, machineIn, namedEntry, offeredLevels, ownLabel, placeKey, policyFor, profileMachine, profileShown, settingsPathOf } from "./catalog";
import { UNHEARD_HOST, entryLetsIn, hostsOf, othersCannot, othersGate } from "./Detail";
import type { ShutWhy } from "./Detail";
import { grantsOf, wholeOf } from "./AccessSheet";
import { grantUndoable, inLane, policyWithout } from "./grantLane";
import { hubMap } from "../../shell/hubMap";
import { openIntegrations } from "./launch";
import { runsWhere } from "./ThreadSuggestCard";
import type { AccessDecision, AccessPolicyRow, AccessRequestRow, Entry, Level, Machine, Place, ProfileRow } from "./types";
import "../../design/integrations.css";
import "../../i18n/catalogs/en/settingsInline";
import "../../i18n/catalogs/en/asks";
import { t } from "../../i18n/t";
import { colon, factComma, nameComma } from "../commas";
import { factGap } from "../../i18n/join";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

// ------------------------------------------------------------------ words, from the record

/** An access request's id (`irq_…`): its page in Inbox is drawn here, not by the ask's. */
export const isAccessRequestId = (id: string | null | undefined): boolean => str(id).startsWith("irq_");

/** The place a request is for, in words: its project's name, or Personal & Home. */
export function placeWord(place: Place | null | undefined, projects: readonly Row[]): string {
  if (!place || place.kind !== "project") return t("settingsInline.projectPage.personalHome");
  return str(projects.find((p) => str(p.id) === place.project)?.name) || t("settingsInline.folderAccess.project");
}

/** The title, made from the record: "Let Atlas use GitHub's Personal profile", or "Let Atlas use GitLab". */
export function requestTitle(place: string, integration: string, profile: string | null | undefined): string {
  return t("settingsInline.accessRequestCard.letUse", { place, v: profile ? t("settingsInline.accessRequestCard.sProfile", { integration, profile }) : integration });
}

/** What each answer reads: the first always names the place. */
export function answerWord(d: AccessDecision | string | null | undefined, place: string): string {
  if (d === "grant_to_project") return t("settingsInline.accessRequestCard.grant", { place });
  if (d === "allow_once") return t("settingsInline.accessRequestCard.allowOnce");
  if (d === "deny") return t("settingsInline.accessRequestCard.deny");
  return "";
}

/** The three answers, in order, the first the recommended one. */
export const DECISIONS: readonly AccessDecision[] = ["grant_to_project", "allow_once", "deny"];

/** What an answer does, said under it in Inbox (the thread's card has no room: its labels carry it). */
export function answerSays(d: AccessDecision, place: string, level: Level | undefined, who: string): string {
  if (d === "grant_to_project") return t(level === "read_only" ? "settingsInline.accessRequestCard.everyThreadCanReadNow.yes" : "settingsInline.accessRequestCard.everyThreadCanReadNow.no", { place });
  if (d === "allow_once") return t("settingsInline.accessRequestCard.threadOnly");
  return t("settingsInline.accessRequestCard.carriesWithout", { who });
}

/**
 * The profile fact: "Personal, okafor-at-home", or "Every profile" for the whole integration. A label Pill wrote by the
 * machine's name (`ownLabel`) says no name twice: iMessage's profile named after its Mac is that Mac, "Editing Mac", and
 * a browser's is "Chrome on Mac Studio".
 */
export function profileSays(p: Pick<ProfileRow, "name" | "account_label" | "fields"> | null | undefined, e?: Entry): string {
  if (!p) return t("settingsInline.accessRequestCard.everyProfile");
  const own = e && ownLabel(e, p);
  if (own && p.name === own.machine) return p.name;
  if (own && p.name === own.title) return own.says;
  return [p.name, own ? own.says : p.account_label].filter(Boolean).join(factComma());
}

/**
 * Words cut where a line may end inside them: after the `@` of each email address, so a long one on a narrow screen
 * goes on at its domain and not mid-word. A handle (`@octo`) and any other name stay whole.
 */
export const atBreaks = (s: string): string[] => s.split(/(?<=[^\s@]@)(?=[^\s@]+\.[^\s@])/);

/**
 * Ruling 36: the "Other machines" fact where its owner turned other machines off and the asking thread runs elsewhere:
 * "Off, Mac Studio only", or "Off" where its machine is not listed (gone, or not come yet).
 */
export function onlyOnSays(machine: string): string {
  return machine ? t("settingsInline.accessRequestCard.offOnly", { machine }) : t("settingsInline.advancedWords.off");
}

/**
 * The most a call from another machine or a sandbox gets, whatever the grant (`runtime.proxy_max_tier`, GitLab's
 * "Read-only"), or "" where its manifest holds it to none.
 */
export const remoteCapSays = (e: Pick<Entry, "raw"> | undefined): string => levelWord(e?.raw?.runtime?.proxy_max_tier);

/**
 * Whether the asking thread runs elsewhere than the machine that keeps it: in a sandbox, or on another machine.
 * Independent of the owner's switch, so the Remote cap is said for a request from elsewhere whether it is on or off.
 */
export const fromElsewhere = (at: { node: string; sandbox: boolean }, host: string): boolean => at.sandbox || (!!at.node && !!host && at.node !== host);

/**
 * Why the owner's switch cannot let other machines in from the card, as the integration's page says it
 * (`othersCannot`): a machine that keeps it is gone, offline, or cannot hold a tool's call in its own sandbox. "" where
 * every machine that keeps it lets a call in (`entryLetsIn`).
 */
export function enableCannot(e: Pick<Entry, "auth" | "raw">, hosts: readonly string[], machines: readonly Machine[], loaded: boolean, sandboxes: (node: string, offline: boolean) => boolean | undefined, why: (node: string, m: Machine | undefined) => ShutWhy): string {
  const gate = othersGate(hosts, (n) => entryLetsIn(e, n, machines, loaded, sandboxes));
  if (gate.open) return "";
  const blocked = gate.cannot.map((id) => {
    const m = machines.find((x) => x.id === id);
    const gone = !m && loaded;
    return { name: m?.name ?? (gone ? machineIn(machines, id) : UNHEARD_HOST()), why: gone ? ("gone" as const) : why(id, m) };
  });
  return othersCannot(e, blocked, hosts.flatMap((id) => machines.find((m) => m.id === id)?.name ?? []));
}

/** The switch's hint (m5): what turning it on reaches, beyond the thread that asked. */
export const enableHint = (name: string): string => t("settingsInline.accessRequestCard.turnsEveryThreadAccessNot", { name });

/** Whether an answer turns other machines on with it: asked for, and never with a Deny. */
export const enablesProxy = (d: AccessDecision, asked: boolean): boolean => asked && d !== "deny";

/**
 * Where each request of a thread stands in it: at the call that made it (`integration_request_access`), the newest
 * call made before it (with a little slack for two clocks), each call holding one. Calls made at the same time (a
 * Code Mode script's, each card at the script's start) are taken in the order they stand, so its first request holds
 * its first card however many more it makes. One with no such call is loose, and drawn after the thread's last turn
 * while it is open.
 */
export function placeRequests(calls: ReadonlyArray<{ key: string; at: number }>, rows: ReadonlyArray<Pick<AccessRequestRow, "id" | "created_at">>, slack = 5000): { at: Map<string, string>; loose: string[] } {
  const at = new Map<string, string>();
  const loose: string[] = [];
  const taken = new Set<string>();
  const byTime = [...calls].sort((a, b) => a.at - b.at);
  for (const r of [...rows].sort((a, b) => Number(a.created_at ?? 0) - Number(b.created_at ?? 0))) {
    const made = Number(r.created_at ?? 0);
    const open = made ? byTime.filter((c) => !taken.has(c.key) && c.at <= made + slack) : [];
    const newest = open.at(-1)?.at;
    const call = open.find((c) => c.at === newest);
    if (call) {
      taken.add(call.key);
      at.set(call.key, r.id);
    } else loose.push(r.id);
  }
  return { at, loose };
}

/** A request that waits on the member. */
export const isOpen = (r: Pick<AccessRequestRow, "state">): boolean => (r.state ?? "open") !== "answered";

/** The open requests an Inbox lists: every one in the Inbox of every place (`where` null), Home's own (`HOME_SCOPE`)
 *  or a project's in theirs. */
export function inboxRequests(rows: readonly AccessRequestRow[], where: InboxScopeId): AccessRequestRow[] {
  const pid = (r: AccessRequestRow) => (r.place?.kind === "project" ? r.place.project : "");
  return rows.filter((r) => isOpen(r) && !isLeaving(r.id) && matchesInboxScope(pid(r), where));
}

// ------------------------------------------------------------------ one request, read

/** Everything a request's card, row and page draw, kept current. */
function useRequest(id: () => string) {
  const m = useModel();
  const row = useAccessRequest(id);
  const catalog = useCatalog();
  const rows = integrationRows();
  const machines = useMachines();
  const thread = useRow("thread", () => str(row()?.thread) || null);
  const role = useRow("role", () => str(thread()?.role) || null);
  const node = useRow("node", () => str(thread()?.node) || null);
  const entry = createMemo((): Entry | undefined => namedEntry(catalog(), row()?.integration_id));
  const name = () => entry()?.name ?? t("settingsInline.accessRequestCard.integration");
  const conn = () => connectionOf(rows.connections(), str(entry()?.id));
  // By its machine's name now, as Settings says it.
  const profile = createMemo((): ProfileRow | undefined => {
    const r = row();
    if (!r?.profile || r.all_profiles) return undefined;
    return profileShown(entry(), conn(), profilesOf(rows.profiles(), r.integration_id).find((p) => p.id === r.profile), machines());
  });
  const place = () => placeWord(row()?.place, m.projects());
  const title = () => requestTitle(place(), name(), profile()?.name);
  const named = () => cap(str(role()?.name));
  // Its role gone, Hive in a project, as the head of its page says it (`AskOrigin`); Home has none to name.
  const who = () => named() || (thread()?.project ? "Hive" : t("settingsInline.accessRequestCard.agent"));
  // The asking thread runs elsewhere than the machine that keeps it (P2-4), whatever the owner's switch says.
  const remote = createMemo((): boolean => {
    const e = entry();
    const k = conn();
    if (!row() || !e?.proxyOptIn || !k) return false;
    return fromElsewhere(runsWhere(thread(), node()), profileMachine(k, profile()) ?? "");
  });
  // Ruling 36: its owner turned other machines off, and this thread runs elsewhere. On by default: only the owner's
  // `proxy_allowed: false` shuts it, as the hub reads it.
  const onlyOn = createMemo((): string => {
    const k = conn();
    if (!remote() || !k || k.proxy_allowed !== false) return "";
    return onlyOnSays(machines().find((m) => m.id === profileMachine(k, profile()))?.name ?? "");
  });
  // The most a call from elsewhere gets (GitLab: Read-only), said for every request from elsewhere, on or off.
  const remoteCap = () => (remote() ? remoteCapSays(entry()) : "");
  // Why the switch cannot let other machines in from here, as the integration's page says it; "" where it can.
  const cannot = createMemo((): string => {
    const e = entry();
    const k = conn();
    if (!onlyOn() || !e || !k) return "";
    const p = profile();
    const hosts = p ? [profileMachine(k, p)].filter((h): h is string => !!h) : hostsOf(e, k, profilesOf(rows.profiles(), e.id));
    return enableCannot(e, hosts, machines(), machines.loaded(), sandboxesIntegrations, (id, m) => hostBlocked(nodeCapabilities(id), hostConnected(m)));
  });
  // What the place may use of the integration now: kept as it was before a grant, for its Undo.
  const policy = (): AccessPolicyRow | undefined => {
    const r = row();
    return r ? policyFor(rows.policies(), r.place, r.integration_id) : undefined;
  };
  const profiles = () => profilesOf(rows.profiles(), str(row()?.integration_id));
  /** What the place had is known: its policies and the profiles have both come (an empty read is never "none"). */
  const policyKnown = () => rows.policiesLoaded() && rows.profilesLoaded();
  return { row, thread, role, entry, name, profile, profiles, policy, policyKnown, place, title, named, who, onlyOn, remoteCap, cannot, projectId: () => (row()?.place?.kind === "project" ? (row()!.place as { project: string }).project : "") };
}

type Request = ReturnType<typeof useRequest>;
/** What a request's toast says of it. */
type Told = { [K in "row" | "entry" | "name" | "profile" | "profiles" | "place" | "projectId"]: () => ReturnType<Request[K]> };

/** Said when an answer is refused with no reason a member can read. */
const SEND_FAILED = () => t("settingsInline.accessRequestCard.pillCouldntSendAnswerTry");

/** Said when an Undo is refused: the answer stands. */
const UNDO_FAILED = () => t("settingsInline.accessRequestCard.pillCouldntUndoTryAgain");

/** The writes to one place's access to one integration go one after the other (`grantLane.ts`). */
const laneOf = (r: Pick<AccessRequestRow, "place" | "integration_id">): string => `${placeKey(r.place)}/${r.integration_id}`;

/** What `r`'s place may use of its integration as the copy has it now, everything told of it so far read in. */
function policyNow(rows: GrantContext["rows"], r: AccessRequestRow): AccessPolicyRow | undefined {
  flush();
  return policyFor(rows.policies(), r.place, r.integration_id);
}

/**
 * Takes grants to one place back, in their lane: its access as it is by then, less what each of them gave (`was`: what the
 * place had before the first). What was granted there since stays.
 */
function putBack(asked: readonly AccessRequestRow[], e: Entry | undefined, was: AccessPolicyRow | undefined, profiles: readonly ProfileRow[], rows: GrantContext["rows"]) {
  const r = asked[0]!;
  return inLane(laneOf(r), async (until) => {
    const offered = e ? offeredLevels(e) : [];
    const to = asked.reduce((now, x) => policyWithout(x, was, now), policyNow(rows, r));
    const followed = rowsToFollow();
    const a = await setAccess({ place: r.place, integration_id: r.integration_id, ...wholeOf(to, offered), profiles: grantsOf(to, offered, profiles) });
    until(followed(a.ok ? a.rev : undefined));
    return a;
  });
}

/** Sends an answer to `r` as its lane's turn comes, telling what its place had just before (`had`, for its Undo). */
function answerInTurn(r: AccessRequestRow, d: AccessDecision, enable: boolean, had?: (was: AccessPolicyRow | undefined) => void) {
  return inLane(laneOf(r), async (until) => {
    had?.(policyNow(integrationRows(), r));
    const followed = rowsToFollow();
    const a = await resolveAccessRequest(r.id, d, { enable_proxy: enable });
    until(followed(a.ok ? a.rev : undefined));
    return a;
  });
}

/**
 * An answer given in Inbox, said in a toast (the row leaves the list; the page moves on): what was given and where,
 * Manage to its page in Settings, the thread that asked, and Undo where the record can take it back. A grant is taken
 * back by writing the place's access without it (`was`: what the place had before); Allow once by revoking its grant. A
 * Deny has no way back: the request stays answered. `undoable`: whether this answer has one (`grantUndoable`). `sent`: how the answer ends, when it is said before the hub has taken it (the page moves on
 * as it goes): Undo waits for it, and does nothing to one refused. Says the toast's id.
 */
function answeredToast(q: Told, d: AccessDecision, was: () => AccessPolicyRow | undefined, undoable: boolean, sent: Promise<{ ok: boolean }> = Promise.resolve({ ok: true })): string {
  const r = q.row();
  const e = q.entry();
  if (!r) return "";
  const thread = str(r.thread);
  const project = q.projectId() || null;
  const p = q.profile();
  const path = settingsPathOf(e, p);
  // Read now: an Inbox row is gone once answered, and its reads with it.
  const profiles = q.profiles();
  const failed = (a: { ok: boolean }) => void (a.ok || toast({ text: UNDO_FAILED(), tone: "fault" }));
  if (d === "deny") {
    return toast({ foot: true, text: t("settingsInline.accessRequestCard.accessDenied", { name: q.name() }), actions: thread ? [{ label: t("settingsInline.agentManagedSandboxes.openThread"), phoneLabel: t("settingsInline.sandboxes.thread"), run: () => openThread(thread, project, { under: null }) }] : [] });
  }
  const undo =
    d === "grant_to_project"
      ? async () => void ((await sent).ok && failed(await putBack([r], e, was(), profiles, integrationRows())))
      : async () => {
          if (!(await sent).ok) return;
          // The grant Allow once made is on the request's record once the answer is in.
          const grant = str((await fetchAccessRequest(r.id).catch(() => null))?.grant);
          failed(grant ? await revokeOnce(grant) : { ok: false });
        };
  return toast({
    foot: true,
    text: d === "allow_once" ? t("settingsInline.accessRequestCard.allowedOnce", { name: q.name() }) : t("settingsInline.accessRequestCard.granted", { name: q.name(), place: q.place() }),
    subtitle: d === "allow_once" ? t("settingsInline.accessRequestCard.threadOnly2") : levelWord(r.requested_tier) || undefined,
    actions: [
      ...(path.length ? [{ label: t("settingsInline.multiSource.manage"), primary: true, run: () => openIntegrations(...path) }] : []),
      ...(thread ? [{ label: t("settingsInline.sandboxes.thread"), quiet: true, run: () => openThread(thread, project, { under: null }) }] : []),
      ...(undoable ? [{ label: t("settingsInline.desktopIntegrationSection.undo"), undo: true, run: undo }] : []),
    ],
  });
}

/**
 * Answers a request: one press, the hub's answer awaited. A refusal is said in plain words where it was given.
 * `proxy`: other machines are turned on with a grant or Allow once (the owner's switch beside the answers).
 */
function useAnswer(row: () => AccessRequestRow | null | undefined, onDone?: (d: AccessDecision) => void, proxy: () => boolean = () => false) {
  const [busy, setBusy] = createSignal<AccessDecision | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [given, setGiven] = createSignal<AccessDecision | null>(null, { ownedWrite: true });
  const answer = async (d: AccessDecision) => {
    const r = row();
    if (busy() || !r) return;
    setBusy(d);
    setWhy("");
    const a = await answerInTurn(r, d, enablesProxy(d, proxy()));
    setBusy(null);
    if (!a.ok) return void setWhy(plainWords(a.reason, SEND_FAILED()) || SEND_FAILED());
    setGiven(d);
    onDone?.(d);
  };
  return { busy, why, given, answer };
}

/** Where an answer that gives access now shows in Settings; nowhere after a Deny, or for one with no page there. */
const grantedAt = (e: Entry | undefined, p: ProfileRow | undefined, d: AccessDecision | null | undefined): string[] => (e && (d === "grant_to_project" || d === "allow_once") ? settingsPathOf(e, p) : []);

/** After an answer that gives access, a row to where it now shows in Settings, with the level given. */
function Made(props: { entry: Entry | undefined; profile: ProfileRow | undefined; decision: AccessDecision | null | undefined; level: Level | undefined }): JSX.Element {
  const r = createMemo(() => {
    const e = props.entry;
    const p = props.profile;
    const path = grantedAt(e, p, props.decision);
    if (!e || !path.length) return null;
    return {
      name: connectedAs(e.name, e, p) || (p ? t("settingsInline.accessRequestCard.as2", { name: e.name, name2: p.name }) : e.name),
      side: props.decision === "allow_once" ? t("settingsInline.accessRequestCard.threadOnly2") : levelWord(props.level),
      href: hashOf(settingsAt("integrations", ...path)),
      go: () => openIntegrations(...path),
    };
  });
  return (
    <Show when={r()}>
      {(x) => (
        <ul class="ue-kids um-int-made">
          <li>
            <a
              class="ue-kid"
              href={x().href}
              onClick={(e) => {
                e.preventDefault();
                x().go();
              }}
            >
              <Ic i="i-plug" class="ic s ue-kid-i" />
              <span class="ue-kid-n">{x().name}</span>
              <Show when={x().side}>
                <span class="ue-kid-s">{x().side}</span>
              </Show>
            </a>
          </li>
        </ul>
      )}
    </Show>
  );
}

/**
 * The facts of what is asked: Integration, Profile (or "Every profile"), Level, and Other machines where its owner
 * turned them off for a thread that runs elsewhere (with its Remote cap, where its manifest holds calls from elsewhere
 * to a level); and, on its page once answered, the answer (`answer`). The title names the place.
 */
function Asked(props: { name: string; entry: Entry | undefined; profile: ProfileRow | undefined; level: Level | undefined; others?: string; cap?: string; answer?: string }): JSX.Element {
  return (
    <dl class="u-facts um-int-asked">
      <div>
        <dt>{t("settingsInline.integrations.integration")}</dt>
        <dd>{props.name}</dd>
      </div>
      <div>
        <dt>{t("settingsInline.accessRequestCard.profile")}</dt>
        <dd>
          <For each={atBreaks(profileSays(props.profile, props.entry))}>{(s, i) => <>{i() > 0 ? <wbr /> : ""}{s}</>}</For>
        </dd>
      </div>
      <Show when={levelWord(props.level)}>
        {(w) => (
          <div>
            <dt>{t("settingsInline.profile.level")}</dt>
            <dd>{w()}</dd>
          </div>
        )}
      </Show>
      <Show when={props.others}>
        {(o) => (
          <div>
            <dt>{t("settingsInline.places.otherMachines")}</dt>
            <dd>{o()}</dd>
          </div>
        )}
      </Show>
      {/* Never more than a call from elsewhere gets: its manifest's cap, for every request from elsewhere (P2-4). */}
      <Show when={props.cap}>
        {(c) => (
          <div>
            <dt>{t("settingsInline.accessRequestCard.remoteCap")}</dt>
            <dd>{c()}</dd>
          </div>
        )}
      </Show>
      <Show when={props.answer}>
        {(w) => (
          <div>
            <dt>{t("settingsInline.accessRequestCard.answered2")}</dt>
            <dd class="um-int-answer">{w()}</dd>
          </div>
        )}
      </Show>
    </dl>
  );
}

/**
 * Ruling 36: where its owner turned other machines off, the switch that turns them on with the answer (`enable_proxy`),
 * left off until the owner turns it, and the way to the integration's page in Settings. Where a machine that keeps it
 * cannot let a call in (gone, offline, no sandbox for a tool), why, in the switch's place (`cannot`).
 */
function OnlyOn(props: { says: string; entry: Entry | undefined; on: boolean; onChange: (on: boolean) => void; busy: boolean; cannot: string }): JSX.Element {
  return (
    <Show when={props.says}>
      <div class="um-int-only">
        <Show when={!props.cannot} fallback={<p class="um-int-say um-int-cannot">{props.cannot}</p>}>
          <Toggle class="um-int-only-on" label={t("settingsInline.setupSheet.otherMachinesSandboxes")} hint={enableHint(props.entry?.name ?? "it")} checked={props.on} disabled={props.busy} onChange={props.onChange} />
        </Show>
        <Show when={settingsPathOf(props.entry).length ? props.entry : undefined}>
          {(e) => (
            <button type="button" class="lk um-int-only-go" onClick={() => openIntegrations(e().id)}>
              {t("settingsInline.setupSheet.open", { name: e().name })}
            </button>
          )}
        </Show>
      </div>
    </Show>
  );
}

// ------------------------------------------------------------------ in its thread

/** The request in its thread: the thread view's ask card, word for word, with its facts and its three answers. */
export function AccessRequestCard(props: { id: string }): JSX.Element {
  const q = useRequest(() => props.id);
  let head: HTMLElement | undefined;
  const [folded, setFolded] = createSignal<boolean | null>(null, { ownedWrite: true });
  const [proxy, setProxy] = createSignal(false, { ownedWrite: true });
  const a = useAnswer(
    () => q.row(),
    () => {
      setFolded(true);
      requestAnimationFrame(() => head?.focus({ preventScroll: true }));
    },
    () => !!q.onlyOn() && !q.cannot() && proxy(),
  );
  const decision = () => q.row()?.decision ?? a.given();
  const open = () => !!q.row() && isOpen(q.row()!) && !a.given();
  const shown = () => (folded() === null ? open() : !folded());
  return (
    <Show when={q.row()}>
      {(r) => (
        <details
          class="ue-card u-on-panel um-int-card"
          data-kind="ask"
          data-state={open() ? "open" : "answered"}
          data-mode={open() ? (r().blocking ? "you" : "background") : undefined}
          data-id={r().id}
          open={shown()}
          onToggle={(e) => {
            const now = (e.currentTarget as HTMLDetailsElement).open;
            if (now !== shown()) setFolded(!now);
          }}
        >
          <summary class="ue-card-h" ref={(el: HTMLElement) => (head = el)}>
            <Ic i="i-ask" class="ic s ue-card-i" />
            <span class="ue-card-t">
              <span class="u-sr">{t("settingsInline.accessRequestCard.question")}{" "}</span>
              {t("settingsInline.accessRequestCard.askedYou", { title: q.title() })}
            </span>
            <Show when={!open()}>
              <span class="ue-card-s">{t("settingsInline.accessRequestCard.answered")}</span>
            </Show>
            <Ic i="i-chev" class="ic s ue-chev" />
          </summary>
          <div class="ue-card-b">
            <p class="ue-card-meta">{t("settingsInline.accessRequestCard.question2")}</p>
            <Show when={str(r().reason).trim()}>
              {(t) => (
                <div class="ue-qa-t">
                  <p>{t()}</p>
                </div>
              )}
            </Show>
            <Asked name={q.name()} entry={q.entry()} profile={q.profile()} level={r().requested_tier} others={open() ? q.onlyOn() : ""} cap={q.remoteCap()} />
            <Show when={open()}>
              <OnlyOn says={q.onlyOn()} entry={q.entry()} on={proxy()} onChange={(on) => setProxy(on)} busy={!!a.busy()} cannot={q.cannot()} />
            </Show>
            <Show when={!open() && decision()}>
              <div class="ue-qa">
                <span class="ue-k">{t("settingsInline.accessRequestCard.answered2")}</span>
                <div class="ue-qa-t">
                  <p>{answerWord(decision(), q.place())}</p>
                </div>
              </div>
            </Show>
            <Show when={!open()}>
              <Made entry={q.entry()} profile={q.profile()} decision={decision()} level={r().requested_tier} />
            </Show>
            <Show when={open()}>
              <div class="ue-acts">
                <For each={DECISIONS}>
                  {(d) => (
                    <Btn kind={d === "grant_to_project" ? "pri" : ""} disabled={!!a.busy()} aria-busy={a.busy() === d ? "true" : undefined} onClick={() => void a.answer(d)}>
                      {answerWord(d, q.place())}
                    </Btn>
                  )}
                </For>
              </div>
              <Show when={a.why()}>
                <p class="ask-err" role="alert">
                  <Ic i="i-fault" class="ic s" />
                  <span>{a.why()}</span>
                </p>
              </Show>
            </Show>
          </div>
        </details>
      )}
    </Show>
  );
}

// ------------------------------------------------------------------ in Inbox: its row

/** The requests being granted from a list: their ticks wait. One granted stays here, as its row is on its way out. */
const [answeringRequests, setAnsweringRequests] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
export { answeringRequests };

/** What granting from a list reads: the catalog, the integrations' rows, the machines and the projects, as the Inbox holds them. */
export interface GrantContext {
  catalog: () => readonly Entry[];
  rows: Pick<ReturnType<typeof integrationRows>, "policies" | "policiesLoaded" | "profiles" | "profilesLoaded" | "connections">;
  machines: () => readonly Machine[];
  projects: () => readonly Row[];
}

/** A request as its toast says it, read now: its row and its reads are gone once it is answered. */
function toldOf(r: AccessRequestRow, ctx: GrantContext): Told {
  const entry = namedEntry(ctx.catalog(), r.integration_id);
  const profiles = profilesOf(ctx.rows.profiles(), r.integration_id);
  const profile = r.profile && !r.all_profiles ? profileShown(entry, connectionOf(ctx.rows.connections(), r.integration_id), profiles.find((p) => p.id === r.profile), ctx.machines()) : undefined;
  const place = placeWord(r.place, ctx.projects());
  return { row: () => r, entry: () => entry, name: () => entry?.name ?? t("settingsInline.accessRequestCard.integration"), profile: () => profile, profiles: () => profiles, place: () => place, projectId: () => (r.place?.kind === "project" ? r.place.project : "") };
}

/** What was granted, by name: "Resend, GitLab, GitHub"; past three, the first two and how many more. */
export function grantedNames(names: readonly string[]): string {
  const each = [...new Set(names)];
  return each.length <= 3 ? each.join(nameComma()) : `${each.slice(0, 2).join(nameComma())} +${each.length - 2}`;
}

/**
 * Grants each request to its place, as its row's tick says. Requests for one integration in one place go one after the
 * other, the rest side by side. One granted alone is said as ever (`answeredToast`). Several, or one with another toast
 * behind it (`withAsks`: asks answered in the same gesture; a refusal), are said in one toast with each by name and level
 * in its Details: open, they fan the deck, so a finger reaches the toast behind too. Its one Undo writes back what each
 * place had before. A refusal is said in plain words, before the grants so it never stands over their Undo, and its tick
 * is live again.
 */
export async function answerRequests(requests: readonly AccessRequestRow[], ctx: GrantContext, withAsks = false): Promise<void> {
  const todo = requests.filter((r) => isOpen(r) && !answeringRequests().has(r.id) && !isLeaving(r.id));
  if (!todo.length) return;
  setAnsweringRequests((was) => new Set([...was, ...todo.map((r) => r.id)]));
  const byLane = new Map<string, Told[]>();
  for (const r of todo) {
    const key = laneOf(r);
    byLane.set(key, [...(byLane.get(key) ?? []), toldOf(r, ctx)]);
  }
  const done = await Promise.all(
    [...byLane].map(([key, asked]) =>
      inLane(key, async (until) => {
        const was = policyNow(ctx.rows, asked[0]!.row()!);
        const known = ctx.rows.policiesLoaded() && ctx.rows.profilesLoaded();
        const granted: Told[] = [];
        const refused: Array<{ id: string; why: string }> = [];
        for (const q of asked) {
          const followed = rowsToFollow();
          const a = await resolveAccessRequest(q.row()!.id, "grant_to_project");
          const shown = followed(a.ok ? a.rev : undefined);
          if (a.ok) until(shown), granted.push(q);
          else refused.push({ id: q.row()!.id, why: plainWords(a.reason, SEND_FAILED()) || SEND_FAILED() });
        }
        return { was, known, granted, refused };
      }),
    ),
  );
  const refused = done.flatMap((l) => l.refused);
  if (refused.length) {
    const back = new Set(refused.map((x) => x.id));
    setAnsweringRequests((was) => new Set([...was].filter((id) => !back.has(id))));
  }
  const took = done.filter((l) => l.granted.length > 0);
  // As they stood in the list, not as their answers came.
  const at = new Map(todo.map((r, i) => [r.id, i]));
  const granted = took.flatMap((l) => l.granted).sort((a, b) => at.get(a.row()!.id)! - at.get(b.row()!.id)!);
  if (refused.length) toast({ text: refused.length === 1 ? refused[0]!.why : t("settingsInline.accessRequestCard.accessRequestsNotGranted", { n: refused.length }), subtitle: refused.length === 1 ? undefined : refused[0]!.why, tone: "fault" });
  const one = granted.length === 1 ? granted[0]! : null;
  if (one && !withAsks && !refused.length) answeredToast(one, "grant_to_project", () => took[0]!.was, grantUndoable("grant_to_project", took[0]!.known, false));
  else if (granted.length) {
    // Home's Inbox holds every project's: each row says where, once they are not all in one place.
    const places = new Set(granted.map((q) => placeKey(q.row()!.place))).size > 1;
    const undo = async () => {
      const back = await Promise.all(took.map((l) => putBack(l.granted.map((q) => q.row()!), l.granted[0]!.entry(), l.was, l.granted[0]!.profiles(), ctx.rows)));
      if (back.some((a) => !a.ok)) toast({ text: UNDO_FAILED(), tone: "fault" });
    };
    toast({
      foot: true,
      text: one ? t("settingsInline.accessRequestCard.granted", { name: one.name(), place: one.place() }) : t("settingsInline.accessRequestCard.grantedAccessRequests", { n: granted.length }),
      subtitle: one ? levelWord(one.row()!.requested_tier) || undefined : grantedNames(granted.map((q) => q.name())),
      details: {
        items: granted.map((q) => {
          const r = q.row()!;
          const thread = str(r.thread);
          return {
            label: [q.name(), levelWord(r.requested_tier), places && q.place()].filter(Boolean).join(factComma()),
            actions: thread ? [{ label: t("settingsInline.sandboxes.thread"), run: () => openThread(thread, q.projectId() || null, { under: null }) }] : [],
          };
        }),
      },
      // As one grant's: only when what each place had was read (M7).
      actions: took.every((l) => l.known) ? [{ label: t("settingsInline.desktopIntegrationSection.undo"), undo: true, run: undo }] : [],
    });
  }
}

/** One open request as an Inbox row: its title, the one-press answer its tick gives, who asked, when. */
function RequestRow(props: { request: AccessRequestRow; showProject: boolean; swept: boolean; onTickDown: (e: PointerEvent) => void; onTick: (e: MouseEvent) => void }): JSX.Element {
  const q = useRequest(() => props.request.id);
  // One phrase, as the head of its page says it: "Hive in Launch prep", and a thread called what its role is, once.
  const from = () => provenance({ role: q.named(), hive: !!q.thread()?.project, thread: str(q.thread()?.title) }) || q.who();
  // Open beside the list, its row is marked as an ask's is (NeedsYou.tsx).
  const openHere = () => {
    const s = shownScreen();
    return s.kind === "needs" && s.ask === props.request.id;
  };
  return (
    <li class={{ akr: true, "um-int-rq": true, tk: true, swept: props.swept, "akr-op": openHere() }} data-request-id={props.request.id}>
      <button type="button" class="ar akr" onClick={() => openAsk(props.request.id)}>
        <span class="akr-pi" aria-hidden="true">
          <Ic i="i-plug" class="ic s" />
        </span>
        <span class="l1 akr-t">
          <span class="pal-t">
            <bdi>{q.title()}</bdi>
          </span>
        </span>
        <span class="akr-an">
          <span class="akr-a1">
            <span class="rt">{answerWord("grant_to_project", q.place())}</span>
          </span>
        </span>
        <span class="l2">
          {/* The project and who asked in their own order on a right-to-left page, as an ask's row (NeedsYou.tsx). */}
          <span class="akr-by" dir="auto">
            <Show when={props.showProject}>
              <ProjectTag project={q.projectId() || null} />
              <Show when={from()}>
                <span class="akr-c">{factGap()}</span>
              </Show>
            </Show>
            <span class="akr-who">{from()}</span>
          </span>
        </span>
        <span class="akr-at num">
          <bdi>{ago(Number(props.request.created_at ?? 0) || null)}</bdi>
        </span>
      </button>
      <button
        type="button"
        class="u-ib ib apr"
        data-hold=""
        ref={(el: HTMLButtonElement) => sweepableTick(el)}
        aria-label={`${answerWord("grant_to_project", q.place())}${colon()}${q.title()}`}
        title={answerWord("grant_to_project", q.place())}
        disabled={answeringRequests().has(props.request.id)}
        onPointerDown={(e) => props.onTickDown(e)}
        onClick={(e) => props.onTick(e)}
      >
        <Ic i="i-check" class="ic s" />
      </button>
    </li>
  );
}

/** Inbox's group of open access requests, in this place's Inbox. Never a "Dismiss" beside the answers. */
export function AccessRequestGroup(props: { where: InboxScopeId; showProject: boolean; sweep: InboxSweep }): JSX.Element {
  const rows = integrationRows();
  const listed = createMemo(() => inboxRequests(rows.requests(), props.where));
  const [folded, setFolded] = createSignal(false);
  return (
    <Show when={listed().length > 0}>
      <section class="gp um-int-rqs" aria-labelledby="g-access-h" data-group="access">
        <h2 id="g-access-h">
          <button type="button" class="fw" aria-expanded={folded() ? "false" : "true"} aria-controls="g-access" onClick={() => setFolded(!folded())}>
            <Ic i="i-chev" class="ic s" />
            <span class="one">
              {t("settingsInline.accessRequestCard.accessRequests")}
              <span class="q num">{listed().length}</span>
            </span>
          </button>
        </h2>
        <Show when={!folded()}>
          <div id="g-access">
            <ul class="al akrl">
              <For each={listed()} keyed={(r) => r.id}>
                {(r) => <RequestRow request={r()} showProject={props.showProject} swept={props.sweep.swept().has(reqKey(r().id))} onTickDown={(e) => props.sweep.down(reqKey(r().id), e)} onTick={(e) => props.sweep.tick(reqKey(r().id), e)} />}
              </For>
            </ul>
          </div>
        </Show>
      </section>
    </Show>
  );
}

// ------------------------------------------------------------------ in Inbox: its page

/**
 * Each request's last answer the hub refused, and why, said on it as it opens again with that answer still picked (its
 * button has the focus: the key that sent a Deny, pressed again, never grants); gone with its next answer.
 */
const refusals = hubMap<{ why: string; gave: AccessDecision }>();

/**
 * The request's page in Inbox (`#/needs/<request>`): the ask's own page, with a choice of three answers, each saying
 * what it does under it. The recommended one is picked from the start, so the primary reads "Grant to <place>".
 *
 * It is one of the asks that wait, first in the list's order, so it is stepped to, answered and gone on from as any other
 * (`asks/inboxOrder.ts`): the answer goes, and the next that waits is there in the same step, before the hub has said it
 * took it. Refused, it opens again where the screen still is, with why. The keys are an ask's (`asks/reviewQueue.ts`) but
 * for S and N: it has no thread of its own to put to sleep, and its answer takes no comment.
 */
export function AccessRequestPage(props: { id: string }): JSX.Element {
  const m = useModel();
  const q = useRequest(() => props.id);
  /** Drawn ahead of its turn, or just left (`AskPanes.tsx`): out of sight, it takes no key and no focus. */
  const parked = useParked();
  const stands = parkedAs(parked);
  const refused = untrack(() => refusals.get(props.id));
  const [pick, setPick] = createSignal<AccessDecision>(refused?.gave ?? "grant_to_project", { ownedWrite: true });
  const [proxy, setProxy] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal(refused?.why ?? "", { ownedWrite: true });
  /** Open to be answered: never while an answer given here is still on its way (another grant to the same place goes first). */
  const open = () => !!q.row() && isOpen(q.row()!) && !isLeaving(props.id);
  /** The answer given here, while it is on its way. */
  const [given, setGiven] = createSignal<AccessDecision | undefined>(undefined, { ownedWrite: true });
  const decision = () => q.row()?.decision ?? given();
  // Answered, wherever it was: a refusal of before is nothing to say of it any more.
  createEffect(
    () => !!q.row() && !isOpen(q.row()!),
    (done) => void (done && refusals.delete(props.id)),
  );
  // Refused, the page is where it was read, why and its button on screen, as an ask's is (`keepPlace.ts`).
  let sentFrom: ReturnType<typeof placeOf> | undefined;
  let letPlaceGo: (() => void) | undefined;
  const placeDone = () => {
    sentFrom?.stop();
    letPlaceGo?.();
  };
  onCleanup(placeDone);
  createEffect(parked, (away, was) => void (away && was === false && placeDone()));
  const stayAt = (at: Parameters<typeof keepPlace>[1]) => {
    letPlaceGo?.();
    if (!gone && rootEl) letPlaceGo = keepPlace(rootEl, at);
  };
  const group = `irq-${props.id}`;
  const asks = () => t("settingsInline.accessRequestCard.giveAccess", { place: q.place() });
  // By what they say: any project's row written makes the projects anew, and a list of new objects would draw the
  // answers again, the one under the keyboard with them.
  const choices = createMemo(() => DECISIONS.map((d) => ({ id: d, label: answerWord(d, q.place()), consequence: answerSays(d, q.place(), q.row()?.requested_tier, q.who()) })), { equals: sameContent });
  const manage = () => grantedAt(q.entry(), q.profile(), decision());
  /** A crumb pressed: the Inbox as its own ways out go back to it (its row takes the keyboard). */
  const goUp = (c: Crumb) => {
    if (c.to && hashOf(c.to) === hashOf(listPlace())) return backToList();
    climb(c);
  };

  // ---- Beside the Inbox's list, or expanded from there to the full column (`askExpand.ts`), as an ask is ----
  let rootEl: HTMLDivElement | undefined;
  const expanded = () => isAskExpanded(props.id);
  const besideAgain = () => expanded() && expandedFromSplit() && inboxWide();
  /** After a press took its own button away: the focus on `sel`, never lost. */
  let focusFrame = 0;
  const keepFocus = (sel: string) => {
    // The last press has it: one still waiting for its frame is dropped.
    cancelAnimationFrame(focusFrame);
    focusFrame = requestAnimationFrame(() => {
      const at = document.activeElement;
      if (!at || at === document.body) rootEl?.querySelector<HTMLElement>(sel)?.focus({ preventScroll: true });
    });
  };
  const expand = () => {
    expandAsk(props.id, { fromSplit: true });
    keepFocus(".akv-t");
  };
  const showBeside = () => {
    collapseExpandedAsk();
    keepFocus(".akv-exp");
  };
  /** Where Escape goes from a request that is not beside the list: where it was opened from; to the list (its row taking the keyboard) when that is the Inbox or nothing. */
  const back = () => {
    const prev = previousPlace();
    if (prev && hashOf(prev) !== hashOf(listPlace())) return void goBack(listPlace());
    backToList();
  };

  // ---- Where it stands among what waits: the stepper, a Quick review, what comes next ----
  const where = untrack(() => inboxScopeOf(place()));
  const order = inboxOrder(m, where);
  const queued = () => openedFromList() === props.id;
  const rqOn = () => isReviewQueueActive() && queued();
  /** A Quick review's row is its bar alone, with no trail before it; a pop-out has no bar and keeps its trail (`AskView.tsx`). */
  const rqRow = () => rqOn() && !isPopoutWindow();
  let lastOrder: string[] = [];
  createEffect(() => (parked() ? null : order()), (o) => {
    if (!o?.includes(props.id)) return;
    lastOrder = o;
    rememberQueue(o);
  });
  readyNext(() => props.id, order, queued, parked);
  const steps = () => (rqOn() ? order().filter((id) => id === props.id || !isQueueActedOn(id)) : order());
  const pos = () => steps().indexOf(props.id);
  const step = (d: number) => {
    const o = steps();
    const i = o.indexOf(props.id);
    const next = i < 0 ? (rqOn() && d > 0 ? nextReviewAsk(lastOrder, props.id, o) : null) : o[i + d];
    if (!next) return;
    handOff(rootEl, d > 0 ? "next" : "previous", { sideways: rqOn() });
    openAsk(next, { replace: true });
  };
  let gone = false;
  onCleanup(() => (gone = true));
  createEffect(parked, (away, was) => void (away && was === false && (gone = true)));

  /** Answered: the next that waits, or the list after the last. Where the screen went; undefined where it stays (opened from its thread). */
  const goOn = (): string | null | undefined => {
    if (!queued() || gone) return undefined;
    const last = () => {
      leftAsk(where, order().filter((id) => id !== props.id && !isQueueActedOn(id)).length);
      if (!phone()) handOff(rootEl, "answered");
      backToList();
      return null;
    };
    const running = isReviewQueueActive();
    if (running) recordQueueAction("answered", props.id);
    // Expanded on its own: back to the list, never on into another.
    if (!running && expanded()) return last();
    const next = running ? nextReviewAsk(lastOrder, props.id, order()) : nextOpen(lastOrder, props.id, order());
    if (!next) {
      if (running) completeReviewQueue();
      return last();
    }
    advanced([`ask:${next}`]);
    handOff(rootEl, "answered");
    openAsk(next, { replace: true });
    return next;
  };

  /** The answer sent, said, and gone on from in one step; refused, it is open again where the screen still is. */
  const give = (d: AccessDecision, e?: Event) => {
    const r = q.row();
    const id = props.id;
    if (!r || !open() || gone || parked()) return;
    const known = q.policyKnown();
    const enable = enablesProxy(d, !!q.onlyOn() && !q.cannot() && proxy());
    const undoable = grantUndoable(d, known, enable);
    // One that came by itself, or under the bounce of the press before it, takes a press a moment later (`focusQueue.ts`),
    // and later still an answer no Undo takes back.
    if (!(undoable ? pressCounts : pressSettled)(`ask:${id}`, e instanceof MouseEvent ? clickStart(e) : pressTime(e))) return;
    // Read now: this view is gone by the time the hub answers.
    const now = { entry: q.entry(), name: q.name(), profile: q.profile(), profiles: q.profiles(), place: q.place(), project: q.projectId() };
    const told: Told = { row: () => r, entry: () => now.entry, name: () => now.name, profile: () => now.profile, profiles: () => now.profiles, place: () => now.place, projectId: () => now.project };
    refusals.delete(id);
    setWhy("");
    // What the place had, for Undo, is read as this answer's turn comes: after any grant before it to the same place and
    // integration, so taking this one back never takes that one with it.
    let was: AccessPolicyRow | undefined;
    const going = answerInTurn(r, d, enable, (had) => (was = had));
    requestLeft(id, going);
    hapticNotify("success");
    const mine = {};
    leave(id, mine);
    letPlaceGo?.();
    sentFrom?.stop();
    const from = (sentFrom = placeOf(rootEl, "send"));
    setGiven(d);
    const said = answeredToast(told, d, () => was, undoable, going);
    const went = goOn();
    void going.then((a) => {
      stay(id, mine);
      from.stop();
      if (a.ok) return;
      hapticNotify("warning");
      setGiven(undefined);
      const words = plainWords(a.reason, SEND_FAILED()) || SEND_FAILED();
      unrecordQueueAction(id);
      dismissToast(said);
      const say = () => void toast({ text: words, tone: "fault" });
      // Still on it: said here, and nothing is kept for another visit. Opened from its thread and left since: in a toast.
      if (went === undefined) {
        if (gone) return say();
        setWhy(words);
        return stayAt(from);
      }
      refusals.set(id, { why: words, gave: d });
      const s = untrack(place).screen;
      if (s.kind !== "needs" || (s.ask ?? null) !== went) return say();
      // It comes back under the pointer by itself: a press waits a while before it counts there. Its own bar says why, so
      // no toast says it again, unless something held where the member is keeps it from opening.
      moved([`ask:${id}`]);
      let back = false;
      openAsk(id, { taken: () => ((back = true), comesBackAt(id, from)) });
      if (!back) say();
    });
  };

  // ---- The keys: an ask's own (`reviewQueue.ts`), whichever way it was opened ----
  whileShown(parked, () => {
    const modalOver = () => [...document.querySelectorAll<HTMLElement>('[aria-modal="true"], dialog[open]')].some((d) => d.getClientRects().length > 0 && !(rootEl && d.contains(rootEl)));
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented || !rootEl || isPopoutWindow()) return;
      const at = (e.composedPath()[0] ?? e.target) as HTMLElement | null;
      // A field's keys are its own (a picked answer is no field); so are a menu's, a toast's, or those of a dialog over the page.
      if (at && (at.isContentEditable || at.matches?.('textarea, select, input:not([type="radio"], [type="checkbox"])'))) return;
      if (inPath(e, RQ_POPUPS) || inPath(e, KEEP_LIVE) || modalOver()) return;
      const single = expanded() || !queued();
      const within = (sel: string) => {
        const path = e.composedPath();
        const i = path.indexOf(rootEl!);
        return (i >= 0 ? path.slice(0, i) : path).some((n) => n instanceof Element && n.matches(sel));
      };
      const act = classifyReviewQueueKey({ key: e.key, repeat: e.repeat, shift: e.shiftKey, control: within(RQ_CONTROLS), arrows: within(RQ_ARROWS), rtl: getComputedStyle(rootEl).direction === "rtl", answerable: open(), snoozable: false, single });
      const primary = act?.do === "primary" || (e.key.toLowerCase() === "a" && !e.repeat && open());
      if (primary) {
        const pri = rootEl.querySelector<HTMLButtonElement>(RQ_PRIMARY);
        if (!pri || pri.disabled) return;
        e.preventDefault();
        give(pick(), e);
        return;
      }
      if (!act) return;
      switch (act.do) {
        case "exit":
          if (expanded() && escapeTaken(e, rootEl)) return;
          e.preventDefault();
          if (besideAgain()) return showBeside();
          if (rqOn()) exitReviewQueue();
          else if (expanded()) {
            collapseExpandedAsk();
            return back();
          } else if (!queued()) return back();
          return backToList();
        case "step":
          e.preventDefault();
          return step(act.by);
        case "option": {
          const input = rqOptionInputs(rootEl.querySelector("[data-rq-opt-target] fieldset.aop"))[act.n - 1];
          e.preventDefault();
          if (input && !input.checked) input.click();
          return;
        }
        default:
          return;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
  // In sight, it comes to rest as any ask handed on to does, and its title takes the focus once, as an ask's.
  // Brought back by a refusal, it is where it was read, and the focus is its button's.
  let drawnOnce = false;
  createEffect(
    () => !!q.row() && !parked(),
    (on) => {
      if (!on || drawnOnce) return;
      drawnOnce = true;
      const back = cameBackAt(props.id);
      queueMicrotask(() => {
        if (gone || !rootEl) return;
        if (handingOver()) arriveFrom(rootEl);
        if (back) return stayAt(back);
        const at = document.activeElement;
        if (at && (rootEl.contains(at) || at.closest("[role=menu]:not([data-ending-style]), [role=dialog]:not([data-ending-style])"))) return;
        rootEl.querySelector<HTMLElement>(".akv-t")?.focus({ preventScroll: true });
      });
    },
  );
  // Not found only once the row has had time to come: never said while it is on its way.
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  const timer = setTimeout(() => setLate(true), 1500);
  onCleanup(() => clearTimeout(timer));

  /** Open thread, in the title's row as every ask's (`AskView.tsx`). */
  const actions = () => (
    <Show when={str(q.row()?.thread)}>
      {(one) => (
        <span class="akv-acts" role="group" aria-label={t("settingsInline.accessRequestCard.ask")}>
          <button type="button" class="btn ask-src" aria-label={t("settingsInline.agentManagedSandboxes.openThread")} title={t("settingsInline.agentManagedSandboxes.openThread")} onClick={() => openThread(one(), q.projectId() || null)}>
            <Ic i="i-open" class="ic s" />
            <span class="akv-al">{t("settingsInline.agentManagedSandboxes.openThread")}</span>
          </button>
        </span>
      )}
    </Show>
  );
  const at = () => reviewQueuePosition(props.id, order());
  const noSnooze = createMenuController<string>();
  /** The stepper, or a Quick review's bar in its place. */
  const nav = () => (
    <Show when={!isPopoutWindow()}>
      <Show when={queued() && pos() >= 0 && !rqOn() && !expanded()}>
        <QueueSteps at={pos() + 1} of={steps().length} onStep={step} />
      </Show>
      <Show when={rqOn()}>
        <ReviewQueueBar
          current={at().current}
          total={at().total}
          canPrev={pos() > 0}
          canNext={pos() >= 0 ? pos() < steps().length - 1 : !!nextReviewAsk(lastOrder, props.id, steps())}
          onStep={step}
          onExit={() => {
            exitReviewQueue();
            backToList();
          }}
          thread={null}
          threadName=""
          snoozeMenu={noSnooze}
          onSnoozeOpen={() => {}}
          onSnoozed={() => {}}
          phone={phone()}
        />
      </Show>
    </Show>
  );
  const keys = () => <ReviewQueueKeys root={() => rootEl} answerable={open()} snoozable={false} single={expanded() || !queued()} beside={besideAgain()} closes={!expanded() && !rqOn()} />;
  return (
    <div ref={(el: HTMLDivElement) => (rootEl = el)} class={{ main: stands() !== "", nar: true, akv: true, "um-int-rqp": true }} data-parked={stands()} aria-hidden={parked() ? "true" : undefined} inert={parked() ? true : undefined} data-keys={!isPopoutWindow() ? "" : undefined} data-review-queue={rqRow() ? "" : undefined} data-single-expand={expanded() ? "" : undefined} data-ask={stands() === "ready" ? "" : props.id} data-state={q.row() ? (open() ? "open" : "answered") : undefined}>
      <Show
        when={phone()}
        fallback={
          <div class="akv-nav" data-trail-host>
            {/* Beside the Inbox's list there is nothing to go up to: it closes. */}
            <Show
              when={!inboxBeside()}
              fallback={
                <>
                  <button type="button" class="ib akv-x" aria-label={t("settingsInline.setupSheet.close")} title={t("settingsInline.setupSheet.close")} onClick={() => backToList()}>
                    <Ic i="i-x" />
                  </button>
                  <button type="button" class="ib akv-exp" aria-label={t("settingsInline.accessRequestCard.expand")} title={t("settingsInline.accessRequestCard.expand")} onClick={expand}>
                    <Ic i="i-full" class="ic s" />
                  </button>
                </>
              }
            >
              <Show when={!rqRow()}>
                <ScreenTrail shape="stacked" onGo={goUp} />
              </Show>
            </Show>
            <Show when={besideAgain()}>
              <button type="button" class="btn akv-col" aria-label={t("settingsInline.accessRequestCard.showBesideInbox")} title={t("settingsInline.accessRequestCard.showBesideInboxEsc")} onClick={showBeside}>
                <Ic i="i-beside" class="ic s" />
                <span class="akv-col-w">{t("settingsInline.accessRequestCard.showBesideInbox")}</span>
              </button>
            </Show>
            {nav()}
            <Show when={!isPopoutWindow()}>
              <span class="akv-end">{keys()}</span>
            </Show>
          </div>
        }
      >
        <header class="pgh u-trail-h">
          {/* In a Quick review its bar has the first row in the trail's place, with Open thread at its end as ever, before the
              title in the page as on the screen. */}
          <Show when={rqRow()} fallback={<ScreenTrail shape="stacked" onGo={goUp} />}>
            {nav()}
            {actions()}
          </Show>
          {/* Whole, on as many lines as it takes: it names the profile asked for at its end, which a cut would hide. */}
          <h1 class="tt who one akv-t u-trail-who" id={q.row() ? `${group}-t` : undefined} tabindex="-1" title={q.row() ? q.title() : undefined} data-whole="">
            <bdi>{q.row() ? q.title() : t("settingsInline.accessRequestCard.ask2")}</bdi>
          </h1>
          <Show when={!rqRow()}>
            {nav()}
            {actions()}
          </Show>
        </header>
      </Show>
      <Show
        when={q.row()}
        fallback={
          <div class="akv-nf" hidden={!late()}>
            <p class="nil">{t("settingsInline.accessRequestCard.askNotFound")}</p>
            <button type="button" class="btn" onClick={backToList}>
              {t("settingsInline.accessRequestCard.backToInbox")}
            </button>
          </div>
        }
      >
        {(r) => (
          <article class="akv-a" aria-labelledby={`${group}-t`}>
            <header class="akv-h">
              <Show when={!phone()}>
                <div class="akv-tr">
                  <h1 class="tt akv-t" id={`${group}-t`} tabindex="-1" title={q.title()} data-whole="">
                    <bdi>{q.title()}</bdi>
                  </h1>
                  {actions()}
                </div>
              </Show>
              <div class="akv-m">
                <Show when={!open()}>
                  <span class="akv-st" data-state="answered">
                    {t("settingsInline.accessRequestCard.answered")}
                  </span>
                </Show>
                <AskOrigin ask={{ thread: r().thread, project: q.projectId() } as Row} thread={q.thread()} role={q.role()} inThread={!!r().thread && trailThread() === str(r().thread)} class="q akv-from" tag={<ProjectTag project={q.projectId() || null} />} />
              </div>
            </header>
            <div class="akv-b">
              <Show when={str(r().reason).trim()}>
                {(one) => (
                  <section class="um-int-why" aria-labelledby={`${group}-why`}>
                    <h2 class="akq-h" id={`${group}-why`}>
                      {t("settingsInline.accessRequestCard.why")}
                    </h2>
                    <p>{one()}</p>
                  </section>
                )}
              </Show>
              {/* An ask's question card (`.akq-card`, asks-focus.css): the facts and the three answers in it. */}
              <section class="akv-pt akq akq-card um-int-q" aria-labelledby={`${group}-q`} data-rq-opt-target={open() ? "" : undefined}>
                <h2 class="akq-h" id={`${group}-q`}>
                  <span class="akv-q">{asks()}</span>
                </h2>
                <div class="akq-b">
                  <Asked name={q.name()} entry={q.entry()} profile={q.profile()} level={r().requested_tier} others={open() ? q.onlyOn() : ""} cap={q.remoteCap()} answer={open() ? "" : answerWord(decision(), q.place())} />
                  <OnlyOn says={open() ? q.onlyOn() : ""} entry={q.entry()} on={proxy()} onChange={(on) => setProxy(on)} busy={false} cannot={q.cannot()} />
                  <Show
                    when={open()}
                    fallback={
                      <Show when={manage().length > 0}>
                        <button type="button" class="lk um-int-only-go" onClick={() => openIntegrations(...manage())}>
                          {t("settingsInline.accessRequestCard.open", { name: q.name() })}
                        </button>
                      </Show>
                    }
                  >
                    <Options
                      name={group}
                      legend={asks()}
                      choices={choices()}
                      recommended="grant_to_project"
                      picked={[pick()]}
                      onPick={([d]) => d && setPick(d as AccessDecision)}
                    />
                  </Show>
                </div>
              </section>
            </div>
            {/* The ask's answer bar, docked as any ask's (asks-focus.css, ask-view.css). */}
            <Show when={open()}>
              <div class="akb" role="group" aria-label={t("settingsInline.accessRequestCard.yourAnswer")}>
                <Show when={why()}>
                  <p class="ask-err" role="alert">
                    <Ic i="i-fault" class="ic s" />
                    <span>{why()}</span>
                  </p>
                </Show>
                <div class="acts akb-acts">
                  <button type="button" class="btn pri" data-hold="" data-answers="send" onClick={(e) => give(pick(), e)}>
                    {answerWord(pick(), q.place())}
                  </button>
                </div>
              </div>
            </Show>
          </article>
        )}
      </Show>
    </div>
  );
}
