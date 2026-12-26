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
//               profile's page in Settings
//
// The thread's card has no "Dismiss" beside "Deny" (Ruling 2): "Deny" is the way to say no, and leaving the card alone
// is the way to say nothing; folding it is its chevron's. Where the request comes from a thread on another machine or
// in a sandbox, for an integration whose owner turned "Other machines and sandboxes" off, the facts say so ("Other
// machines: Off, Mac Studio only"), and the switch beside them turns it on with the grant, in one write (`enable_proxy`).

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Btn, Toggle, toast } from "../../kit";
import { Ic, cap } from "../../ui";
import { ago } from "../../kit/say";
import { goBack, hashOf, openThread, phone, previousPlace, settingsAt } from "../../route";
import { backLabelFor, liveNames, placeLabel } from "../../shell/backLabel";
import { wideDetailBack } from "../../shell/wideBack";
import { useRow } from "../../sync";
import { useModel } from "../../model";
import { ProjectTag } from "../../asks/Provenance";
import { backToList, listPlace, openAsk } from "../../asks/openAsk";
import { sweepableTick } from "../../asks/inboxSweep";
import type { InboxSweep } from "../../asks/inboxSweep";
import { reqKey } from "../../asks/sweepApprove";
import { plainWords } from "../../shell/refusals";
import { connectionOf, hostBlocked, hostConnected, integrationRows, nodeCapabilities, profilesOf, resolveAccessRequest, revokeOnce, sandboxesIntegrations, setAccess, useAccessRequest, useCatalog, useMachines } from "./api";
import { levelWord, machineIn, namedEntry, offeredLevels, placeKey, policyFor, profileMachine, settingsPathOf } from "./catalog";
import { UNHEARD_HOST, entryLetsIn, hostsOf, othersCannot, othersGate } from "./Detail";
import type { ShutWhy } from "./Detail";
import { grantsOf, wholeOf } from "./AccessSheet";
import { openIntegrations } from "./launch";
import { runsWhere } from "./ThreadSuggestCard";
import type { AccessDecision, AccessPolicyRow, AccessRequestRow, Entry, Level, Machine, Place, ProfileRow } from "./types";
import "../../design/integrations.css";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

// ------------------------------------------------------------------ words, from the record

/** An access request's id (`irq_…`): its page in Inbox is drawn here, not by the ask's. */
export const isAccessRequestId = (id: string | null | undefined): boolean => str(id).startsWith("irq_");

/** The place a request is for, in words: its project's name, or Personal & Home. */
export function placeWord(place: Place | null | undefined, projects: readonly Row[]): string {
  if (!place || place.kind !== "project") return "Personal & Home";
  return str(projects.find((p) => str(p.id) === place.project)?.name) || "this project";
}

/** The title, made from the record: "Let Atlas use GitHub's Personal profile", or "Let Atlas use GitLab". */
export function requestTitle(place: string, integration: string, profile: string | null | undefined): string {
  return `Let ${place} use ${profile ? `${integration}'s ${profile} profile` : integration}`;
}

/** What each answer reads: the first always names the place. */
export function answerWord(d: AccessDecision | string | null | undefined, place: string): string {
  if (d === "grant_to_project") return `Grant to ${place}`;
  if (d === "allow_once") return "Allow once";
  if (d === "deny") return "Deny";
  return "";
}

/** The three answers, in order, the first the recommended one. */
export const DECISIONS: readonly AccessDecision[] = ["grant_to_project", "allow_once", "deny"];

/** What an answer does, said under it in Inbox (the thread's card has no room: its labels carry it). */
export function answerSays(d: AccessDecision, place: string, level: Level | undefined, who: string): string {
  if (d === "grant_to_project") return `Every thread in ${place} can ${level === "read_only" ? "read with it" : "use it"} from now on.`;
  if (d === "allow_once") return "This thread only.";
  return `${who} carries on without it.`;
}

/** The profile fact: "Personal, okafor-at-home", or "Every profile" for the whole integration. */
export function profileSays(p: Pick<ProfileRow, "name" | "account_label"> | null | undefined): string {
  return p ? [p.name, p.account_label].filter(Boolean).join(", ") : "Every profile";
}

/**
 * Ruling 36: the "Other machines" fact where its owner turned other machines off and the asking thread runs elsewhere:
 * "Off, Mac Studio only", or "Off" where its machine is not listed (gone, or not come yet).
 */
export function onlyOnSays(machine: string): string {
  return machine ? `Off, ${machine} only` : "Off";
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
    return { name: m?.name ?? (gone ? machineIn(machines, id) : UNHEARD_HOST), why: gone ? ("gone" as const) : why(id, m) };
  });
  return othersCannot(e, blocked, hosts.flatMap((id) => machines.find((m) => m.id === id)?.name ?? []));
}

/** The switch's hint (m5): what turning it on reaches, beyond the thread that asked. */
export const enableHint = (name: string): string => `Turns ${name} on for every thread with access, not only this one`;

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

/** The open requests an Inbox lists: every one in Home's Inbox (`where` null), a project's own in that project's. */
export function inboxRequests(rows: readonly AccessRequestRow[], where: string | null): AccessRequestRow[] {
  const pid = (r: AccessRequestRow) => (r.place?.kind === "project" ? r.place.project : "");
  return rows.filter((r) => isOpen(r) && (!where || pid(r) === where));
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
  const name = () => entry()?.name ?? "An integration";
  const profile = createMemo((): ProfileRow | undefined => {
    const r = row();
    if (!r?.profile || r.all_profiles) return undefined;
    return profilesOf(rows.profiles(), r.integration_id).find((p) => p.id === r.profile);
  });
  const place = () => placeWord(row()?.place, m.projects());
  const title = () => requestTitle(place(), name(), profile()?.name);
  const who = () => cap(str(role()?.name)) || "The agent";
  const conn = () => connectionOf(rows.connections(), str(entry()?.id));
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
  return { row, thread, entry, name, profile, profiles, policy, policyKnown, place, title, who, onlyOn, remoteCap, cannot, projectId: () => (row()?.place?.kind === "project" ? (row()!.place as { project: string }).project : "") };
}

type Request = ReturnType<typeof useRequest>;
/** What a request's toast says of it. */
type Told = { [K in "row" | "entry" | "name" | "profile" | "profiles" | "place" | "projectId"]: () => ReturnType<Request[K]> };

/** Said when an answer is refused with no reason a member can read. */
const SEND_FAILED = "Pill couldn't send your answer. Try again.";

/** Said when an Undo is refused: the answer stands. */
const UNDO_FAILED = "Pill couldn't undo that. Try again.";

/** Writes a place's access to an integration as it was (`was`) before a grant. */
function putBack(r: AccessRequestRow, e: Entry | undefined, was: AccessPolicyRow | undefined, profiles: readonly ProfileRow[]) {
  const offered = e ? offeredLevels(e) : [];
  return setAccess({ place: r.place, integration_id: r.integration_id, ...wholeOf(was, offered), profiles: grantsOf(was, offered, profiles) });
}

/**
 * An answer given in Inbox, said in a toast (the row leaves the list; the page moves on): what was given and where,
 * Manage to its page in Settings, the thread that asked, and Undo where the record can take it back. A grant is taken
 * back by writing the place's access as it was before (`was`); Allow once by revoking its grant. A Deny has no way back:
 * the request stays answered.
 */
function answeredToast(q: Told, d: AccessDecision, was: AccessPolicyRow | undefined, known: boolean): void {
  const r = q.row();
  const e = q.entry();
  if (!r) return;
  const thread = str(r.thread);
  const project = q.projectId() || null;
  const p = q.profile();
  const path = settingsPathOf(e, p);
  // Read now: an Inbox row is gone once answered, and its reads with it.
  const profiles = q.profiles();
  const failed = (a: { ok: boolean }) => void (a.ok || toast({ text: UNDO_FAILED, tone: "fault" }));
  if (d === "deny") {
    toast({ text: `${q.name()} access denied`, actions: thread ? [{ label: "Open thread", phoneLabel: "Thread", run: () => openThread(thread, project, { under: null }) }] : [] });
    return;
  }
  const undo =
    d === "grant_to_project"
      ? async () => failed(await putBack(r, e, was, profiles))
      : async () => {
          // The grant Allow once made is on the request's row once the answer is in.
          const grant = str(q.row()?.grant);
          failed(grant ? await revokeOnce(grant) : { ok: false });
        };
  toast({
    text: d === "allow_once" ? `${q.name()} allowed once` : `${q.name()} granted to ${q.place()}`,
    subtitle: d === "allow_once" ? "This thread only" : levelWord(r.requested_tier) || undefined,
    actions: [
      ...(path.length ? [{ label: "Manage", primary: true, run: () => openIntegrations(...path) }] : []),
      ...(thread ? [{ label: "Thread", quiet: true, run: () => openThread(thread, project, { under: null }) }] : []),
      // A grant's Undo writes back the access read before it: only when that read had come, never an empty guess
      // that would wipe the place's other grants (M7). Allow once's Undo revokes its own grant, whatever was read.
      ...(d === "allow_once" || known ? [{ label: "Undo", undo: true, run: undo }] : []),
    ],
  });
}

/**
 * Answers a request: one press, the hub's answer awaited. A refusal is said in plain words where it was given.
 * `proxy`: other machines are turned on with a grant or Allow once (the owner's switch beside the answers).
 */
function useAnswer(id: () => string, onDone?: (d: AccessDecision) => void, proxy: () => boolean = () => false) {
  const [busy, setBusy] = createSignal<AccessDecision | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [given, setGiven] = createSignal<AccessDecision | null>(null, { ownedWrite: true });
  const answer = async (d: AccessDecision) => {
    if (busy()) return;
    setBusy(d);
    setWhy("");
    const a = await resolveAccessRequest(id(), d, { enable_proxy: enablesProxy(d, proxy()) });
    setBusy(null);
    if (!a.ok) return void setWhy(plainWords(a.reason, SEND_FAILED) || SEND_FAILED);
    setGiven(d);
    onDone?.(d);
  };
  return { busy, why, given, answer };
}

/** After an answer that gives access, a row to where it now shows in Settings, with the level given. */
function Made(props: { entry: Entry | undefined; profile: ProfileRow | undefined; decision: AccessDecision | null | undefined; level: Level | undefined }): JSX.Element {
  const r = createMemo(() => {
    const e = props.entry;
    if (!e || (props.decision !== "grant_to_project" && props.decision !== "allow_once")) return null;
    const p = props.profile;
    const path = settingsPathOf(e, p);
    if (!path.length) return null;
    return {
      name: p?.account_label ? `${e.name} as ${p.account_label}` : p ? `${e.name} as ${p.name}` : e.name,
      side: props.decision === "allow_once" ? "This thread only" : levelWord(props.level),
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
 * to a level). The title names the place.
 */
function Asked(props: { name: string; profile: ProfileRow | undefined; level: Level | undefined; others?: string; cap?: string }): JSX.Element {
  return (
    <dl class="u-facts um-int-asked">
      <div>
        <dt>Integration</dt>
        <dd>{props.name}</dd>
      </div>
      <div>
        <dt>Profile</dt>
        <dd>{profileSays(props.profile)}</dd>
      </div>
      <Show when={levelWord(props.level)}>
        {(w) => (
          <div>
            <dt>Level</dt>
            <dd>{w()}</dd>
          </div>
        )}
      </Show>
      <Show when={props.others}>
        {(o) => (
          <div>
            <dt>Other machines</dt>
            <dd>{o()}</dd>
          </div>
        )}
      </Show>
      {/* Never more than a call from elsewhere gets: its manifest's cap, for every request from elsewhere (P2-4). */}
      <Show when={props.cap}>
        {(c) => (
          <div>
            <dt>Remote cap</dt>
            <dd>{c()}</dd>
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
          <Toggle class="um-int-only-on" label="Other machines and sandboxes" hint={enableHint(props.entry?.name ?? "it")} checked={props.on} disabled={props.busy} onChange={props.onChange} />
        </Show>
        <Show when={settingsPathOf(props.entry).length ? props.entry : undefined}>
          {(e) => (
            <button type="button" class="lk um-int-only-go" onClick={() => openIntegrations(e().id)}>
              Open {e().name}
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
    () => props.id,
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
              <span class="u-sr">Question for you: </span>
              Asked you: {q.title()}
            </span>
            <Show when={!open()}>
              <span class="ue-card-s">Answered</span>
            </Show>
            <Ic i="i-chev" class="ic s ue-chev" />
          </summary>
          <div class="ue-card-b">
            <p class="ue-card-meta">Question for you</p>
            <Show when={str(r().reason).trim()}>
              {(t) => (
                <div class="ue-qa-t">
                  <p>{t()}</p>
                </div>
              )}
            </Show>
            <Asked name={q.name()} profile={q.profile()} level={r().requested_tier} others={open() ? q.onlyOn() : ""} cap={q.remoteCap()} />
            <Show when={open()}>
              <OnlyOn says={q.onlyOn()} entry={q.entry()} on={proxy()} onChange={(on) => setProxy(on)} busy={!!a.busy()} cannot={q.cannot()} />
            </Show>
            <Show when={!open() && decision()}>
              <div class="ue-qa">
                <span class="ue-k">You answered</span>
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

/** What granting from a list reads: the catalog, the integrations' rows and the projects, as the Inbox holds them. */
export interface GrantContext {
  catalog: () => readonly Entry[];
  rows: Pick<ReturnType<typeof integrationRows>, "policies" | "policiesLoaded" | "profiles" | "profilesLoaded">;
  projects: () => readonly Row[];
}

/** A request as its toast says it, read now: its row and its reads are gone once it is answered. */
function toldOf(r: AccessRequestRow, ctx: GrantContext): Told {
  const entry = namedEntry(ctx.catalog(), r.integration_id);
  const profiles = profilesOf(ctx.rows.profiles(), r.integration_id);
  const profile = r.profile && !r.all_profiles ? profiles.find((p) => p.id === r.profile) : undefined;
  const place = placeWord(r.place, ctx.projects());
  return { row: () => r, entry: () => entry, name: () => entry?.name ?? "An integration", profile: () => profile, profiles: () => profiles, place: () => place, projectId: () => (r.place?.kind === "project" ? r.place.project : "") };
}

/** The writes to one place's access to one integration, each after the last: two at once could each undo the other's. */
const lanes = new Map<string, Promise<unknown>>();
function inLane<T>(key: string, run: () => Promise<T>): Promise<T> {
  const mine = (lanes.get(key) ?? Promise.resolve()).then(run);
  lanes.set(key, mine);
  const clear = () => void (lanes.get(key) === mine && lanes.delete(key));
  mine.then(clear, clear);
  return mine;
}

/** What was granted, by name: "Resend, GitLab, GitHub"; past three, the first two and how many more. */
export function grantedNames(names: readonly string[]): string {
  const each = [...new Set(names)];
  return each.length <= 3 ? each.join(", ") : `${each.slice(0, 2).join(", ")} +${each.length - 2}`;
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
  const todo = requests.filter((r) => isOpen(r) && !answeringRequests().has(r.id));
  if (!todo.length) return;
  setAnsweringRequests((was) => new Set([...was, ...todo.map((r) => r.id)]));
  const byLane = new Map<string, Told[]>();
  for (const r of todo) {
    const key = `${placeKey(r.place)}/${r.integration_id}`;
    byLane.set(key, [...(byLane.get(key) ?? []), toldOf(r, ctx)]);
  }
  const done = await Promise.all(
    [...byLane].map(([key, asked]) =>
      inLane(key, async () => {
        const first = asked[0]!.row()!;
        const was = policyFor(ctx.rows.policies(), first.place, first.integration_id);
        const known = ctx.rows.policiesLoaded() && ctx.rows.profilesLoaded();
        const granted: Told[] = [];
        const refused: Array<{ id: string; why: string }> = [];
        for (const q of asked) {
          const a = await resolveAccessRequest(q.row()!.id, "grant_to_project");
          if (a.ok) granted.push(q);
          else refused.push({ id: q.row()!.id, why: plainWords(a.reason, SEND_FAILED) || SEND_FAILED });
        }
        return { key, was, known, granted, refused };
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
  if (refused.length) toast({ text: refused.length === 1 ? refused[0]!.why : `${refused.length} access requests not granted`, subtitle: refused.length === 1 ? undefined : refused[0]!.why, tone: "fault" });
  const one = granted.length === 1 ? granted[0]! : null;
  if (one && !withAsks && !refused.length) answeredToast(one, "grant_to_project", took[0]!.was, took[0]!.known);
  else if (granted.length) {
    // Home's Inbox holds every project's: each row says where, once they are not all in one place.
    const places = new Set(granted.map((q) => placeKey(q.row()!.place))).size > 1;
    const undo = async () => {
      const back = await Promise.all(took.map((l) => inLane(l.key, () => putBack(l.granted[0]!.row()!, l.granted[0]!.entry(), l.was, l.granted[0]!.profiles()))));
      if (back.some((a) => !a.ok)) toast({ text: UNDO_FAILED, tone: "fault" });
    };
    toast({
      text: one ? `${one.name()} granted to ${one.place()}` : `Granted ${granted.length} access requests`,
      subtitle: one ? levelWord(one.row()!.requested_tier) || undefined : grantedNames(granted.map((q) => q.name())),
      details: {
        items: granted.map((q) => {
          const r = q.row()!;
          const thread = str(r.thread);
          return {
            label: [q.name(), levelWord(r.requested_tier), places && q.place()].filter(Boolean).join(", "),
            actions: thread ? [{ label: "Thread", run: () => openThread(thread, q.projectId() || null, { under: null }) }] : [],
          };
        }),
      },
      // As one grant's: only when what each place had was read (M7).
      actions: took.every((l) => l.known) ? [{ label: "Undo", undo: true, run: undo }] : [],
    });
  }
}

/** One open request as an Inbox row: its title, the one-press answer its tick gives, who asked, when. */
function RequestRow(props: { request: AccessRequestRow; showProject: boolean; swept: boolean; onTickDown: (e: PointerEvent) => void; onTick: (e: MouseEvent) => void }): JSX.Element {
  const q = useRequest(() => props.request.id);
  const from = () => [q.who(), str(q.thread()?.title) ? `in ${str(q.thread()?.title)}` : ""].filter(Boolean).join(", ");
  return (
    <li class={{ akr: true, "um-int-rq": true, tk: true, swept: props.swept }} data-request-id={props.request.id}>
      <button type="button" class="ar akr" onClick={() => openAsk(props.request.id)}>
        <span class="akr-pi" aria-hidden="true">
          <Show when={props.showProject}>
            <Ic i="i-plug" class="ic s" />
          </Show>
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
                <span class="akr-c">, </span>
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
        aria-label={`${answerWord("grant_to_project", q.place())}: ${q.title()}`}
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
export function AccessRequestGroup(props: { where: string | null; showProject: boolean; sweep: InboxSweep }): JSX.Element {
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
              Access requests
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
 * The request's page in Inbox (`#/needs/<request>`): the ask's own page, with a choice of three answers, each saying
 * what it does under it. The recommended one is picked from the start, so the primary reads "Grant to <place>".
 */
export function AccessRequestPage(props: { id: string }): JSX.Element {
  const q = useRequest(() => props.id);
  const [pick, setPick] = createSignal<AccessDecision>("grant_to_project");
  const [proxy, setProxy] = createSignal(false, { ownedWrite: true });
  let was: AccessPolicyRow | undefined;
  let known = false;
  const a = useAnswer(
    () => props.id,
    (d) => answeredToast(q, d, was, known),
    () => !!q.onlyOn() && !q.cannot() && proxy(),
  );
  const give = (d: AccessDecision) => {
    was = q.policy();
    known = q.policyKnown();
    return a.answer(d);
  };
  const open = () => !!q.row() && isOpen(q.row()!) && !a.given();
  const decision = () => q.row()?.decision ?? a.given();
  const group = `irq-${props.id}`;
  /** Where Back lands: the screen the request was opened from (its thread's card, a search), else its Inbox. */
  const backTo = () => previousPlace() ?? listPlace();
  /** Back to where it was opened from; to the list (its row taking the keyboard) when that is the Inbox or nothing. */
  const back = () => {
    const prev = previousPlace();
    if (prev && hashOf(prev) !== hashOf(listPlace())) return void goBack(listPlace());
    backToList();
  };
  const backName = () => backLabelFor(backTo(), liveNames);
  // Not found only once the row has had time to come: never said while it is on its way.
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  const timer = setTimeout(() => setLate(true), 1500);
  onCleanup(() => clearTimeout(timer));
  /** Open thread, in the title's row as every ask's (`AskView.tsx`). */
  const actions = () => (
    <Show when={str(q.row()?.thread)}>
      {(t) => (
        <span class="akv-acts" role="group" aria-label="This ask">
          <button type="button" class="btn ask-src" aria-label="Open thread" title="Open thread" onClick={() => openThread(t(), q.projectId() || null)}>
            <Ic i="i-open" class="ic s" />
            <span class="akv-al">Open thread</span>
          </button>
        </span>
      )}
    </Show>
  );
  return (
    <div class="main nar akv um-int-rqp" data-ask={props.id} data-state={q.row() ? (open() ? "open" : "answered") : undefined}>
      <Show
        when={phone()}
        fallback={
          // Beside the sidebar's own Back (`.sh-back`) on a desktop or an iPad, none of its own (#38479).
          <Show when={wideDetailBack()}>
            <nav class="akv-nav" aria-label="Back">
              <button type="button" class="lk akv-bk" aria-label={backName()} title={backName()} onClick={back}>
                <Ic i="i-back" class="ic s" />
                <span class="akv-bkw">{placeLabel(backTo(), liveNames)}</span>
              </button>
            </nav>
          </Show>
        }
      >
        <header class="pgh">
          <button type="button" class="ib akv-bk" aria-label={backName()} title={backName()} onClick={back}>
            <Ic i="i-back" />
          </button>
          <h1 class="tt who one akv-t" tabindex="-1" title={q.row() ? q.title() : undefined}>
            <bdi>{q.row() ? q.title() : "Ask"}</bdi>
          </h1>
          {actions()}
        </header>
      </Show>
      <Show
        when={q.row()}
        fallback={
          <div class="akv-nf" hidden={!late()}>
            <p class="nil">Ask not found</p>
            <button type="button" class="btn" onClick={back}>
              {backName()}
            </button>
          </div>
        }
      >
        {(r) => (
          <article class="akv-a" aria-labelledby={`${group}-t`}>
            <header class="akv-h">
              <Show when={!phone()}>
                <div class="akv-tr">
                  <h1 class="tt akv-t" id={`${group}-t`} tabindex="-1" title={q.title()}>
                    <bdi>{q.title()}</bdi>
                  </h1>
                  {actions()}
                </div>
              </Show>
              <div class="akv-m">
                <ProjectTag project={q.projectId() || null} />
                <span class="q akv-from">{[q.who(), str(q.thread()?.title) ? `in ${str(q.thread()?.title)}` : ""].filter(Boolean).join(", ")}</span>
              </div>
            </header>
            <div class="akv-b">
              <Show when={str(r().reason).trim()}>
                {(t) => (
                  <section class="um-int-why" aria-labelledby={`${group}-why`}>
                    <h2 class="akq-h" id={`${group}-why`}>
                      Why
                    </h2>
                    <p>{t()}</p>
                  </section>
                )}
              </Show>
              <section class="akv-pt akq um-int-q" aria-labelledby={`${group}-q`}>
                <h2 class="akq-h" id={`${group}-q`}>
                  Give {q.place()} this access?
                </h2>
                <Asked name={q.name()} profile={q.profile()} level={r().requested_tier} others={open() ? q.onlyOn() : ""} cap={q.remoteCap()} />
                <OnlyOn says={open() ? q.onlyOn() : ""} entry={q.entry()} on={proxy()} onChange={(on) => setProxy(on)} busy={!!a.busy()} cannot={q.cannot()} />
                <Show
                  when={open()}
                  fallback={
                    <>
                      <div class="ue-qa">
                        <span class="ue-k">You answered</span>
                        <div class="ue-qa-t">
                          <p>{answerWord(decision(), q.place())}</p>
                        </div>
                      </div>
                      <Made entry={q.entry()} profile={q.profile()} decision={decision()} level={r().requested_tier} />
                    </>
                  }
                >
                  <div class="um-int-picks" role="radiogroup" aria-labelledby={`${group}-q`}>
                    <For each={DECISIONS}>
                      {(d) => (
                        <label class="um-int-pick" data-picked={pick() === d ? "" : undefined}>
                          <input type="radio" name={group} value={d} checked={pick() === d} onChange={() => setPick(d)} />
                          <span class="um-int-pick-t">
                            <span class="um-int-pick-n">
                              {answerWord(d, q.place())}
                              <Show when={d === "grant_to_project"}>
                                <span class="q"> Recommended</span>
                              </Show>
                            </span>
                            <span class="um-int-pick-s">{answerSays(d, q.place(), r().requested_tier, q.who())}</span>
                          </span>
                        </label>
                      )}
                    </For>
                  </div>
                  <div class="ue-acts">
                    <Btn kind="pri" disabled={!!a.busy()} aria-busy={a.busy() ? "true" : undefined} onClick={() => void give(pick())}>
                      {answerWord(pick(), q.place())}
                    </Btn>
                  </div>
                  <Show when={a.why()}>
                    <p class="ask-err" role="alert">
                      <Ic i="i-fault" class="ic s" />
                      <span>{a.why()}</span>
                    </p>
                  </Show>
                </Show>
              </section>
            </div>
          </article>
        )}
      </Show>
    </div>
  );
}
