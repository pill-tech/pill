// Settings, Places, Cloud sandboxes (UNIFIED_SPEC 7.12, Cloud sandboxes; section 9, Settings 14 and Delta 6): the
// providers that run work, in order, and the jobs they run at once, as addressed pages under
// `#/settings/places/sandboxes`: the list, `add` (each built-in provider by its slug, `boat` or `modal`; `attach` and
// what the attach form opens), `<provider>` and `<provider>/<sandbox>`. A provider shows only the fields it declares,
// and its lists are read from the hub a page at a time (`sandboxes.list`), so a pool of thousands pages as one of ten. Main's job controls (board #5651) keep their
// shipped words: "Max at once", "Max jobs at once", "Overflow", "Wait, seconds", "Daily minutes", "Monthly minutes".
//
// Pages are drawn on the ledger's parts (`LPage`, `LSection`, `LRow`... U5-A's): `SettingsAt` draws each page's name and
// Back from `sandboxesTitle`. A write from a row is sent at once and, refused, puts the row back to what is saved and
// says so in a toast; nothing here keeps a value the hub did not.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { isEverywhere, reachOf } from "@pill/sync";
import { useModel } from "../model";
import { link, read, send, the, useRows, useRowsLoaded } from "../sync";
import { go as goApp } from "../route";
import { terminalOffered } from "../terminal/offered";
import { awayWords, sandboxTerminal } from "../terminal/sandboxes";
import { nameSandboxes } from "../terminal/sessions";
import { sandboxRunsThreads } from "../thread/execLocation";
import { RUNS_FAIL } from "./placesWords";
import { isInternalName, sandboxDisplayName } from "./sandboxNames";
import { Select } from "../Select";
import { Ic, cap as roleCap, str } from "../ui";
import { ago } from "../kit/say";
import { dayClock } from "../times";
import { toast } from "../kit/Toast";
import { Chip } from "../kit/Button";
import { Toggle as KitToggle } from "../kit/Field";
import { Sheet as KitSheet } from "../kit/Sheet";
import { HeldCount, LChoice, LSwitch, LText, uid, useAct } from "./Form";
import type { Wrote } from "./Form";
import { newSandboxPlugin } from "./briefs";
import { BuildWithAgent } from "./Places";
import { LDanger, LEmpty, LPage, LRow, LRows, LSection, LTable, OutLink } from "./DetailParts";
import type { LMoreProps, LTableRow } from "./DetailParts";
import { Confirm, Pager } from "./Overlay";
import { phone } from "../kit/frame";
import type { Stops } from "./Overlay";
import { leaveSettings, shared } from "./areaPage";
import type { AreaProps, GoTo } from "./areaPage";
import { AttachPlugin, Said, hubWords } from "./AttachPlugin";
import { capabilityChips } from "./sandboxBadges";
import { LReachSection } from "./LReach";
import { useReachRows, usedByWords } from "./Reach";
import { ThreadName } from "./ThreadLink";
import { hasFeature } from "../features";
import { setEverywhere } from "../queue/scope";
import { go as goTo } from "../route";
import { CapacitySection } from "./SandboxCapacity";
import { holdOrder, useHeldOrder, useRowOrder } from "./SandboxOrder";
import { capOf, capacityParts } from "./sandboxCaps";
import type { Caps } from "./sandboxCaps";
import { ManagedPage, ManagedRows, hasManaged, managedIndex, managedTitle } from "./AgentManagedSandboxes";
import "../design/r5b-ops.css";
import { saveFileData } from "../files/download";
import spec from "../../../../docs/pill-sandbox-plugin-spec.md?raw";
import { notFound } from "./shared";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { colon, factComma, nameComma, sentences } from "./commas";

export const SPEC_FILE = "pill-sandbox-plugin-spec.md";
const PER = 10;
/** The most items the hub reads of a list (its `LIST_MOST`). */
const LIST_MOST = 5000;

type Fields = Record<string, boolean>;
const fieldsOf = (p: Row) => ((p.fields ?? {}) as Fields) || {};
export const providersOf = (ws: Row | undefined) => ((ws?.sandbox_providers as Row[] | undefined) ?? []).filter(Boolean);

/** Up time as the boards write it: `42 m`, `3 h 5 m`. */
const up = (s: number) => {
  const m = Math.max(0, Math.round(s / 60));
  return m >= 60 ? t("settings.sandboxes.hM", { m: Math.floor(m / 60), m2: m % 60 }) : t("settings.sandboxes.m", { m });
};

/** A finite number a plugin gave, else nothing: `null`, words and blanks are never drawn as 0. */
const num = (v: unknown) => {
  const n = typeof v === "number" || (typeof v === "string" && v.trim() !== "") ? Number(v) : NaN;
  return Number.isFinite(n) ? n : undefined;
};
/** A capacity: whole when it is, else to one place. */
const cap = (n: number) => (Number.isInteger(n) ? String(n) : n.toFixed(1));
/** CPU: live use as a percentage when the provider measures it, else the vCPUs the sandbox was given. */
const cpuCell = (s: Row) => {
  const cpu = num(s.cpu);
  const vcpu = num(s.vcpu);
  return cpu !== undefined ? `${Math.round(cpu)}%` : vcpu !== undefined ? `${cap(vcpu)} vCPU` : "";
};
/** RAM: used of total when measured, else the total it was given. */
const ramCell = (s: Row) => {
  const used = num(s.ram_gb);
  const total = num(s.mem_gb);
  return used !== undefined ? `${used.toFixed(1)}${total === undefined ? "" : ` / ${cap(total)}`} GB` : total !== undefined ? `${cap(total)} GB` : "";
};

/** How a sandbox stands, in the words its badge says. */
export const STATE_WORDS: Record<string, string> = { get running() { return t("settingsInline.projectPage.running"); }, get sleeping() { return t("settings.sandboxes.sleeping"); }, get starting() { return t("settings.sandboxes.starting"); } };
/** What a sandbox runs, in words: a thread's own, or a job's. */
export const KIND_WORDS: Record<string, string> = { get thread() { return t("settingsInline.sandboxes.thread"); }, get job() { return t("settings.sandboxes.job"); } };

/** A count the hub sent (a provider's running jobs or threads, a list's running sandboxes): never negative, never NaN. */
const runningOf = (running: unknown): number => Math.max(0, Number(running ?? 0) || 0);

/**
 * The head of a provider's Active list: how many of its sandboxes run, as the provider lists them; those being made or
 * woken here that it does not list yet (`starting`), which Capacity counts already; then those that are neither a
 * thread's nor a job's (made at the provider some other way), which its row, counting threads and jobs, leaves out. So
 * "5 running" over a row's "3 threads and 1 job running" says where the fifth is. Only what there is.
 */
export function activeNote(running: number, other: number, starting = 0): string[] {
  const n = runningOf(running);
  const o = Math.min(runningOf(other), n);
  const s = runningOf(starting);
  return [...(n > 0 ? [t("settings.sandboxes.running", { n })] : []), ...(s > 0 ? [t("settings.sandboxes.starting2", { s })] : []), ...(o > 0 ? [t("settings.sandboxes.outsidePill", { o })] : [])];
}

/**
 * How many of a provider's sandboxes Pill counts as live (`live`: awake or being made) that its list (`running`, of
 * them `other` not Pill's) does not have yet. None before the list is read (`running` null), nor where it was cut.
 */
export function startingOf(live: unknown, running: number | null, other: number, capped = false): number {
  if (running === null || capped) return 0;
  return Math.max(0, runningOf(live) - Math.max(0, runningOf(running) - runningOf(other)));
}

/** How long ago, as the kit says it: "Just now", "5 min ago", and the date from a week on; nothing for no time. */
export const agoWords = (at: unknown, now?: number): string => {
  const one = num(at);
  if (one === undefined || one <= 0) return "";
  return ago(one, now);
};

export { isInternalName, sandboxDisplayName };

/** A write sent to the hub, answered as the ledger's rows take it: `true`, else the refusal's words. */
export async function wrote(name: string, args: Row, fallback: string): Promise<Wrote> {
  try {
    const a = await send(name, args).answer;
    return a.ok ? true : hubWords((a as { reason?: unknown }).reason, fallback) || fallback;
  } catch {
    return t("settingsInline.settings.couldntReachHubTryAgain");
  }
}

/**
 * Rows for a table that are the same objects while what they say is the same: a read every 15 seconds that changes
 * nothing keeps every row, and the focus on its button, where it is.
 */
export function stableRows() {
  const kept = new Map<string, { sig: string; row: LTableRow }>();
  return (rows: LTableRow[]): LTableRow[] =>
    rows.map((r) => {
      const sig = JSON.stringify([r.cells, r.line, r.value, r.fault, r.more ? [r.more.items, !!r.more.disabled] : null]);
      const was = kept.get(r.key);
      if (was && was.sig === sig) return was.row;
      kept.set(r.key, { sig, row: r });
      return r;
    });
}

/** The words of the sandboxes whose link is away (`awayWords`), on a hub that offers the Terminal; elsewhere nothing is asked. */
const readAway = (items: Row[]): Promise<Map<string, string>> => (terminalOffered() ? awayWords(items, the()) : Promise.resolve(new Map()));

/** How a sandbox stands for a terminal where the Terminal is offered: its link to open one by, or a word; null, neither. */
const terminalOf = (s: Row, away: ReadonlyMap<string, string>) => (terminalOffered() ? sandboxTerminal(s, away) : null);

/** A new terminal in a sandbox, by its link's own id; its tab and its Opening say the name it is read by here. */
function openTerminal(node: string, name: string): void {
  nameSandboxes({ [node]: name });
  leaveSettings();
  goApp({ project: null, screen: { kind: "terminal", node } });
}

/** One list of a provider's (its active sandboxes, or its warm bases): searched, filtered and paged on the hub. */
function SandboxList(props: {
  provider: Row;
  list: "live" | "warm";
  /** How many are being made here and not listed yet: with none listed, neither a search nor "none" is drawn. */
  starting?: number;
  onOpen?: (s: Row, label: string) => void;
  /** How many of the whole list run, how many of those are not Pill's, and whether the list was cut (`capped`). */
  onRunning?: (n: number, other: number, capped: boolean) => void;
}): JSX.Element {
  const m = useModel();
  const p = () => props.provider;
  const F = () => fieldsOf(p());
  // What is typed, and the search it becomes once typing pauses.
  const [typed, setTyped] = createSignal("");
  const [q, setQ] = createSignal("");
  const [project, setProject] = createSignal("");
  const [page, setPage] = createSignal(1, { ownedWrite: true });
  const [got, setGot] = createSignal<Row | null>(null, { ownedWrite: true });
  const [readWhy, setReadWhy] = createSignal("", { ownedWrite: true });
  let n = 0;
  let typing: ReturnType<typeof setTimeout> | undefined;
  const search = (v: string) => {
    setTyped(v);
    clearTimeout(typing);
    typing = setTimeout(() => (setQ(v.trim()), setPage(1)), 250);
  };
  const load = async () => {
    await null;
    // A later read wins: one that comes back after it never writes over what it said.
    const mine = ++n;
    try {
      const a = await read<Row>("sandboxes.list", { provider: str(p().id), list: props.list, page: page(), per_page: PER, ...(q() ? { q: q() } : {}), ...(project() ? { project: project() } : {}) });
      if (mine !== n) return;
      setGot(a);
      setReadWhy("");
      for (const s of (a.items as Row[] | undefined) ?? []) if (str(s.id)) seenSandbox(str(p().id), s, sandboxDisplayName(s, ""));
      // How many of the whole list run (the hub's count, not this page's), and of those how many are neither a thread's
      // nor a job's (`running_other`; none from an older hub): what the section's head says.
      if (props.list === "live" && typeof a.running === "number" && !q() && !project()) props.onRunning?.(a.running, runningOf(a.running_other), a.capped === true);
      // The hub keeps the page within the list: a list that shrank moves the pager back with it.
      const at = Number(a.page ?? page());
      if (at !== page()) setPage(at);
    } catch {
      if (mine === n) setReadWhy(t("settings.sandboxes.couldntLoadListTriesAgain"));
    }
  };
  // Read again when the page, the search or the count changes; never for a change elsewhere on the workspace row.
  createEffect(
    () => `${page()}\u0001${q()}\u0001${project()}\u0001${String(p().count ?? "")}`,
    () => void load(),
  );
  // While it is open the list is read again now and then: sandboxes come and go.
  onSettled(() => {
    const t = setInterval(() => void load(), 15_000);
    return () => (clearInterval(t), clearTimeout(typing), n++);
  });
  const items = () => ((got()?.items as Row[] | undefined) ?? []);
  const total = () => Number(got()?.total ?? 0);
  const projects = () => ((got()?.projects as string[] | undefined) ?? []).filter(Boolean);
  const projectName = (id: string) => str(m.projects().find((x) => x.id === id)?.name) || t("settingsInline.sandboxes.project");
  const threads = () => F().owning_thread || items().some((s) => s.kind === "thread");
  const filters = () => props.list === "live" && threads() && projects().length > 1;
  const label = (s: Row, i: number) => sandboxDisplayName(s, t("settings.sandboxes.sandbox", { page: (page() - 1) * PER + i + 1 }));
  const stable = stableRows();
  // A live sandbox's Wake and Stop from its row on the phone, behind a quiet More (#19458), as its page has them: a
  // Stop that costs something asks first (`stopAsks`), and the list is read again once the hub has answered.
  const resumes = () => providerResumes(p());
  const [stopping, setStopping] = createSignal<{ s: Row; name: string } | null>(null);
  const [rowBusy, setRowBusy] = createSignal(false, { ownedWrite: true });
  // The Confirm stays open, busy, until the hub answers; a list closed meanwhile writes nothing.
  let alive = true;
  onCleanup(() => void (alive = false));
  const rowAct = async (s: Row, name: string, what: "wake" | "stop") => {
    setRowBusy(true);
    const a = await send(what === "wake" ? "sandbox.wake" : "sandbox.stop", { provider: str(p().id), sandbox: str(s.id) }).answer.catch(() => null);
    if (!alive) return;
    setRowBusy(false);
    setStopping(null);
    if (!a?.ok) return void toast(hubWords((a as { reason?: unknown } | null)?.reason, what === "wake" ? t("settings.sandboxes.notWoken") : t("settings.places.notStopped")));
    if (what === "stop") toast(t("settings.sandboxes.stopped", { name }));
    void load();
  };
  const moreOf = (s: Row, name: string): LMoreProps | undefined => {
    if (props.list !== "live" || !phone()) return undefined;
    const state = str(s.state);
    // Only one a terminal opens in now; why another's does not is said on its page.
    const node = terminalOf(s, new Map())?.node;
    const items = [
      // Its value is the link itself: a row whose link changed is another row to `stable`, never an old press.
      ...(node ? [{ value: `terminal:${node}`, label: t("settings.sandboxes.openTerminal") }] : []),
      ...(s.can_wake === true && state === "sleeping" ? [{ value: "wake", label: t("settings.sandboxes.wake") }] : []),
      // Its value says when it erases, as the link's does: a later read that says so is another row, its press never the old one.
      ...(F().stop_action && state !== "sleeping" ? [{ value: stopErases(s) ? "stop:erases" : "stop", label: t("settingsInline.projectPage.stop2"), danger: true }] : []),
    ];
    if (!items.length) return undefined;
    return {
      label: t("settings.sandboxes.more", { name }),
      items,
      disabled: rowBusy(),
      onSelect: (v) => {
        if (v.startsWith("terminal:")) return openTerminal(v.slice("terminal:".length), name);
        if (v === "wake") return void rowAct(s, name, "wake");
        if (stopAsks(s, resumes())) return void setStopping({ s, name });
        void rowAct(s, name, "stop");
      },
    };
  };
  // The live list (7.12): what each is, by name, what it runs and how it stands, and its size where the provider
  // gives one. Its project, image, age and last use are on its own page, a press away.
  const liveCols = () => [{ name: t("settingsInline.devices.name") }, { name: t("settings.settings.type") }, { name: t("settings.updates.state") }, ...(F().resources ? [{ name: "CPU", num: true }, { name: "RAM", num: true }] : [])];
  const liveRows = createMemo(() =>
    stable(
      items().map((s, i) => {
        const name = label(s, i);
        const kind = KIND_WORDS[str(s.kind)] ?? "";
        const state = STATE_WORDS[str(s.state)] ?? "";
        const size = F().resources ? [cpuCell(s), ramCell(s)] : [];
        return {
          key: str(s.id),
          // A provider's sandbox that says nothing of what it runs: neither a thread's nor a job's, said as a dash.
          cells: [name, kind || "—", state, ...size],
          line: [kind, state].filter(Boolean).join(" \u00b7 ") || undefined,
          value: size.filter(Boolean).join(" \u00b7 ") || undefined,
          onOpen: props.onOpen ? () => props.onOpen!(s, name) : undefined,
          more: moreOf(s, name),
        };
      }),
    ),
  );
  // A warm base's size and age are drawn only when the provider gives them.
  const sized = () => items().some((w) => w.gb !== undefined);
  const dated = () => items().some((w) => w.saved_at !== undefined);
  const warmRows = createMemo(() =>
    stable(
      items().map((w) => ({
        key: str(w.name),
        cells: [str(w.name), ...(sized() ? [w.gb === undefined ? "" : `${Number(w.gb).toFixed(1)} GB`] : []), ...(dated() ? [agoWords(w.saved_at)] : [])],
      })),
    ),
  );
  // Its sandboxes are being made, and none is listed: the section's head says so, and there is nothing to search.
  const onlyStarting = () => (props.starting ?? 0) > 0 && !!got() && !items().length && !typed() && !q() && !project();
  return (
    <div class="sbxl">
      <Show when={!onlyStarting()}>
        <div class="sbxf">
          <label class="fld srch">
            <Ic i="i-search" class="ic s" />
            <span class="sr">{props.list === "live" ? t("settings.sandboxes.searchSandboxes") : t("settings.sandboxes.searchWarmBases")}</span>
            <input type="search" placeholder={props.list === "live" ? t("settings.sandboxes.searchSandboxes") : t("settings.sandboxes.searchWarmBases")} value={typed()} autocorrect="off" spellcheck="false" autocomplete="off" onInput={(e) => search(e.currentTarget.value)} />
          </label>
          <Show when={filters()}>
            <Select aria-label={t("settings.sandboxes.project2")} value={project()} none={t("settings.sandboxes.everyProject")} options={projects().map((x) => ({ value: x, name: projectName(x) }))} onChange={(v) => (setProject(v), setPage(1))} />
          </Show>
        </div>
      </Show>
      <Show
        when={items().length || onlyStarting()}
        fallback={
          <Show when={got()} fallback={<Show when={!readWhy()}><LEmpty text={props.list === "live" ? t("settings.sandboxes.loadingSandboxes") : t("settings.sandboxes.loadingWarmBases")} /></Show>}>
            <LEmpty text={q() || project() ? t("settings.sandboxes.nothingMatches") : props.list === "live" ? t("settings.sandboxes.noSandboxesRunning") : t("settings.sandboxes.noWarmBases")} />
          </Show>
        }
      >
        <Show
          when={props.list === "live"}
          fallback={<LTable label={t("settings.sandboxes.warmBases", { name: str(p().name) })} cols={[{ name: t("settings.sandboxes.base") }, ...(sized() ? [{ name: t("settings.updates.size"), num: true }] : []), ...(dated() ? [{ name: t("settingsInline.form.saved"), num: true }] : [])]} rows={warmRows()} />}
        >
          <Show when={items().length}>
            <LTable label={t("settings.sandboxes.sandboxes", { name: str(p().name) })} class="sbxa" cols={liveCols()} rows={liveRows()} />
          </Show>
        </Show>
      </Show>
      <Pager label={t("settings.sandboxes.pages", { name: str(p().name) })} total={total()} page={page()} per={PER} onPage={setPage} />
      <Confirm
        open={!!stopping()}
        title={t("settings.sandboxes.stop", { name: stopping()?.name ?? "" })}
        lead={stopping() ? stopLead(stopping()!.s, resumes()) : ""}
        ok={t("settingsInline.projectPage.stop2")}
        strong={stopping() ? stopErases(stopping()!.s) : false}
        busy={rowBusy()}
        onOk={() => {
          const x = stopping();
          if (x) void rowAct(x.s, x.name, "stop");
        }}
        onCancel={() => setStopping(null)}
      />
      <Show when={got()?.capped}>
        <p class="q">{t("settings.sandboxes.firstShown", { listMost: LIST_MOST.toLocaleString() })}</p>
      </Show>
      <Show when={readWhy()}>
        <p class="q why" role="status">
          {readWhy()}
        </p>
      </Show>
    </div>
  );
}

/** Where a provider stands in the order new sandboxes try them in, in words: the first is primary, the rest fail over. */
export const rankWords = (at: number) => (at === 0 ? t("settings.sandboxes.rankPrimary") : t("settings.sandboxes.rankFailover", { n: String(at + 1) }));

/**
 * What `places.list` says of sandbox jobs now: running and waiting, in all and on each provider (`sandbox_jobs`).
 * `cap_blocked`: waiting jobs a provider has room for, held back only by Max at once; `providers_max`: the heavy-job
 * providers' own caps together. Both are left out by an older hub.
 */
export type JobsNow = { running: number; max: JobCap; max_set: boolean; hub_max: JobCap; queued: number; cap_blocked?: number; providers_max?: JobCap; live_sandboxes?: number; thread_vms?: number; providers: Row[] };

/** A job limit as the hub says it: a number, or `"unlimited"` (no limit of Pill's; the provider says when it is full). */
export type JobCap = number | "unlimited";
export const UNLIMITED = "unlimited";
export const isUnlimited = (cap: unknown): boolean => cap === UNLIMITED;
/** The most a job limit may be set to as a number (`SANDBOX_JOBS_MOST`); past it, Unlimited. */
export const JOBS_MOST = 10000;
/** A provider's jobs at once with nothing set (`PROVIDER_JOBS_DEFAULT`). */
const JOBS_DEFAULT = 8;
/** The limits in `to` as a command's fields, by the names it gives them; a kind not in it is not sent. */
const capArgs = (to: Caps, names: Record<keyof Caps, string>): Row => {
  const out: Row = {};
  for (const k of ["sandboxes", "jobs", "threads"] as const) {
    const cap = to[k];
    if (cap !== undefined) out[names[k]] = cap;
  }
  return out;
};
/** The workspace's finite default floor (`WORKSPACE_JOBS_DEFAULT`): what Unlimited off sets when the default itself is unlimited. */
export const WORKSPACE_JOBS_FLOOR = 16;
/** What Unlimited off sends for the workspace: the default again (0), or, when the default is unlimited too, its floor. */
export const jobsAtOnceOff = (hubMax: unknown) => (isUnlimited(hubMax) ? WORKSPACE_JOBS_FLOOR : 0);
/** What Unlimited on sends for the workspace: the default again (0) when the default is unlimited already, so it keeps following its providers; else the word. */
export const jobsAtOnceOn = (hubMax: unknown) => (isUnlimited(hubMax) ? 0 : UNLIMITED);
/** Under the Jobs section's name: "3 of 8", or "3 running, unlimited" (never "jobs" twice). */
const jobsOfCap = (running: number, cap: unknown) => (isUnlimited(cap) ? t("settings.sandboxes.runningUnlimited", { running }) : t("settings.sandboxes.of", { running, cap: Number(cap ?? 0) }));

/** The largest minute budget a provider takes (`MINUTE_BUDGET_MOST`: a month of 64 machines at once). */
const MINUTES_MOST = 31 * 24 * 60 * 64;

/** A provider's own job limits as the workspace keeps them (`sandbox_jobs.providers`), defaults left out. */
export const limitsOf = (ws: Row | undefined, id: string): Row => ((((ws?.sandbox_jobs as Row | undefined)?.providers as Row | undefined)?.[id] as Row | undefined) ?? {});

/** How long "Auto-reset" offers a provider to stay pinned-only, in seconds; 0 is never: until turned off. */
const PINNED_FOR = [0, 15 * 60, 30 * 60, 3600, 2 * 3600, 4 * 3600, 24 * 3600];
/** How long it starts with where no other provider takes the rest: with no end, those waiting already would fail at once. */
const PINNED_ALONE_S = 3600;

/**
 * Whether a provider takes only the heavy jobs that name it, by its limits as the workspace keeps them, at `now`
 * (`ProviderJobLimits::is_pinned_only`): over once its time is up, before the hub says so.
 */
export const pinnedOnly = (limits: Row, now: number): boolean => limits.routing === "pinned_only" && (typeof limits.pinned_until !== "number" || now < limits.pinned_until);

/** How long a pinned-only provider stays so, in words, to the next whole minute; "" for one with no end, or that is not. */
export const pinnedLeft = (limits: Row, now: number): string => (pinnedOnly(limits, now) && typeof limits.pinned_until === "number" ? up(Math.ceil((limits.pinned_until - now) / 60_000) * 60) : "");

/** What a pinned-only provider's row ends in, in place of its rank: "Pinned only", then the time it has `left`, if any. */
export const asideParts = (left: string): string[] => [t("settings.sandboxes.pinnedOnly"), ...(left ? [t("settings.sandboxes.left", { left })] : [])];

/** "Auto-reset"'s choices: each length of time from now; and first, for one with a time, when that is (`at`). */
export function autoResetChoices(at: string): Array<{ value: string; name: string }> {
  const length = (s: number) => (!s ? t("settingsInline.advancedWords.never") : s < 3600 ? t("settings.sandboxes.nMinutes", { n: s / 60 }) : t(s === 3600 ? "settings.sandboxes.nHours.one" : "settings.sandboxes.nHours.many", { n: s / 3600 }));
  return [...(at ? [{ value: "at", name: t("settings.sandboxes.atTime", { at }) }] : []), ...PINNED_FOR.map((s) => ({ value: String(s), name: length(s) }))];
}

/** Whether the hub sets a provider aside for the jobs that name it: else nothing of it is drawn, nor sent. */
const routes = () => hasFeature("sandbox_provider_pinned_only");

/**
 * Which of the providers `list` reads are pinned-only now, and for how long: none on a hub that has no such thing, nor
 * one that takes no heavy jobs. Read a provider at a time (`at`, whose `on` and `left` change only as what they say
 * does), or across them (`on`, `left`). The time moves on while one of them has an end, and stands still otherwise.
 */
function usePinned(list: () => Row[]) {
  const m = useModel();
  const limits = (p: Row): Row => (routes() && p.use_for_heavy_jobs === true ? limitsOf(m.workspace(), str(p.id)) : {});
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  const timed = createMemo(() => list().some((p) => limits(p).routing === "pinned_only" && typeof limits(p).pinned_until === "number"));
  createEffect(timed, (on) => {
    if (!on) return;
    setNow(Date.now());
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  });
  const on = (p: Row) => pinnedOnly(limits(p), now());
  const left = (p: Row) => pinnedLeft(limits(p), now());
  return { now, on, left, at: (p: () => Row) => ({ on: createMemo(() => on(p())), left: createMemo(() => left(p())) }) };
}

/**
 * A stand-in for the tests and the layout lint (`__pill.sandboxJobs.fixture`, never set in a shipped build): two more
 * providers beside the workspace's own, and live counts on every one as a hub would hand them over, with jobs
 * waiting, a budget nearly spent, one spent, a cooldown and a breaker open.
 */
const [standIn, setStandIn] = createSignal<Row[] | null>(null, { ownedWrite: true });
/** Counts a test stands in for its own pictures, by the providers' order (else [`STAND_IN_JOBS`]). */
let standInCounts: Row[] | null = null;
export function standInJobs(on: boolean, counts?: Row[]): void {
  standInCounts = on && Array.isArray(counts) && counts.length ? counts : null;
  setStandIn(
    on
      ? [
          { id: "sbx_01STANDIN0000000000000001", name: "Spare pool", kind: "custom", plugin: "/opt/pill-sandbox-spare", use_for_heavy_jobs: true, added_at: 1 },
          { id: "sbx_01STANDIN0000000000000002", name: "Burst pool", kind: "custom", plugin: "/opt/pill-sandbox-burst", use_for_heavy_jobs: true, added_at: 1 },
        ]
      : null,
  );
}
/**
 * The stand-in's counts on the first provider (full, threads running beside its jobs), the second (room, one held by
 * Max at once, jobs alone), the third (room, one waiting while it is out of capacity and over its budget, not held) and
 * every one after (a breaker open).
 */
const STAND_IN_JOBS: Row[] = [
  { running: 8, threads_running: 83, max: 8, queued: 3, cap_blocked: 0, overflow: "after_wait", overflow_wait_s: 90 },
  { running: 3, threads_running: 0, max: 4, queued: 1, cap_blocked: 1, overflow: "after_wait", overflow_wait_s: 90, daily_minutes: 120, minutes_today: 104.5, monthly_minutes: 2000, minutes_month: 1630 },
  { running: 0, threads_running: 0, max: 8, queued: 1, cap_blocked: 0, overflow: "when_full", overflow_wait_s: 90, daily_minutes: 60, minutes_today: 61, over_budget: true, cooling_s: 12 },
  { running: 0, threads_running: 0, max: 8, queued: 0, cap_blocked: 0, overflow: "never", overflow_wait_s: 90, skipped_after_failures: true },
];
const standInNow = (ids: string[]): JobsNow => ({
  running: 11,
  max: 11,
  max_set: true,
  hub_max: 20,
  queued: 5,
  cap_blocked: 1,
  providers_max: 20,
  providers: ids.map((id, at) => {
    const from = standInCounts ?? STAND_IN_JOBS;
    return { ...from[Math.min(at, from.length - 1)], id };
  }),
});

/**
 * Sandbox jobs now, one read for every page that shows them (`places.list`): kept across pages, so a page opened next
 * starts from the last answer, never blank. Read again every few seconds while any page shows them and the app is in
 * view, and at once when it is again.
 */
const [jobsNow, setJobsNow] = createSignal<JobsNow | null>(null, { ownedWrite: true });
/**
 * Whether the jobs are known well enough for a row to say what runs: an answer came, or two reads in a row failed (a
 * hub that will not answer). Until then a row says nothing, never a guess from its own count; a first read refused
 * only because the line was not open yet (a reload) is not enough.
 */
const [jobsLoaded, setJobsLoaded] = createSignal(false, { ownedWrite: true });
/** How fresh a kept answer must be for a page opened now to show it without asking again (one poll's half). */
const JOBS_FRESH_MS = 2_500;
const JOBS_POLL_MS = 5_000;
/** Failed reads in a row before a row falls back to what it has. */
const JOBS_FAILS_SHOWN = 2;
const jobsPoll = { at: 0, shown: 0, failed: 0, timer: undefined as ReturnType<typeof setInterval> | undefined, inFlight: null as Promise<void> | null };
/** Reads the jobs now: one read at a time, a second ask joining it, so its answer is always the newest. */
function loadJobsNow(): Promise<void> {
  if (jobsPoll.inFlight) return jobsPoll.inFlight;
  const p: Promise<void> = Promise.resolve()
    .then(() => read<Row>("places.list"))
    .then((a) => {
      jobsPoll.at = Date.now();
      jobsPoll.failed = 0;
      setJobsNow((a?.sandbox_jobs as JobsNow | undefined) ?? null);
      setJobsLoaded(true);
    })
    .catch(() => {
      // Shown again at the next read (or as the line opens); a second failure in a row lets a row fall back.
      if (++jobsPoll.failed >= JOBS_FAILS_SHOWN) setJobsLoaded(true);
    })
    .finally(() => {
      if (jobsPoll.inFlight === p) jobsPoll.inFlight = null;
    });
  jobsPoll.inFlight = p;
  return p;
}
/** Reads the jobs again now, even with a read on its way (after a change): its answer wins. */
async function reloadJobsNow(): Promise<void> {
  await jobsPoll.inFlight;
  await loadJobsNow();
}
function jobsPollTick(): void {
  const hidden = typeof document !== "undefined" && document.hidden;
  if (!jobsPoll.shown || hidden) {
    if (jobsPoll.timer) clearInterval(jobsPoll.timer);
    jobsPoll.timer = undefined;
  } else if (!jobsPoll.timer) jobsPoll.timer = setInterval(() => void loadJobsNow(), JOBS_POLL_MS);
}
function jobsVisible(): void {
  if (!document.hidden) void loadJobsNow();
  jobsPollTick();
}

/** One more page shows the jobs: the first starts the poll and its listener; one opened just after another reads nothing new. */
function jobsShown(): void {
  if (jobsPoll.shown++ === 0) document.addEventListener("visibilitychange", jobsVisible);
  // A page opened just after another (a move between them) shows the kept answer and waits for the next tick.
  if (Date.now() - jobsPoll.at > JOBS_FRESH_MS) void loadJobsNow();
  jobsPollTick();
}
/** One page fewer shows them: the last stops the poll and its listener. */
function jobsHidden(): void {
  if (--jobsPoll.shown > 0) return;
  jobsPoll.shown = 0;
  document.removeEventListener("visibilitychange", jobsVisible);
  jobsPollTick();
}

/**
 * Sandbox jobs now, shared by every page that shows them ([`jobsNow`]): one poll however many are shown at once, and
 * none while `enabled` is false (a workspace with no providers has nothing to count). Counted in once while enabled
 * and shown, out when it turns off or the page goes.
 */
function useJobsNow(enabled: () => boolean = () => true) {
  const on = createMemo(() => enabled());
  createEffect(on, (yes) => {
    if (!yes) return;
    jobsShown();
    return jobsHidden;
  });
  // A line that opens (the first after a reload, or one again after a drop) reads them at once, not at the next tick:
  // a read asked before it opened was refused. Pages shown together join the one read.
  createEffect(link, () => void (on() && !document.hidden && loadJobsNow()), { defer: true });
  return { now: jobsNow, load: reloadJobsNow, loaded: jobsLoaded };
}

/** How a provider takes jobs the ones ahead of it are too full for, in words. */
export const overflowWords = (policy: string, wait: number) =>
  policy === "never" ? t("settings.sandboxes.noOverflow") : policy === "when_full" ? t("settings.sandboxes.overflowWhenFull") : t("settings.sandboxes.overflowAfter", { v: wait < 60 || wait % 60 ? t("settings.sandboxes.secs", { wait: `${wait}` }) : t("settings.sandboxes.min", { wait: wait / 60 }) });

/**
 * A provider's jobs now, in a line of plain words: running of its cap, waiting, its overflow (only behind a provider
 * that takes heavy jobs, and only while it takes them too: the first to take them never takes overflow), minutes
 * against a budget. One that is pinned-only (`aside`) says that in place of its overflow: it takes none.
 */
export const jobsLine = (j: Row, overflows: boolean, aside = false) => {
  // Under its section's name, Jobs: "0 of 8", never "Jobs 0 of 8 jobs".
  const parts = [jobsOfCap(Number(j.running ?? 0), j.max)];
  const queued = Number(j.queued ?? 0);
  const held = Number(j.cap_blocked ?? 0);
  if (queued) parts.push(t("settings.sandboxes.waiting", { queued }));
  if (held > 0) parts.push(held < queued ? t("settings.sandboxes.heldMaxOnce", { held }) : t("settings.sandboxes.heldMaxOnce2"));
  if (aside) parts.push(t("settings.sandboxes.pinnedOnlyNote"));
  else if (overflows) parts.push(overflowWords(str(j.overflow), Number(j.overflow_wait_s ?? 90)));
  if (j.daily_minutes) parts.push(t("settings.sandboxes.minToday", { minutesToday: String(Math.floor(Number(j.minutes_today ?? 0))), dailyMinutes: String(Number(j.daily_minutes)) }));
  if (j.monthly_minutes) parts.push(t("settings.sandboxes.minMonth", { minutesMonth: String(Math.floor(Number(j.minutes_month ?? 0))), monthlyMinutes: String(Number(j.monthly_minutes)) }));
  if (j.over_budget) parts.push(t("settings.sandboxes.budgetUsed"));
  if (j.skipped_after_failures) parts.push(t("settings.sandboxes.skippedAfterFailures"));
  else if (j.cooling_s) parts.push(t("settings.sandboxes.outCapacity"));
  return parts.join(factComma());
};

/**
 * Whether the provider at `at` in the order stands behind one that takes heavy jobs, so may take their overflow: its
 * place alone never says so, as a provider above it may take none (the demo's own does not).
 */
export const behindHeavy = (list: Row[], at: number): boolean => at > 0 && list.slice(0, at).some((q) => q.use_for_heavy_jobs === true);

/** A whole number typed in a box, held to `least`..`most`; blank is `blank`; else what is wrong, in words. */
export const wholeIn = (v: string, least: number, most: number, blank: number | null): { n: number | null } | { bad: true } => {
  const t = v.trim();
  if (t === "") return { n: blank };
  const n = Number(t);
  return Number.isInteger(n) && n >= least && n <= most ? { n } : { bad: true };
};

/** The spec of the Pill Sandbox Plugin API, saved as a file. */
export function downloadSpec(): void {
  void saveFileData({ data: new Blob([spec], { type: "text/markdown" }), name: SPEC_FILE, mime: "text/markdown" });
}

// ---------------------------------------------------------------------------------------------- built-in providers

/**
 * The providers built into pill.dev (crates/proto/src/places.rs `INTEGRATED_IDS`), by id and name: what a setup page
 * is titled by and found by before the hub's own list (`places.list`) is read. Each page draws from the hub's list.
 */
const BUILT_IN: ReadonlyArray<readonly [string, string]> = [
  ["boat.dev", "boat.dev"],
  ["instabox.sh", "instabox.sh"],
  ["daytona.io", "daytona.io"],
  ["e2b.dev", "E2B"],
  ["boxd.sh", "boxd"],
  ["sprites.dev", "sprites.dev"],
  ["modal.com", "Modal"],
  ["blaxel.ai", "blaxel.ai"],
  ["morph.so", "Morph Cloud"],
];
/** Built-in providers whose sandboxes are never woken again (`integrated_capabilities`: no `resume`). */
const NO_RESUME: ReadonlySet<string> = new Set(["modal.com"]);

/** A built-in provider's setup page under `add/`: its id before the dot (`boat`, `modal`). */
export const integratedSlug = (id: string): string => id.split(".")[0] ?? id;

/** The built-in providers as the hub lists them (`places.list`), once read; shared by every page of the area. */
const [integratedBook, setIntegratedBook] = createSignal<{ loaded: boolean; list: Row[] }>({ loaded: false, list: [] }, { ownedWrite: true });
/** The hub's list, else the names known here: what titles and finds read. */
const integratedNames = (): Row[] => {
  const list = integratedBook().list;
  return list.length ? list : BUILT_IN.map(([id, name]) => ({ id, name }));
};

/** The name a built-in provider's setup page (`add/<slug>`) is titled by, or "Not found". */
export function sandboxStepTitle(slug: string, integrated: Row[] = integratedNames()): string {
  const hit = integrated.find((e) => integratedSlug(str(e.id)) === slug);
  return hit ? str(hit.name) || str(hit.id) : notFound();
}

/** The provider set up from built-in `id`, when the workspace has it. */
const addedOf = (ws: Row | undefined, id: string): Row | undefined => providersOf(ws).find((p) => p.kind === "integrated" && p.plugin === id);

// ---------------------------------------------------------------------------------------------- job sizes

/** One size a provider's sandboxes come in (v1.2 `describe.resources.sizes`). */
export type SandboxSize = { name: string; vcpu: number; ram_gb: number; disk_gb?: number };
/** A provider's macOS sandboxes (v1.3 `describe.resources.macos`): dedicated Apple Silicon, leased whole. */
export type MacosSpec = { min_lease_hours?: number; vcpu?: number; ram_gb?: number; xcode_preinstalled?: boolean };
/** A provider's Windows sandboxes (v1.6 `describe.resources.windows`): their own sizes, and whether a licence is billed on top. */
export type WindowsSpec = { sizes: SandboxSize[]; license_surcharge?: boolean };
/** What a provider's sandboxes come in: sizes smallest first, numeric ceilings, an unsized one's, its GPUs in order, its Macs, its Windows and Android ones, and its Linux templates. */
export type Resources = { windows?: WindowsSpec; android?: true; sizes?: SandboxSize[]; default_vcpu?: number; default_ram_gb?: number; max_vcpu?: number; max_ram_gb?: number; gpus?: string[]; macos?: MacosSpec; templates?: string[] };
/** The member's ceiling on one heavy job at a provider (`sizing`). Threads always run at its base size. */
export type Sizing = { max_size?: string; max_vcpu?: number; max_ram_gb?: number; allow_gpu: boolean; max_gpu?: string; allow_macos?: boolean; allow_windows?: boolean };

/** A whole number above 0, else nothing. */
const above0 = (v: unknown): number | undefined => {
  const n = num(v);
  return n !== undefined && n > 0 ? n : undefined;
};

/** Named sizes as a row carries them: none without CPU and RAM. */
const sizesOf = (raw: unknown): SandboxSize[] =>
  ((Array.isArray(raw) ? raw : []) as Row[]).flatMap((z): SandboxSize[] => {
    const name = str(z?.name).trim();
    const vcpu = above0(z?.vcpu);
    const ram = above0(z?.ram_gb);
    if (!name || vcpu === undefined || ram === undefined) return [];
    const disk = above0(z?.disk_gb);
    return [{ name, vcpu, ram_gb: ram, ...(disk !== undefined ? { disk_gb: disk } : {}) }];
  });

/** Resources as a row or the hub's list carries them, held to their form. */
export function resourcesOf(raw: unknown): Resources {
  const r = (raw && typeof raw === "object" ? raw : {}) as Row;
  const sizes = sizesOf(r.sizes);
  const gpus = ((Array.isArray(r.gpus) ? r.gpus : []) as unknown[]).map((g) => str(g).trim()).filter(Boolean);
  const out: Resources = {};
  if (sizes.length) out.sizes = sizes;
  if (gpus.length) out.gpus = gpus;
  const templates = ((Array.isArray(r.templates) ? r.templates : []) as unknown[]).map((t) => str(t).trim()).filter(Boolean);
  if (templates.length) out.templates = templates;
  for (const k of ["default_vcpu", "default_ram_gb", "max_vcpu", "max_ram_gb"] as const) {
    const n = above0(r[k]);
    if (n !== undefined) out[k] = n;
  }
  // Its Macs: said at all is had (`{}` too), each number kept only when it is one.
  if (r.macos && typeof r.macos === "object" && !Array.isArray(r.macos)) {
    const m = r.macos as Row;
    const mac: MacosSpec = {};
    for (const k of ["min_lease_hours", "vcpu", "ram_gb"] as const) {
      const n = above0(m[k]);
      if (n !== undefined) mac[k] = n;
    }
    if (m.xcode_preinstalled === true) mac.xcode_preinstalled = true;
    out.macos = mac;
  }
  // Its Windows ones, and its Android ones: said at all is had, as its Macs are.
  const said = (v: unknown): v is Row => !!v && typeof v === "object" && !Array.isArray(v);
  if (said(r.windows)) out.windows = { sizes: sizesOf(r.windows.sizes), ...(r.windows.license_surcharge === true ? { license_surcharge: true } : {}) };
  if (said(r.android)) out.android = true;
  return out;
}

const hasResources = (r: Resources): boolean => Object.keys(r).length > 0;

/** A provider's sizing as its row keeps it; a cleared one (`""`, 0) is none. */
export function sizingOf(p: Row): Sizing {
  const s: Row = (p.sizing as Row | null | undefined) ?? {};
  const out: Sizing = { allow_gpu: s.allow_gpu === true };
  const size = str(s.max_size).trim();
  const gpu = str(s.max_gpu).trim();
  const vcpu = above0(s.max_vcpu);
  const ram = above0(s.max_ram_gb);
  if (size) out.max_size = size;
  if (gpu) out.max_gpu = gpu;
  if (vcpu !== undefined) out.max_vcpu = vcpu;
  if (ram !== undefined) out.max_ram_gb = ram;
  if (s.allow_macos === true) out.allow_macos = true;
  if (s.allow_windows === true) out.allow_windows = true;
  return out;
}

/**
 * What a provider's sandboxes come in (`effective_resources`): what its plugin said, else a built-in provider's own
 * table from the hub's list, else nothing.
 */
export function effectiveResources(p: Row, integrated: Row[]): Resources {
  const own = resourcesOf(p.resources);
  if (hasResources(own) || str(p.kind) !== "integrated") return own;
  return resourcesOf(integrated.find((e) => str(e.id) === str(p.plugin))?.resources);
}

/** Its standard size: the one named `default`, else the one an unsized sandbox gets, else none. */
export function standardSize(r: Resources): SandboxSize | undefined {
  const sizes = r.sizes ?? [];
  const named = sizes.find((z) => z.name === "default") ?? sizes.find((z) => z.vcpu === r.default_vcpu && z.ram_gb === r.default_ram_gb);
  if (named || r.default_vcpu !== undefined || r.default_ram_gb !== undefined) return named;
  // No default said: its smallest, as the hub holds it (never open).
  return [...sizes].sort((a, b) => a.vcpu - b.vcpu || a.ram_gb - b.ram_gb)[0];
}

/** The least of a size's and the member's number, else either, else the standard's. */
const ceiling = (sized: number | undefined, own: number | undefined, standard: number | undefined) =>
  sized !== undefined && own !== undefined ? Math.min(sized, own) : (sized ?? own ?? standard);

/**
 * A provider's max job size as parts (`max_job_words`): the size a job is held to, then its numbers (`4c/8G`). The size
 * is named only while the member set one, or set no number.
 */
export function maxJobParts(p: Row, integrated: Row[]): string[] {
  const r = effectiveResources(p, integrated);
  const s = sizingOf(p);
  const std = standardSize(r);
  const tier = s.max_size ? (r.sizes ?? []).find((z) => z.name === s.max_size) : undefined;
  const c = ceiling(tier?.vcpu, s.max_vcpu, std?.vcpu ?? r.default_vcpu);
  const g = ceiling(tier?.ram_gb, s.max_ram_gb, std?.ram_gb ?? r.default_ram_gb);
  const numbers = c !== undefined && g !== undefined ? `${c}c/${g}G` : c !== undefined ? `${c}c` : g !== undefined ? `${g}G` : "";
  const sized = !!s.max_size || (s.max_vcpu === undefined && s.max_ram_gb === undefined);
  const size = sized ? (tier ?? std) : undefined;
  const parts = [size?.name ?? "", numbers].filter(Boolean);
  return parts.length ? parts : ["default"];
}

/** The words a thread reads (`max_job_words`): `default`, then `4c/8G`, a dot between. */
export const maxJobWords = (p: Row, integrated: Row[]): string => maxJobParts(p, integrated).join(" \u00b7 ");

/** Whether a provider's sandboxes may have a GPU. */
export const supportsGpus = (p: Row, integrated: Row[]): boolean => (effectiveResources(p, integrated).gpus ?? []).length > 0;

/** Where a GPU is in its provider's list, case aside; -1 for none. */
const gpuAt = (gpus: string[], name: string | undefined) => (name ? gpus.findIndex((g) => g.toLowerCase() === name.toLowerCase()) : -1);

/** A run of GPUs in their provider's order, first to last: `T4–L4`, or one alone. */
const gpuRange = (gpus: string[]): string => (gpus.length > 1 ? `${gpus[0]}–${gpus[gpus.length - 1]}` : (gpus[0] ?? ""));

/** The GPUs a heavy job may ask for, as a range (`T4–L4`); "" while GPU jobs are off. */
export function gpuWords(p: Row, integrated: Row[]): string {
  const gpus = effectiveResources(p, integrated).gpus ?? [];
  const s = sizingOf(p);
  if (!gpus.length || !s.allow_gpu) return "";
  const most = gpuAt(gpus, s.max_gpu);
  // A Max GPU it no longer lists: GPU jobs are closed there, never its whole range.
  if (s.max_gpu && most < 0) return "";
  return gpuRange(gpus.slice(0, most < 0 ? gpus.length : most + 1));
}

/** Whether a provider's sandboxes may be macOS. */
export const supportsMacos = (p: Row, integrated: Row[]): boolean => effectiveResources(p, integrated).macos !== undefined;

/** Its Macs' least lease as a chip part: `24h min`; "" when it says none. */
const leaseWords = (mac: MacosSpec): string => (mac.min_lease_hours ? t("settings.sandboxes.hMin", { minLeaseHours: mac.min_lease_hours }) : "");

/** A provider's macOS as a chip's parts: `Xcode` where it comes with it, then its least lease (`24h min`). */
export function macosParts(mac: MacosSpec): string[] {
  return [mac.xcode_preinstalled ? "Xcode" : "", leaseWords(mac)].filter(Boolean);
}

/**
 * "Allow macOS"'s line, tokens alone (no sentence), a dot between: Apple Silicon, its size (`12c/24G`) where every
 * one is the same, its least lease (`24h min lease`), and `Xcode CLT` or `Xcode + iOS Simulator`.
 */
export function macosHelp(mac: MacosSpec): string {
  const size = mac.vcpu && mac.ram_gb ? `${mac.vcpu}c/${mac.ram_gb}G` : mac.vcpu ? `${mac.vcpu}c` : mac.ram_gb ? `${mac.ram_gb}G` : "";
  const lease = mac.min_lease_hours ? t("settings.sandboxes.hMinLease", { minLeaseHours: mac.min_lease_hours }) : "";
  return ["Apple Silicon", size, lease, mac.xcode_preinstalled ? "Xcode + iOS Simulator" : "Xcode CLT"].filter(Boolean).join(" \u00b7 ");
}

/** A provider's Windows sizes, smallest to largest (`4c/8G–16c/32G`), one alone as itself; "" when it names none. */
export function windowsSizes(w: WindowsSpec): string {
  const by = [...w.sizes].sort((a, b) => a.vcpu - b.vcpu || a.ram_gb - b.ram_gb).map((z) => `${z.vcpu}c/${z.ram_gb}G`);
  return [...new Set([by[0] ?? "", by[by.length - 1] ?? ""])].filter(Boolean).join("–");
}

/** "Allow Windows"'s line, tokens alone, a dot between: its sizes, and a licence billed on top. */
export const windowsHelp = (w: WindowsSpec): string => [windowsSizes(w), w.license_surcharge ? t("settings.sandboxes.licenseExtra") : ""].filter(Boolean).join(" \u00b7 ");

/** Whether a provider's sandboxes have screens: a built-in one's as the hub's list says, a plugin's as it said itself. */
export function hasScreens(p: Row, integrated: Row[]): boolean {
  const from = str(p.kind) === "integrated" ? integrated.find((e) => str(e.id) === str(p.plugin)) : p;
  return ((from?.capabilities ?? null) as Row | null)?.screen === true;
}

/** What a provider's sandboxes may be, each a word; none for one that has Linux alone and no screens, which every one has. */
export function supportsWords(r: Resources, screens: boolean): string[] {
  const { macos, windows, android, ...linux } = r;
  const words = [hasResources(linux) || !(macos || windows || android) ? "Linux" : "", macos ? "macOS" : "", windows ? "Windows" : "", android ? "Android" : "", screens ? t("settings.sandboxes.screens") : ""].filter(Boolean);
  return words.length === 1 && words[0] === "Linux" ? [] : words;
}

/** A row's chip: its label, then its value's parts. */
export type MetaChipWords = { k: string; parts: string[] };

/**
 * A provider row's chips: its max job size wherever it names sizes, its GPUs while GPU jobs are on, macOS while macOS
 * jobs are on (`Xcode`, `24h min`), and Windows with its sizes while Windows jobs are (`offered`: on a hub that has them).
 */
export function sizeChips(p: Row, integrated: Row[], offered = true): MetaChipWords[] {
  const { macos, windows, android: _android, ...linux } = effectiveResources(p, integrated);
  const win = offered && sizingOf(p).allow_windows && windows ? [{ k: "Windows", parts: [windowsSizes(windows)].filter(Boolean) }] : [];
  const mac = [...(sizingOf(p).allow_macos && macos ? [{ k: "macOS", parts: macosParts(macos) }] : []), ...win];
  // A plugin that says only its Macs or its Windows ones has no Linux max job size to show.
  if (!hasResources(linux)) return mac;
  const gpus = gpuWords(p, integrated);
  return [{ k: t("settings.sandboxes.max"), parts: maxJobParts(p, integrated) }, ...(gpus ? [{ k: "GPUs", parts: [gpus] }] : []), ...mac];
}

/** A size as a choice says it: `small, 2 vCPU, 4 GiB`. */
const sizeName = (z: SandboxSize) => [z.name, `${z.vcpu} vCPU`, `${z.ram_gb} GiB`].join(factComma());

/**
 * "Max job size"'s choices: the standard size first (`""`, which clears the member's), then the rest in order, and a
 * saved size the provider no longer names.
 */
export function sizeChoices(r: Resources, saved?: string): Array<{ value: string; name: string }> {
  const sizes = r.sizes ?? [];
  const std = standardSize(r);
  const out = [{ value: "", name: std ? t(std.name === "default" ? "settings.sandboxes.default.yes" : "settings.sandboxes.default.no", { sizeName: sizeName(std) }) : t("settings.sandboxes.defaultSize") }, ...sizes.filter((z) => z !== std).map((z) => ({ value: z.name, name: sizeName(z) }))];
  if (saved && saved !== std?.name && !sizes.some((z) => z.name === saved)) out.push({ value: saved, name: saved });
  return out;
}

/** "Max job size"'s value: the member's size, or `""` for the standard one. */
export const sizeValue = (r: Resources, s: Sizing): string => (s.max_size && s.max_size !== standardSize(r)?.name ? s.max_size : "");

/** "Max GPU"'s choices: Any, then each GPU in the provider's order, and a saved one it no longer names. */
export function gpuChoices(r: Resources, saved?: string): Array<{ value: string; name: string }> {
  const gpus = r.gpus ?? [];
  return [{ value: "", name: t("settings.sandboxes.any") }, ...gpus.map((g) => ({ value: g, name: g })), ...(saved && gpuAt(gpus, saved) < 0 ? [{ value: saved, name: saved }] : [])];
}

/** "Max GPU"'s value: the provider's own spelling of the member's GPU, or `""` for any. */
export const gpuValue = (r: Resources, s: Sizing): string => {
  const gpus = r.gpus ?? [];
  const at = gpuAt(gpus, s.max_gpu);
  return at >= 0 ? (gpus[at] ?? "") : (s.max_gpu ?? "");
};

/** The listed template a saved one is, case aside; the saved one itself when it is none of them (`t3os@v1`). */
const templateAs = (templates: string[], saved: string): string => templates.find((t) => t.toLowerCase() === saved.toLowerCase()) ?? saved;

/** "Default template"'s choices: Provider default, which clears the member's, then each template in the provider's order, and a saved one it does not list. */
export function templateChoices(r: Resources, saved?: string): Array<{ value: string; name: string }> {
  const templates = r.templates ?? [];
  const kept = saved ? templateAs(templates, saved) : "";
  return [{ value: "", name: t("settings.sandboxes.providerDefault") }, ...templates.map((t) => ({ value: t, name: t })), ...(kept && !templates.includes(kept) ? [{ value: kept, name: kept }] : [])];
}

/** "Default template"'s value: the provider's own spelling of the saved one, or `""` for its default. */
export const templateValue = (r: Resources, saved?: string): string => (saved ? templateAs(r.templates ?? [], saved) : "");

/** A ceiling typed in a text: blank (or 0) clears it; else whole, up to what the provider gives. "" when nothing is wrong. */
export function ceilingProblem(v: string, label: string, most: number): string {
  return "bad" in wholeIn(v, 0, most, 0) ? t("settings.sandboxes.n1BlankDefault", { label, most: String(most) }) : "";
}
/** A ceiling typed in a text, as sent: 0 clears it. */
const ceilingOf = (v: string, most: number): number => {
  const got = wholeIn(v, 0, most, 0);
  return "bad" in got ? 0 : (got.n ?? 0);
};

// ---------------------------------------------------------------------------------------------- setup fields

/** One field a built-in provider asks for when it is set up (`places.list` → `integrated_sandbox_providers[].setup`). */
export type SetupField = { name: string; label: string; kind: "secret" | "text" | "url"; required: boolean; where: string; placeholder: string };
export function setupOf(entry: Row | undefined): SetupField[] {
  const raw = ((entry?.setup as Row[] | undefined) ?? []).filter((f) => str(f?.name));
  const out = raw.map((f): SetupField => {
    const kind = str(f.kind);
    return {
      name: str(f.name),
      label: str(f.label) || t("settings.sandboxes.apiKey"),
      kind: kind === "text" || kind === "url" ? kind : "secret",
      required: f.required === true,
      where: str(f.where),
      placeholder: str(f.placeholder),
    };
  });
  return out.length ? out : [{ name: "api_key", label: t("settings.sandboxes.apiKey"), kind: "secret", required: true, where: "", placeholder: "" }];
}

/** What is wrong with a field's value, or "": an address is an https one. An empty field is never wrong here. */
export function fieldProblem(f: SetupField, v: string): string {
  const one = v.trim();
  return f.kind === "url" && !!one && !/^https:\/\/[^\s/]+/i.test(one) ? t("settings.sandboxes.startsHttps", { label: f.label }) : "";
}

/** Whether every field it needs is filled and none is wrong. */
export const credentialReady = (setup: SetupField[], values: Record<string, string>): boolean =>
  setup.every((f) => (!f.required || !!(values[f.name] ?? "").trim()) && !fieldProblem(f, values[f.name] ?? ""));

/**
 * The fields as sent in `key` (`integrated_key_ok`): each trimmed, the empty ones left out; the first field alone is
 * sent as it is, else every one filled as one JSON object by field name.
 */
export function packCredential(setup: SetupField[], values: Record<string, string>): string {
  const filled = setup.map((f) => [f.name, (values[f.name] ?? "").trim()] as const).filter(([, v]) => !!v);
  if (!filled.length) return "";
  if (filled.length === 1 && filled[0]![0] === setup[0]?.name) return filled[0]![1];
  return JSON.stringify(Object.fromEntries(filled));
}

/** Where a field is found, as the steps of its path (`boat.dev → Settings → API keys`). */
const whereSteps = (where: string): string[] => where.split(/\s*(?:→|->)\s*/).map((x) => x.trim()).filter(Boolean);

/** Where a field is found: its path's steps, a chevron between each, tucked under its own field (`id` describes it). */
function WherePath(props: { where: string; id?: string }): JSX.Element {
  return (
    <p class="q bww" id={props.id}>
      <For each={whereSteps(props.where)}>
        {(step, i) => (
          <>
            {i() > 0 ? (
              <>
                <span class="u-sr">{PART_SAID}</span>
                <Ic i="i-chev" class="ic s" />
              </>
            ) : null}
            <span>{step}</span>
          </>
        )}
      </For>
    </p>
  );
}

/**
 * One setup field, stacked: its label with "Optional" beside it, the field, where it is found under it and what is
 * wrong with it after, each named by the field's `aria-describedby`. A key is the hub's to keep, not the browser's: no
 * offer to save it, no password manager fill. On the setup page and in a connected provider's Credentials sheet alike.
 */
function SetupFieldInput(props: { f: SetupField; id: string; value: string; onInput: (v: string) => void; placeholder?: string; required?: boolean; class?: string }): JSX.Element {
  const f = () => props.f;
  const secret = () => f().kind === "secret";
  const problem = () => fieldProblem(f(), props.value);
  const said = () => [f().required ? "" : `${props.id}-o`, f().where ? `${props.id}-w` : "", problem() ? `${props.id}-e` : ""].filter(Boolean).join(" ") || undefined;
  return (
    <div class={props.class ? `bwf ${props.class}` : "bwf"} data-state={problem() ? "error" : undefined}>
      <span class="bwf-l">
        <label class="bwf-n" for={props.id}>
          {f().label}
        </label>
        <Show when={!f().required}>
          <span class="bwf-o" id={`${props.id}-o`}>
            {t("settings.places.optional")}
          </span>
        </Show>
      </span>
      <input
        id={props.id}
        class={secret() ? "u-input mono" : "u-input"}
        type={secret() ? "password" : f().kind === "url" ? "url" : "text"}
        inputmode={f().kind === "url" ? "url" : undefined}
        value={props.value}
        placeholder={props.placeholder || undefined}
        required={props.required}
        aria-describedby={said()}
        aria-invalid={problem() ? "true" : undefined}
        autocomplete={secret() ? "new-password" : "off"}
        data-1p-ignore={secret() ? "true" : undefined}
        data-lpignore={secret() ? "true" : undefined}
        data-bwignore={secret() ? "true" : undefined}
        data-form-type={secret() ? "other" : undefined}
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        onInput={(e) => props.onInput(e.currentTarget.value)}
      />
      <Show when={f().where}>
        <WherePath id={`${props.id}-w`} where={f().where} />
      </Show>
      <Show when={problem()}>
        <p class="bwf-e" id={`${props.id}-e`} role="alert">
          <Ic i="i-fault" class="u-ic" />
          {problem()}
        </p>
      </Show>
    </div>
  );
}

/**
 * A built-in provider, set up: the fields it asks for (each with where to find it, the optional ones marked), whether
 * its sandboxes take heavy jobs, and what Save checks (`Live check`: the key with the provider; `Format check`: its
 * form). The fields are sent once as `key` ([`packCredential`]); the hub keeps them under a name it picks, never in
 * the record or on the device. Set up already, a change of heavy jobs alone, or every field it needs typed again
 * (the hub replaces the whole credential).
 */
function IntegratedProviderSheet(props: { have: Row | undefined; entry: Row; done: () => void; onSend?: () => void }): JSX.Element {
  const [values, setValues] = createSignal<Record<string, string>>({});
  const [heavy, setHeavy] = createSignal(props.have?.use_for_heavy_jobs === true);
  const { why, busy, act } = useAct(() => t("settingsInline.settings.notSaved"), (r) => hubWords(r, t("settingsInline.settings.notSaved")));
  const id = uid("bt");
  const fields = createMemo(() => setupOf(props.entry));
  const name = () => str(props.entry.name) || str(props.entry.id);
  const live = () => str(props.entry.verify) === "live";
  const key = () => packCredential(fields(), values());
  const heavyMoved = () => !!props.have && heavy() !== (props.have.use_for_heavy_jobs === true);
  // Set up already: a change of heavy jobs alone, or every field it needs typed again.
  const can = () => (props.have && !key() ? heavyMoved() : credentialReady(fields(), values()));
  const save = async () => {
    // The page takes its snapshot of the providers here, just before the send (P2-4).
    props.onSend?.();
    if (props.have) {
      const ok = await act("sandbox_provider.update", {
        provider: str(props.have.id),
        ...(key() ? { key: key() } : {}),
        ...(heavyMoved() ? { use_for_heavy_jobs: heavy() } : {}),
      });
      if (ok) props.done();
      return;
    }
    if (await act("sandbox_provider.add", { kind: "integrated", plugin: str(props.entry.id), key: key(), ...(heavy() ? { use_for_heavy_jobs: true } : {}) })) props.done();
  };
  return (
    <form
      class="stf bwz"
      aria-label={name()}
      onSubmit={(e) => {
        e.preventDefault();
        if (can() && !busy()) void save();
      }}
    >
      {/* What it sets up, and where its keys come from: the provider's own dashboard, one tap away, at the strip's end. */}
      <div class="bwz-head">
        <h2 class="bwz-t">{t("settingsInline.sandboxes.setUp", { name: name() })}</h2>
        <OutLink class="u-btn bwz-dash" href={str(props.entry.setup_url)}>
          {t("settings.sandboxes.openDashboard", { name: name() })}
        </OutLink>
      </div>
      <div class="stfb bwz-fields">
        <For each={fields()}>
          {(f, i) => (
            <SetupFieldInput
              f={f}
              id={`${id}-${i()}`}
              value={values()[f.name] ?? ""}
              onInput={(v) => setValues({ ...values(), [f.name]: v })}
              placeholder={props.have && f.kind === "secret" ? t("settingsInline.sandboxes.savedPasteReplace") : f.placeholder}
              required={!props.have && f.required}
            />
          )}
        </For>
      </div>
      <KitToggle class="bwz-heavy" label={t("settings.sandboxes.useHeavyJobs")} hint={t("settings.sandboxes.buildsTestSuitesInstallsContainers")} checked={heavy()} onChange={(v) => setHeavy(v)} />
      <Show when={why()}>
        <Said class="q why" role="alert" text={why()} />
      </Show>
      <div class="set stfa bwz-foot">
        <span class="bwv">
          <Ic i={live() ? "i-shield" : "i-tip"} class="u-ic" />
          {live() ? t("settings.sandboxes.liveCheck") : t("settings.sandboxes.formatCheck")}
        </span>
        <span class="sp" />
        <button type="submit" class="u-btn pri" disabled={busy() || !can()}>
          {busy() ? (live() ? t("settingsInline.updates.checking") : t("settingsInline.sandboxes.saving")) : props.have ? t("settingsInline.settings.save") : t("settingsInline.sandboxes.connect", { name: name() })}
        </button>
      </div>
    </form>
  );
}

/**
 * A built-in provider's fields replaced on its page, where it asks for more than its key: every field it needs typed
 * again, sent as one ([`packCredential`]). Its row says "Saved": nothing kept is ever shown again.
 */
function CredentialsRow(props: { setup: SetupField[]; save: (key: string) => Promise<Wrote> }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const [values, setValues] = createSignal<Record<string, string>>({});
  const [wrong, setWrong] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const cid = uid("bwc");
  const ready = () => credentialReady(props.setup, values());
  const start = () => {
    setValues({});
    setWrong("");
    setOpen(true);
  };
  const submit = async () => {
    if (busy() || !ready()) return;
    setBusy(true);
    try {
      const w = await props.save(packCredential(props.setup, values()));
      if (w === true) setOpen(false);
      else setWrong(typeof w === "string" && w ? w : t("settingsInline.settings.notSavedTryAgain"));
    } catch {
      setWrong(t("settingsInline.settings.couldntReachHubTryAgain"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <li>
      <button type="button" class="us-row" aria-haspopup="dialog" onClick={start}>
        <span class="us-row-t">
          <span class="us-row-n">{t("settings.sandboxes.credentials")}</span>
        </span>
        <span class="us-row-e">
          <span class="us-row-v">{t("settingsInline.form.saved")}</span>
          <Ic i="i-chev" class="ic s" />
        </span>
      </button>
      <KitSheet
        open={open()}
        title={t("settings.sandboxes.credentials")}
        class="bwcs"
        onClose={() => setOpen(false)}
        foot={
          <button type="button" class="u-btn pri" disabled={!ready()} aria-disabled={busy() ? "true" : undefined} aria-busy={busy() ? "true" : undefined} onClick={() => void submit()}>
            {t("settingsInline.settings.save")}
          </button>
        }
      >
        <For each={props.setup}>
          {(f, i) => (
            // Each field, then where it is found, tucked under it and named by it, as on the setup page.
            <SetupFieldInput
              class="bwc"
              f={f}
              id={`${cid}-${i()}`}
              value={values()[f.name] ?? ""}
              onInput={(v) => (setWrong(""), setValues({ ...values(), [f.name]: v }))}
              placeholder={f.placeholder}
              required={f.required}
            />
          )}
        </For>
        <Show when={wrong()}>
          <Said class="q why" role="alert" text={wrong()} />
        </Show>
      </KitSheet>
    </li>
  );
}

/** The area's own address under `#/settings/`: Places' part `sandboxes`. */
export const SANDBOXES = "places/sandboxes";

/**
 * How a target names provider `id` (crates/proto/src/targets.rs `names_provider`): `sandbox:<id>` alone, or one of a
 * list `sandbox:<id>,<id>,...`. Null for any other, and for `sandbox:auto`, which names none: it tries whichever are
 * left, so a provider's removal leaves it as it is.
 */
export function namesProvider(target: unknown, id: string): "alone" | "list" | null {
  const t = str(target).trim();
  if (!id || !t.startsWith("sandbox:") || t.slice(8).trim() === "auto") return null;
  const named = t.slice(8).split(",").map((x) => x.trim()).filter(Boolean);
  if (!named.includes(id)) return null;
  return named.length > 1 ? "list" : "alone";
}

/** One that starts runs on a provider (a project, its discussions, a role): its name as a person reads it, and whether it names the provider alone. */
export interface TargetUse {
  name: string;
  alone: boolean;
}

/** A role whose threads start on a provider. */
export type RoleUse = TargetUse;

/** Who uses a provider, by kind. */
export interface ProviderUses {
  /** Whether new runs start there, by it alone or as one of a list; false when they do not. */
  newRuns: "alone" | "list" | false;
  projects: TargetUse[];
  /** Projects whose new discussions start there (`Project.discussion_target`), by the project's name. */
  discussions: TargetUse[];
  roles: RoleUse[];
}

/**
 * Who starts runs on a provider (`sandbox_provider_gone` reaches each): where new runs start, each project that is
 * not archived (its runs and, apart, its discussions), and each role whose threads run there (`Role.target`), a
 * project's role only while its project is not archived. A role is "{Name} role", and a project's "{Name} role in
 * {Project}": names repeat across projects. A project's role whose project is not read yet is "in a project", never
 * taken for a workspace's role nor named by its id.
 */
export function providerUses(p: Row, defaultTarget: unknown, projects: Row[], roles: Row[] = []): ProviderUses {
  const id = str(p.id);
  const byId = new Map(projects.map((x) => [str(x.id), x]));
  const roleUses: RoleUse[] = [];
  for (const r of roles) {
    const how = namesProvider(r.target, id);
    if (!how) continue;
    const of = str((r.scope as Row | undefined)?.project);
    const project = of ? byId.get(of) : undefined;
    if (project?.state === "archived") continue;
    const name = t("settings.sandboxes.role", { roleCap: roleCap(str(r.name)) });
    const where = !of ? "" : str(project?.name) ? t("settings.sandboxes.in", { name: str(project?.name) }) : t("settings.sandboxes.project3");
    roleUses.push({ name: `${name}${where}`, alone: how === "alone" });
  }
  const live = projects.filter((x) => x.state !== "archived");
  const by = (field: "target" | "discussion_target"): TargetUse[] =>
    live.flatMap((x) => {
      const how = namesProvider(x[field], id);
      return how ? [{ name: str(x.name), alone: how === "alone" }] : [];
    });
  return { newRuns: namesProvider(defaultTarget, id) ?? false, projects: by("target"), discussions: by("discussion_target"), roles: roleUses };
}

/** Who uses a provider, as one list: "New runs" first, then its projects, their discussions, then its roles. */
export const usersList = (u: ProviderUses): string[] => [
  ...(u.newRuns ? [t("settings.sandboxes.newRuns")] : []),
  ...u.projects.map((x) => x.name),
  ...u.discussions.map((x) => t("settings.sandboxes.discussions", { name: x.name })),
  ...u.roles.map((r) => r.name),
];

/** Who starts runs on a provider, as one list ([`providerUses`] read as [`usersList`]). */
export function providerUsers(p: Row, defaultTarget: unknown, projects: Row[], roles: Row[] = []): string[] {
  return usersList(providerUses(p, defaultTarget, projects, roles));
}

/** A target that names no provider but tries whichever are left (`sandbox:auto`): it may start runs on any of them. */
const isAuto = (t: unknown): boolean => str(t).trim() === "sandbox:auto";

/**
 * Who starts runs on a provider, as its page's "Used by" says it (never its row, which says what runs there, nor its
 * removal, which reads only those that name it: [`providerUses`]): those that name it, then "Heavy jobs" when it takes
 * them, then those on `sandbox:auto`, which may start there, summed up in one part with "(auto)" so a workspace of many
 * projects stays one line ("11 projects (auto)"), on a provider that runs threads only, as `sandbox:auto` tries none
 * other. Archived projects, and roles of archived projects, are left out as they are there.
 */
export function providerDisplayUsers(p: Row, defaultTarget: unknown, projects: Row[], roles: Row[] = []): string[] {
  const named = usersList(providerUses(p, defaultTarget, projects, roles));
  const heavy = p.use_for_heavy_jobs === true ? [t("settings.sandboxes.heavyJobs")] : [];
  const byId = new Map(projects.map((x) => [str(x.id), x]));
  const live = projects.filter((x) => x.state !== "archived");
  const autoProjects = live.filter((x) => isAuto(x.target)).map((x) => str(x.name));
  const autoDiscussions = live.filter((x) => isAuto(x.discussion_target)).map((x) => str(x.name));
  const autoRoles: string[] = [];
  for (const r of roles) {
    if (!isAuto(r.target)) continue;
    const of = str((r.scope as Row | undefined)?.project);
    const project = of ? byId.get(of) : undefined;
    if (project?.state === "archived") continue;
    const where = !of ? "" : str(project?.name) ? t("settings.sandboxes.in", { name: str(project?.name) }) : t("settings.sandboxes.project3");
    autoRoles.push(t("settings.sandboxes.role2", { roleCap: roleCap(str(r.name)), where }));
  }
  const some = (list: string[], one: (x: string) => string, many: (n: number) => string): string[] =>
    list.length === 1 ? [one(list[0] ?? "")] : list.length > 1 ? [many(list.length)] : [];
  // `sandbox:auto` tries only providers that run threads (crates/proto/src/targets.rs `SandboxAuto`): one that runs
  // only jobs is never started on by it.
  const autoParts = !sandboxRunsThreads(p) ? [] : [
    ...(isAuto(defaultTarget) ? [t("settings.sandboxes.newRuns")] : []),
    ...some(autoProjects, (x) => x, (n) => t("settings.sandboxes.nProjects", { n })),
    ...some(autoDiscussions, (x) => t("settings.sandboxes.discussions2", { x }), (n) => t("settings.sandboxes.nDiscussions", { n })),
    ...some(autoRoles, (x) => x, (n) => t("settings.sandboxes.nRoles", { n })),
  ];
  return [...named, ...heavy, ...(autoParts.length ? [t("settings.sandboxes.auto", { autoParts: autoParts.join(nameComma()) })] : [])];
}

/**
 * What becomes of those that name a provider when it is removed (projects, their discussions, roles), as the label
 * before their names (`stopLine`'s "{note}: {names}"): one that names it in a list tries the rest of its list
 * (`chain_without`); one that names it alone keeps it, and fails, until a person chooses again. None moves by itself.
 */
export function goneNote(uses: TargetUse[]): string {
  const alone = uses.some((u) => u.alone);
  const listed = uses.some((u) => !u.alone);
  if (alone && listed) return t("settings.sandboxes.listsTryRestOthersFail");
  return alone ? t("settings.sandboxes.failUntilChooseAnotherPlace") : listed ? t("settings.sandboxes.tryRestTheirList") : "";
}

/**
 * How many are active on a provider now, as its page's "Used by" counts them with no one using it: its active sandboxes
 * (`count`, or the live list's running count, threads and jobs both) and its running jobs, the larger of the two. Its
 * row and removal count threads and jobs apart ([`providerRunningCounts`]).
 */
export const activeCount = (count: number, running?: unknown): number => Math.max(count, runningOf(running));

/**
 * The lead of "Remove {name}?": new runs that start there fail, or try the rest of the list that names it; else what is
 * active there stops; else, with nothing running, those that use it are listed below, and none stop.
 */
export function removeLead(u: ProviderUses, active: number): string {
  if (u.newRuns) return u.newRuns === "alone" ? RUNS_FAIL() : t("settings.sandboxes.newRunsTryRestList");
  if (active > 0) return t("settings.sandboxes.theseStop");
  return usersList(u).length ? t("settings.sandboxes.nothingRunsThereNowBut") : t("settings.places.nothingRunsThereNow");
}

/** A provider skipped for now, as its row and page say it (spec 7.12): failing (a fault) or cooling down. */
export function providerTrouble(j: Row | undefined): { word: string; line: string; fault?: boolean } | null {
  if (!j) return null;
  if (j.skipped_after_failures) {
    const n = Number(j.failures ?? 0);
    return { word: t("settings.sandboxes.failing"), fault: true, line: t("settings.sandboxes.rowNewJobsSkipNow", { v: n > 1 ? t("settings.sandboxes.errors", { n }) : t("settings.sandboxes.errors2") }) };
  }
  if (Number(j.cooling_s ?? 0) > 0) return { word: t("settings.sandboxes.coolingDown"), line: t("settings.sandboxes.ranOutCapacityNewJobs") };
  return null;
}

/** How the parts of a line are read aloud, and said as one string: drawn, they stand apart with no character between. */
const PART_SAID = ", ";

/**
 * The parts of a line or a value drawn apart (the copy floor: a gap between them, never a character), a screen
 * reader hearing a comma between each.
 */
function Parts(props: { parts: string[]; class?: string }): JSX.Element {
  return (
    <span class={props.class ? `sbx-parts ${props.class}` : "sbx-parts"}>
      {props.parts.map((t, i) => (
        <>
          {i > 0 ? <span class="u-sr">{PART_SAID}</span> : null}
          <span class="sbx-part">{t}</span>
        </>
      ))}
    </span>
  );
}

/** A chip on a row: its label in the quiet colour, then its value's parts, a gap between (read with a comma). */
function MetaChip(props: { chip: MetaChipWords }): JSX.Element {
  return (
    <Chip class="sbx-chip">
      <span class="u-sr">{PART_SAID}</span>
      <span class="sbx-chip-k">{props.chip.k}</span>
      {props.chip.parts.map((t) => (
        <>
          <span class="u-sr">{PART_SAID}</span>
          <span>{t}</span>
        </>
      ))}
    </Chip>
  );
}

/**
 * Whose work a provider runs, as a chip (`Access` and its words: "Personal & Home", "All projects, Personal & Home"):
 * only for one with a reach of its own. With none it serves every work, which needs no chip.
 */
export function accessChips(p: Row, name: { project: (id: string) => string; compartment: (id: string) => string }): MetaChipWords[] {
  const own = p.reach ? reachOf(p) : null;
  // A reach of its own that is everywhere narrows nothing: no chip, as with none.
  return own && !isEverywhere(own) ? [{ k: t("settingsInline.detailParts.access"), parts: [usedByWords(own, name)] }] : [];
}

/** A provider's line on the Providers page: its parts (or its one line), then its sizing as chips ([`sizeChips`]). */
function ProviderLine(props: { parts: string[]; text: string; chips: MetaChipWords[] }): JSX.Element {
  return (
    <span class="sbx-line">
      {props.parts.length ? <Parts parts={props.parts} /> : props.text}
      <Show when={props.chips.length}>
        <span class="sbx-chips">
          <For each={props.chips}>{(c) => <MetaChip chip={c} />}</For>
        </span>
      </Show>
    </span>
  );
}

/**
 * A provider's status in words (spec 7.12): its threads and jobs running now, each left out at zero, and "Nothing
 * running" for neither. Never projects, users or "active".
 */
export function providerStatusLine(threads: number, jobs: number): string {
  const one = t(threads === 1 ? "settings.sandboxes.threads.one" : "settings.sandboxes.threads.many", { threads });
  const j = t(jobs === 1 ? "settings.sandboxes.jobs.one" : "settings.sandboxes.jobs.many", { jobs });
  if (threads > 0 && jobs > 0) return t("settings.sandboxes.running2", { t: one, j });
  if (threads > 0) return t("settings.sandboxes.running3", { t: one });
  if (jobs > 0) return t("settings.sandboxes.running4", { j });
  return t("settings.sandboxes.nothingRunning");
}

/**
 * The same as counts to scan, those waiting there after them; none for nothing at all (its line says so). Its threads
 * are those whose sandbox is awake or being made (`thread_vms`), as "Capacity" counts them.
 */
export function statusParts(threads: number, jobs: number, queued: number): string[] {
  return [
    ...(threads > 0 ? [t(threads === 1 ? "settingsInline.places.threads3.one" : "settingsInline.places.threads3.many", { n: threads })] : []),
    ...(jobs > 0 ? [t(jobs === 1 ? "settings.sandboxes.jobs.one" : "settings.sandboxes.jobs.many", { jobs })] : []),
    ...(queued > 0 ? [t("settings.sandboxCaps.queued", { queued })] : []),
  ];
}

/**
 * A provider's threads and jobs running now: its jobs as the hub counts them (`running`), its threads as the hub counts
 * them (`threads_running`), else, from an older hub, the rest of its active sandboxes (`count`) once its jobs are taken.
 */
export function providerRunningCounts(p: Row, j: Row | undefined): { threads: number; jobs: number } {
  const jobs = runningOf(j?.running);
  if (j?.threads_running !== undefined && j?.threads_running !== null) return { threads: runningOf(j.threads_running), jobs };
  const count = p.count !== undefined && p.count !== null ? Math.max(0, Number(p.count) || 0) : 0;
  return { threads: Math.max(0, count - jobs), jobs };
}

/**
 * A provider's row on the list (spec 7.12): what runs there now ([`providerStatusLine`]), and at its end its rank among
 * several; or, while new jobs skip it, why, and that at its end.
 */
export function providerRow(p: Row, j: Row | undefined, rank: { at: number; of: number } | null, queued?: number): { line: string; parts: string[]; end: string; fault: boolean } {
  const trouble = providerTrouble(j);
  if (trouble) return { line: trouble.line, parts: [], end: trouble.word, fault: !!trouble.fault };
  const { threads, jobs } = providerRunningCounts(p, j);
  return { line: providerStatusLine(threads, jobs), parts: queued === undefined ? [] : statusParts(Math.max(threads, runningOf(j?.thread_vms)), jobs, queued), end: rank && rank.of > 1 ? rankWords(rank.at) : "", fault: false };
}

/**
 * Why Max at once holds jobs back, in a line, or nothing: jobs waiting that a provider has room for, and a Max at once
 * set below what the heavy-job providers run together (unlimited while one of them is).
 */
export const capNote = (now: JobsNow): string => {
  const held = now.cap_blocked ?? 0;
  const unlimitedTotal = isUnlimited(now.providers_max);
  const total = unlimitedTotal ? Infinity : Number(now.providers_max ?? 0);
  const said = unlimitedTotal ? "unlimited" : String(total);
  const below = now.max_set && !isUnlimited(now.max) && total > 0 && Number(now.max) < total;
  if (held > 0 && below) return t("settings.sandboxes.waitingProviderRoomBelowProvider", { held, said });
  if (held > 0) return t("settings.sandboxes.waitingProviderRoom", { held });
  if (below) return t("settings.sandboxes.belowProviderTotal", { said });
  return "";
};

/** The note beside "Jobs": running of the most at once, and those waiting. */
export const jobsNote = (now: { running: number; max: JobCap; queued: number }) =>
  isUnlimited(now.max) ? t("settings.sandboxes.jobsRunningUnlimitedQueued", { running: now.running, queued: now.queued }) : t("settings.sandboxes.jobsRunningQueued", { running: now.running, max: now.max, queued: now.queued });

/** A budget's use (spec 7.12): "{used} of {budget} minutes", and a word from half on. Empty without a budget. */
export function budgetWords(used: unknown, budget: unknown): { line: string; word: string; fault: boolean } {
  const b = Number(budget ?? 0);
  if (!b) return { line: "", word: "", fault: false };
  const u = Math.floor(Number(used ?? 0));
  const share = u / b;
  const word = share >= 1 ? t("settings.sandboxes.usedUp") : share >= 0.8 ? t("settings.sandboxes.nearlyUsedUp") : share >= 0.5 ? t("settings.sandboxes.overHalfUsed") : "";
  return { line: t("settings.sandboxes.minutes", { u: String(u), b: String(b) }), word, fault: share >= 1 };
}

/**
 * Whether a provider wakes a thread's sandbox again from its snapshot (`resume`; crates/proto/src/places.rs
 * `effective_capabilities`): every built-in provider but Modal does, a plugin says so in its capabilities. The hub's
 * `can_wake` on a listed sandbox is only this and "sleeping", so a running one never says it (hub/src/sandboxes.rs
 * `merged`).
 */
export function providerResumes(p: Row | null | undefined): boolean {
  if (!p) return false;
  const plugin = str(p.plugin);
  if (str(p.kind) === "integrated") return BUILT_IN.some(([id]) => id === plugin) && !NO_RESUME.has(plugin);
  return ((p.capabilities ?? null) as Row | null)?.resume === true;
}

/**
 * What stopping a sandbox costs (spec 7.12): a job's ends, and is erased when it was made without background snapshots;
 * a thread's on a provider that resumes sleeps until its thread needs it (and is stopped unasked); one on a provider
 * that does not is gone for good.
 */
export const stopLead = (s: Row, resumes: boolean): string =>
  str(s.kind) === "job" ? (stopErases(s) ? t("settings.sandboxes.jobNoSnapshotsStop") : t("settings.sandboxes.jobEnds")) : resumes ? t("settings.sandboxes.sleepsUntilThreadNeeds") : t("settings.sandboxes.cantWokenAgain");

/** Whether Stop erases it, as Destroy does: a job's sandbox kept with its background snapshots off (`snapshots: false`). */
export const stopErases = (s: Row): boolean => str(s.kind) === "job" && s.snapshots === false;

/** Whether Stop asks first: only a thread's sandbox on a provider that resumes it goes to sleep unasked. */
export const stopAsks = (s: Row, resumes: boolean): boolean => !(str(s.kind) === "thread" && resumes);

/** What destroying a sandbox costs (spec 7.12). */
export const destroyLead = (s: Row): string => (str(s.kind) === "job" ? t("settings.sandboxes.jobEndsUnsyncedWorkLost") : t("settings.sandboxes.unsyncedWorkLost"));

// ---------------------------------------------------------------------------------------------- the area's names

/**
 * The names the pages are titled by, as the area last read them: `sandboxesTitle` runs in the shell, outside the
 * area. A provider seen once keeps its name, so a page whose provider goes says so under its own name; one never seen
 * once the providers are read is "Not found". A sandbox is named as its list last named it.
 */
const [providerBook, setProviderBook] = createSignal<{ loaded: boolean; names: Map<string, string> }>({ loaded: false, names: new Map() }, { ownedWrite: true });
const [sandboxBook, setSandboxBook] = createSignal<Map<string, string>>(new Map(), { ownedWrite: true });
/** The rows a sandbox opens its page with, as its list last read them: the page reads it again by its id. */
const seen = new Map<string, Row>();
export function seenSandbox(provider: string, s: Row, label?: string): void {
  const key = `${provider}/${str(s.id)}`;
  const was = seen.get(key);
  const name = label || (isInternalName(s.name) ? "" : str(s.name)) || str(was?.label) || "";
  seen.set(key, { ...was, ...s, ...(name ? { label: name } : {}) });
  if (name && sandboxBook().get(key) !== name) setSandboxBook((m) => new Map(m).set(key, name));
}

/** The providers in the order new jobs try them, with the stand-in's beside them where a test set it. */
function useProviders() {
  const m = useModel();
  const list = useHeldOrder(createMemo(() => [...providersOf(m.workspace()), ...(standIn() ? standIn()! : [])]));
  createEffect(
    () => [!!m.workspace(), list().map((p) => `${str(p.id)}\u0001${str(p.name)}`).join("\u0002")] as const,
    ([loaded]) => noteProviders(list(), loaded),
  );
  return list;
}

/** The providers as read now, into the names pages are titled by: a name seen once stays. */
export function noteProviders(list: Row[], loaded: boolean): void {
  const was = providerBook();
  const names = new Map(was.names);
  for (const p of list) names.set(str(p.id), str(p.name));
  const nowLoaded = was.loaded || loaded;
  // Nothing new: the book stays the one it was, so nothing drawn over it is drawn again.
  if (nowLoaded === was.loaded && names.size === was.names.size && [...names].every(([k, v]) => was.names.get(k) === v)) return;
  setProviderBook({ loaded: nowLoaded, names });
}

/**
 * The providers the shell titles pages by, read whether or not the area is open (P1-1): the workspace row, read once
 * for the app's life, its providers noted into the book as they change. A page opened by its address (a provider's
 * own, Back to it, a search's find) is named before the area itself has drawn.
 */
const providerRows = shared(() => {
  const ws = useRowsLoaded("workspace", () => ({ kind: "workspace" }));
  // Keyed on a memo of a string: an effect's apply runs on every run of its source (Solid 2.0 effects never compare),
  // and a book written anew at each status event draws every list over it again (a focused find re-mounted).
  const key = createMemo(() => `${ws.loaded()}\u0003${providersOf(ws.rows()[0]).map((p) => `${str(p.id)}\u0001${str(p.name)}`).join("\u0002")}`);
  createEffect(key, () => noteProviders(providersOf(untrack(ws.rows)[0]), untrack(ws.loaded)));
  return ws;
});

/**
 * Every role, read once for the app's life and shared by every provider's row and page: a role whose threads run on a
 * provider uses it (`Role.target`), counted with the projects that do, never read again per provider.
 */
const roleRows = shared(() => useRows("role", () => ({ kind: "role" })));

/** Who uses a provider now, as the rows and the page read it: where new runs start, the projects and the roles. */
const usesOf = (m: ReturnType<typeof useModel>, p: Row) => providerUses(p, m.workspace()?.default_target, m.projects(), roleRows()());

/** Who uses a provider as its page's "Used by" says it, `sandbox:auto` and heavy jobs too ([`providerDisplayUsers`]). */
const displayUsersOf = (m: ReturnType<typeof useModel>, p: Row) => providerDisplayUsers(p, m.workspace()?.default_target, m.projects(), roleRows()());

/** Sends the providers' order, shown at once on every page of the area (`sandbox_provider.reorder`). */
const putOrder = (ids: string[]): Promise<Wrote> =>
  holdOrder(ids, () => {
    return wrote("sandbox_provider.reorder", { providers: ids }, t("settingsInline.sandboxes.notMoved"));
  });

/** Whether the hub holds sandboxes to limits on them all, on threads' and on jobs' (else jobs' alone, as before). */
const capacity = () => hasFeature("sandbox_capacity_limits");

/**
 * Threads waiting in the queue for a cloud sandbox to have room, in all and for each provider alone
 * (`Capacity::Sandbox`): said beside the jobs waiting (`queued`). Read only where the hub makes such waits.
 */
function useWaiting(now: () => JobsNow | null) {
  const entries = useRows("queue_entry", () => (capacity() ? { kind: "queue_entry" } : null));
  const threads = createMemo(() => entries().filter((e) => (e.waits_for as Row | undefined)?.kind === "sandbox"));
  return {
    all: () => threads().length + runningOf(now()?.queued),
    at: (id: string) => threads().filter((e) => str((e.waits_for as Row).provider) === id).length + runningOf(now()?.providers.find((j) => str(j.id) === id)?.queued),
  };
}

/** What the area's own page holds, as Places leads to it: jobs' limits alone on a hub with no others. */
const areaWords = () => (capacity() ? t("settings.sandboxes.providersCapacity") : t("settings.sandboxes.providersJobs"));

/** The queue, every project's: what waits here waits whatever its project. */
const openQueue = () => {
  setEverywhere(true);
  goTo({ project: null, screen: { kind: "queue" } });
};

/** Whether a path under `places/sandboxes` is an integration's Agent-Managed servers (`managed/<integration>`). */
export const isManagedPath = (path: string[]): boolean => path[0] === "managed" && path.length === 2 && !!path[1];

/** A page's name by its path under `places/sandboxes`. */
export function sandboxesTitle(path: string[]): string {
  providerRows();
  const [a, b, c, ...rest] = path;
  if (!a) return t("settings.sandboxes.cloudSandboxes");
  // An integration's Agent-Managed servers (`managed/<integration>`).
  if (a === "managed") return isManagedPath(path) ? managedTitle(b!) : notFound();
  if (a === "add") {
    if (!b) return t("settings.sandboxes.addCloudSandboxes");
    if (b === "attach") return rest.length ? notFound() : t("settings.sandboxes.attachPlugin");
    return c ? notFound() : sandboxStepTitle(b);
  }
  if (c) return notFound();
  const book = providerBook();
  const name = book.names.get(a) ?? (book.loaded ? notFound() : t("settingsInline.places.provider"));
  if (!b || name === notFound()) return name;
  return sandboxBook().get(`${a}/${b}`) || t("settings.sandboxes.sandbox2");
}

/**
 * The page above one of these: one step up its path, unless that names no page of its own. "Attach a plugin" with its
 * choice made (`add/attach/<plugin>`, `add/attach/folder`) is that page still, never one under itself, and no page is
 * named `managed`: an integration's servers stand under the list.
 */
export function sandboxesUp(path: string[]): string[] {
  if (path[0] === "add" && path[1] === "attach") return ["add"];
  return path[0] === "managed" ? [] : path.slice(0, -1);
}

/** A list or a table: the list of providers and a provider's page (its Active table) take the wide measure (ruling 25). */
export function sandboxesWide(path: string[]): boolean {
  return !path.length || (path.length === 1 && path[0] !== "add" && path[0] !== "managed") || isManagedPath(path);
}

/** What the search of Settings finds here, by its path under the places area. */
export function sandboxesIndex(): Array<{ words: string; name: string; path: string[] }> {
  providerRows();
  const routing = hasFeature("sandbox_provider_pinned_only") ? " pinned only routing reserve" : "";
  return [
    { words: `cloud sandboxes providers capacity jobs threads max at once overflow budget${routing}`, name: "Cloud sandboxes", path: ["sandboxes"] },
    { words: "add cloud sandboxes provider plugin attach create spec", name: "Add cloud sandboxes", path: ["sandboxes", "add"] },
    ...integratedNames().map((e) => ({ words: `${str(e.name)} ${str(e.id)} api key set up connect`, name: str(e.name) || str(e.id), path: ["sandboxes", "add", integratedSlug(str(e.id))] })),
    { words: "attach a plugin folder", name: "Attach a plugin", path: ["sandboxes", "add", "attach"] },
    ...[...providerBook().names].map(([id, name]) => ({ words: `${name} provider sandbox${routing}`, name, path: ["sandboxes", id] })),
    ...managedIndex(),
  ];
}

/** Opens a page of the area: its path under `places/sandboxes`. */
const toSandboxes = (go: GoTo, ...path: string[]) => go("places", ["sandboxes", ...path]);

// ---------------------------------------------------------------------------------------------- Places' section

/**
 * Places' section "Cloud sandboxes" (spec 7.12, Places): each provider, leading to its page, and after them, in a list
 * of its own, "Providers and capacity", leading to the area. Places' row counts none of it.
 */
export function SandboxesSection(props: { go: GoTo }): JSX.Element {
  const m = useModel();
  const list = useProviders();
  const { name } = useReachRows();
  const live = useJobsNow(() => list().length > 0);
  const now = () => (standIn() ? standInNow(list().map((p) => str(p.id))) : live.now());
  const jobsOf = (id: string) => now()?.providers.find((j) => str(j.id) === id);
  // Nothing under a provider's name until the first read is back: never a count from the provider's own guess first.
  const ready = () => Boolean(standIn()) || live.loaded();
  const pinned = usePinned(list);
  const waiting = useWaiting(now);
  const order = useRowOrder(() => list().map((p) => str(p.id)), putOrder, rankWords);
  return (
    <LSection find="Cloud sandboxes" name={t("settings.sandboxes.cloudSandboxes")} class="sbxs" action={capacity() && waiting.all() > 0 ? { label: t("settings.sandboxes.viewQueue"), onPress: openQueue } : undefined}>
      <Show when={list().length || hasManaged()}>
        <LRows label={t("settings.sandboxes.cloudSandboxes")} class={order.list()}>
          <For each={list()} keyed={(p) => str(p.id)}>
            {(p, i) => {
              const id = str(untrack(p).id);
              const grip = order.grip(id, () => str(p().name));
              const aside = pinned.at(p);
              const row = () => providerRow(p(), jobsOf(str(p().id)), aside.on() ? null : { at: order.at(id, i()), of: list().length }, capacity() ? waiting.at(id) : undefined);
              // What runs there, then its Access chip (Thread Mobility S3). Held, every row says where it would stand.
              return (
                <LRow
                  name={str(p().name)}
                  line={<ProviderLine parts={ready() ? row().parts : []} text={ready() ? row().line : ""} chips={accessChips(p(), name)} />}
                  value={order.lifted() ? rankWords(order.at(id, i())) : row().end || (aside.on() ? <Parts class="sbx-aside" parts={asideParts(aside.left())} /> : undefined)}
                  fault={!order.lifted() && row().fault}
                  class={order.cls(id)}
                  data={{ "data-provider": id }}
                  grip={grip}
                  onOpen={() => toSandboxes(props.go, str(p().id))}
                />
              );
            }}
          </For>
          {/* Each integration with Agent-Managed servers attached now; none at all while there are none. */}
          <ManagedRows go={props.go} />
        </LRows>
      </Show>
      {/* A way into a page, no provider: a list of its own, on the section's edge. */}
      <LRows label={t("settings.sandboxes.allCloudSandboxes")}>
        <LRow name={areaWords()} line={list().length ? undefined : t("settings.places.noneYet")} onOpen={() => toSandboxes(props.go)} />
      </LRows>
    </LSection>
  );
}

// ---------------------------------------------------------------------------------------------- the area

/** Cloud sandboxes, from the part of the address under `places/sandboxes`. Only a change of page draws another. */
export function SandboxesArea(props: AreaProps): JSX.Element {
  const list = useProviders();
  const at = createMemo(() => props.path.join("\u0001"));
  const draw = (key: string): JSX.Element => {
    const [a, b, c] = key ? key.split("\u0001") : [];
    if (!a) return <SandboxesPage go={props.go} />;
    if (a === "managed") return b && !c ? <ManagedPage integration={b} go={props.go} /> : <LEmpty text={t("settings.sandboxes.pageNoLongerHere")} />;
    if (a === "add") {
      if (!b) return <AddPage go={props.go} />;
      // "Attach a plugin" and what it opens under it (a plugin the hub found, another folder): the app's one form,
      // with that plugin or "Another folder" picked.
      if (b === "attach") return <AttachPage go={props.go} pick={attachPick(["add", b, c ?? ""])} />;
      // A built-in provider's setup by its slug (`boat`, `modal`).
      return <IntegratedPage go={props.go} slug={b} />;
    }
    return (
      <Show when={list().find((p) => str(p.id) === a)} fallback={<LEmpty text={t("settings.sandboxes.providerNoLongerHere")} />}>
        {(p) => (b ? <SandboxPage provider={p()} id={b} go={props.go} /> : <ProviderPage provider={p()} go={props.go} />)}
      </Show>
    );
  };
  return (
    <div class="sbxa" data-page={props.path[0] ?? ""}>
      {(() => {
        const key = at();
        return untrack(() => draw(key));
      })()}
    </div>
  );
}

/** The page "Cloud sandboxes": the providers in their order, and the jobs they run at once. */
function SandboxesPage(props: { go: GoTo }): JSX.Element {
  const list = useProviders();
  const live = useJobsNow(() => list().length > 0);
  const now = () => (standIn() ? standInNow(list().map((p) => str(p.id))) : live.now());
  const jobsOf = (id: string) => now()?.providers.find((j) => str(j.id) === id);
  // As on Places: a provider's status waits for the first read, its chips do not.
  const ready = () => Boolean(standIn()) || live.loaded();
  const integrated = useIntegrated();
  const { name } = useReachRows();
  const m = useModel();
  const pinned = usePinned(list);
  const waiting = useWaiting(now);
  const order = useRowOrder(() => list().map((p) => str(p.id)), putOrder, rankWords);
  // The limits across every provider, as the workspace keeps them.
  const own = (): Caps => {
    const set = (m.workspace()?.sandbox_jobs as Row | undefined) ?? {};
    return { sandboxes: capOf(set.sandboxes_at_once), jobs: capOf(set.at_once), threads: capOf(set.threads_at_once) };
  };
  const setCaps = async (to: Caps): Promise<Wrote> => {
    const w = await wrote("sandbox_provider.reorder", capArgs(to, { sandboxes: "sandboxes_at_once", jobs: "jobs_at_once", threads: "threads_at_once" }), t("settingsInline.settings.notSaved"));
    if (w === true) await live.load();
    return w;
  };
  return (
    <LPage label={t("settings.sandboxes.cloudSandboxes")}>
        <LSection find="Providers" name={t("settings.sandboxes.providers")} action={{ label: t("settings.sandboxes.addCloudSandboxes"), add: true, onPress: () => toSandboxes(props.go, "add") }}>
          <Show when={list().length || hasManaged()} fallback={<LEmpty text={t("settings.places.noneYet")} />}>
            <LRows label={t("settings.sandboxes.providers")} class={order.list()}>
              <For each={list()} keyed={(p) => str(p.id)}>
                {(p, i) => {
                  const id = str(untrack(p).id);
                  const grip = order.grip(id, () => str(p().name));
                  const aside = pinned.at(p);
                  const row = () => providerRow(p(), jobsOf(str(p().id)), aside.on() ? null : { at: order.at(id, i()), of: list().length }, capacity() ? waiting.at(id) : undefined);
                  // Its max job size and GPUs as chips after its status: the job ceilings at a glance (never a thread's).
                  const chips = () => [...sizeChips(p(), integrated(), hasFeature("sandbox_screens")), ...accessChips(p(), name)];
                  return (
                    <LRow
                      name={str(p().name)}
                      line={<ProviderLine parts={ready() ? row().parts : []} text={ready() ? row().line : ""} chips={chips()} />}
                      value={order.lifted() ? rankWords(order.at(id, i())) : row().end || (aside.on() ? <Parts class="sbx-aside" parts={asideParts(aside.left())} /> : undefined)}
                      fault={!order.lifted() && row().fault}
                      class={order.cls(id)}
                      data={{ "data-provider": id }}
                      grip={grip}
                      onOpen={() => toSandboxes(props.go, str(p().id))}
                    />
                  );
                }}
              </For>
              <ManagedRows go={props.go} />
            </LRows>
          </Show>
        </LSection>
        <Show when={capacity() && list().length ? now() : null}>
          {(j) => (
            <CapacitySection
              own={own()}
              jobsDefault={j().hub_max}
              live={{ sandboxes: runningOf(j().live_sandboxes), jobs: runningOf(j().running), threads: runningOf(j().thread_vms) }}
              scope={list().length > 1 ? t("settings.sandboxes.allProviders") : undefined}
              note={<Parts parts={capacityParts(runningOf(j().live_sandboxes), own().sandboxes ?? UNLIMITED, waiting.all())} />}
              onQueue={waiting.all() > 0 ? openQueue : undefined}
              write={setCaps}
            />
          )}
        </Show>
        {/* With none, no "Jobs" (spec 7.12). On a hub that limits sandboxes, "Capacity" above holds jobs' limit too. */}
        <Show when={list().length && !capacity() ? now() : null}>
          {(j) => (
            <LSection find="Jobs" name={t("settings.sandboxes.jobs2")} note={jobsNote(j())} class="sbxj">
              <LRows label={t("settings.sandboxes.jobs2")}>
                {/* Off again is the default again (0), never a number of its own; the floor when the default is unlimited too. */}
                <LSwitch
                  find="Unlimited" name={t("settings.sandboxes.unlimited")}
                  line={!j().max_set && isUnlimited(j().max) ? t("settings.sandboxes.unlimitedProvider") : list().length > 1 ? t("settings.sandboxes.allProviders") : undefined}
                  checked={isUnlimited(j().max)}
                  refused={t("settingsInline.settings.notSaved")}
                  onChange={async (on) => {
                    const w = await wrote("sandbox_provider.reorder", { jobs_at_once: on ? jobsAtOnceOn(j().hub_max) : jobsAtOnceOff(j().hub_max) }, t("settingsInline.settings.notSaved"));
                    // The switch reads the polled count: read it again before it lets go, so it never shows the old one.
                    if (w === true) await live.load();
                    return w;
                  }}
                />
                <Show when={!isUnlimited(j().max)}>
                  <HeldCount
                    name={t("settings.sandboxes.maxOnce")}
                    saved={Number(j().max)}
                    min={1}
                    max={JOBS_MOST}
                    refused={t("settingsInline.settings.notSaved")}
                    // Its scope is said once, by Unlimited above ("All providers"). An unlimited default is said once,
                    // by the cap note ("Below provider total (unlimited)"). Tokens, never prose; no mid-dot (the copy floor);
                    // a part after the first starts lower case ("Default 16, below provider total (11)").
                    line={[j().max_set && j().max !== j().hub_max && !isUnlimited(j().hub_max) ? t("settings.sandboxes.default2", { hubMax: j().hub_max }) : "", capNote(j())].filter(Boolean).map((s, i) => (i ? s.charAt(0).toLowerCase() + s.slice(1) : s)).join(nameComma()) || undefined}
                    // The default again is no number of its own: sent as 0, as main's blank box did.
                    write={async (n) => {
                      const w = await wrote("sandbox_provider.reorder", { jobs_at_once: n === j().hub_max ? 0 : n }, t("settingsInline.settings.notSaved"));
                      if (w === true) await live.load();
                      return w;
                    }}
                  />
                </Show>
              </LRows>
            </LSection>
          )}
        </Show>
    </LPage>
  );
}

/**
 * The built-in providers the hub offers (`places.list`): each one's name, setup fields, dashboard, how its key is
 * checked, and the sizes and GPUs it has. Read as a page that shows them opens, into the area's one book.
 */
function useIntegrated() {
  onSettled(() => {
    // A read refused in a reload's first moments (before the hub answers) is asked again, a little later each time,
    // before the list is said to be none: never a page left without its providers' sizes until it opens again.
    let alive = true;
    let tries = 0;
    let again: ReturnType<typeof setTimeout> | undefined;
    const load = () =>
      void read<Row>("places.list")
        .then((a) => alive && setIntegratedBook({ loaded: true, list: ((a.integrated_sandbox_providers as Row[] | undefined) ?? []).filter(Boolean) }))
        .catch(() => {
          if (!alive) return;
          if (++tries < INTEGRATED_TRIES) again = setTimeout(load, 500 * tries);
          else setIntegratedBook((b) => ({ ...b, loaded: true }));
        });
    load();
    return () => ((alive = false), clearTimeout(again));
  });
  return () => integratedBook().list;
}

/** How many times the built-in providers' list is asked for before it is said to be none. */
export const INTEGRATED_TRIES = 6;

/** The page "Add cloud sandboxes": a built-in provider, a plugin (made with an agent, attached, its spec), or a machine instead. */
function AddPage(props: { go: GoTo }): JSX.Element {
  const m = useModel();
  const integrated = useIntegrated();
  return (
    <LPage label={t("settings.sandboxes.addCloudSandboxes")}>
      <LSection find="Providers" name={t("settings.sandboxes.providers")}>
        <Show when={integrated().length} fallback={<LEmpty text={integratedBook().loaded ? t("settingsInline.projectPage.none") : t("settings.sandboxes.loadingProviders")} />}>
          <LRows label={t("settings.sandboxes.providers")}>
            <For each={integrated()} keyed={(e) => str(e.id)}>
              {(e) => {
                const id = () => str(e().id);
                const have = () => addedOf(m.workspace(), id());
                // Its GPUs, its Macs and what else its sandboxes may be: the facts that tell providers apart before one is
                // set up, as Attach a plugin says them.
                const chips = (): MetaChipWords[] => capabilityChips(e().resources, e().capabilities, hasFeature("sandbox_screens"));
                return (
                  <LRow
                    name={str(e().name) || id()}
                    line={chips().length ? <ProviderLine parts={[]} text="" chips={chips()} /> : undefined}
                    value={have() ? t("settingsInline.devices.connected") : undefined}
                    onOpen={() => {
                      const kept = have();
                      if (kept) toSandboxes(props.go, str(kept.id));
                      else toSandboxes(props.go, "add", integratedSlug(id()));
                    }}
                  />
                );
              }}
            </For>
          </LRows>
        </Show>
      </LSection>
      <LSection find="Plugins" name={t("settings.sandboxes.plugins")}>
        <LRows label={t("settings.sandboxes.plugins")}>
          <li class="sbwa">
            <BuildWithAgent label={t("settings.sandboxes.createPluginAgent")} sub={t("settings.sandboxes.agentBuildsChecks")} class="us-row asr" brief={() => newSandboxPlugin(spec)} close={leaveSettings} />
          </li>
          <LRow find="Attach a plugin" name={t("settings.sandboxes.attachPlugin")} line={t("settings.sandboxes.oneBuiltCheckedBeforeAdded")} onOpen={() => toSandboxes(props.go, "add", "attach")} />
          <LRow
            find="Plugin spec" name={t("settings.sandboxes.pluginSpec")}
            end={
              <button type="button" class="u-btn" onClick={downloadSpec}>
                <Ic i="i-dl" class="ic s" />
                {t("settings.updates.download")}
              </button>
            }
          />
        </LRows>
      </LSection>
      <LSection find="Machines" name={t("settingsInline.updates.machines3")}>
        <LRows label={t("settingsInline.updates.machines3")}>
          <LRow find="Add a machine instead" name={t("settings.sandboxes.addMachineInstead")} onOpen={() => props.go("places", ["add"])} />
        </LRows>
      </LSection>
    </LPage>
  );
}

/** How long a page waits for the workspace row to name a provider its send added (the hub batches rows, 100 ms). */
export const NEW_ROW_MS = 5000;

/** The provider a send added: the first the workspace names that was not among the ids it held just before the send. */
export function newProvider(list: Row[], before: ReadonlySet<string>): Row | undefined {
  return list.find((p) => !before.has(str(p.id)));
}

/**
 * A page that ends on the provider its send added (a built-in provider's form, "Attach a plugin"). `mark()` just before the send
 * takes the snapshot; `wait()` once the hub took it watches the workspace until the new row comes, whether the row came
 * before the answer or after it (P2-4), then says so and opens its page. Past `NEW_ROW_MS` it opens the list instead.
 * Nothing moves a member who has left the page.
 */
function useNewProvider(props: { go: GoTo; said: (name: string) => string }) {
  const m = useModel();
  let alive = true;
  let before: Set<string> | null = null;
  let ended = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const [waiting, setWaiting] = createSignal(false, { ownedWrite: true });
  onCleanup(() => {
    alive = false;
    clearTimeout(timer);
  });
  const end = (to: Row | null) => {
    if (ended || !alive) return;
    ended = true;
    clearTimeout(timer);
    if (!to) return void toSandboxes(props.go);
    toast(props.said(str(to.name)));
    toSandboxes(props.go, str(to.id));
  };
  createEffect(
    () => (waiting() && before ? (newProvider(providersOf(m.workspace()), before) ?? null) : null),
    (row) => void (row && end(row)),
  );
  return {
    mark: () => void (before = new Set(providersOf(m.workspace()).map((p) => str(p.id)))),
    wait: () => {
      if (!alive) return;
      // No snapshot from before the send (its form never said): the providers now, so a row come already is missed and
      // the list opens, rather than an old provider taken for the new one.
      before ??= new Set(providersOf(m.workspace()).map((p) => str(p.id)));
      setWaiting(true);
      timer = setTimeout(() => end(null), NEW_ROW_MS);
    },
    alive: () => alive,
  };
}

/**
 * A built-in provider's setup as a page (`add/<slug>`): once connected it ends on the new provider's page; set up
 * already, its save ends on that page too.
 */
function IntegratedPage(props: { go: GoTo; slug: string }): JSX.Element {
  const m = useModel();
  const integrated = useIntegrated();
  const entry = () => integrated().find((e) => integratedSlug(str(e.id)) === props.slug);
  const have = () => {
    const e = entry();
    return e ? addedOf(m.workspace(), str(e.id)) : undefined;
  };
  const added = useNewProvider({ go: props.go, said: (name) => t("settingsInline.sandboxes.connected", { name: name || t("settings.sandboxes.provider") }) });
  // Whether it was kept already when the form was sent: then the save ends on its page, and nothing was connected.
  let had: Row | undefined;
  const done = () => {
    if (!added.alive()) return;
    if (had) return toSandboxes(props.go, str(had.id));
    added.wait();
  };
  return (
    <LPage label={sandboxStepTitle(props.slug)}>
      <Show when={entry()} fallback={<LEmpty text={integratedBook().loaded ? notFound() : t("settings.updates.loading")} />}>
        {(e) => <IntegratedProviderSheet have={have()} entry={e()} done={done} onSend={() => ((had = have()), added.mark())} />}
      </Show>
    </LPage>
  );
}

/** What `add/attach/<plugin>` and `add/attach/folder` pick in "Attach a plugin": that plugin, or another folder. */
export function attachPick(path: string[]): { plugin: string } | { folder: true } | null {
  const [a, b, c] = path;
  if (a !== "add" || b !== "attach" || !c) return null;
  return c === "folder" ? { folder: true } : { plugin: c };
}

/**
 * "Attach a plugin" as a page: the app's own form (`AttachPlugin.tsx`, which takes no choice of its own), with the
 * plugin its address names, or "Another folder", picked as the member would pick it. It ends on the new provider's
 * page with "{name} attached", or on the list where the hub has not named it in time; its Cancel goes back to "Add
 * cloud sandboxes".
 */
function AttachPage(props: { go: GoTo; pick: { plugin: string } | { folder: true } | null }): JSX.Element {
  const added = useNewProvider({ go: props.go, said: (name) => t("settings.sandboxes.attached", { name: name || t("settings.sandboxes.plugin") }) });
  let marker: HTMLSpanElement | undefined;
  let cancelled = false;
  onSettled(() => {
    const scope = marker?.parentElement;
    if (!scope) return;
    // Sending is the form's own: its submit, seen first here, is when the snapshot is taken.
    const sent = () => added.mark();
    const pressed = (e: Event) => void ((e.target as Element | null)?.closest("button")?.textContent?.trim() === t("settingsInline.form.cancel") && (cancelled = true));
    scope.addEventListener("submit", sent, true);
    scope.addEventListener("click", pressed, true);
    let watch: MutationObserver | undefined;
    let stop: ReturnType<typeof setTimeout> | undefined;
    const pick = props.pick;
    if (pick) {
      // The plugin by its id, as the hub lists it: the form's choices are by folder.
      const want = "folder" in pick ? Promise.resolve("") : read<Row>("plugins.available", { kind: "sandbox" }).then((a) => str(((a.plugins as Row[] | undefined) ?? []).find((p) => str(p.id) === pick.plugin)?.path) || null).catch(() => null);
      void want.then((path) => {
        if (path === null || !scope.isConnected) return;
        const tryPick = () => {
          const radio = scope.querySelector<HTMLInputElement>(`input[type="radio"][value="${CSS.escape(path)}"]`);
          if (!radio) return false;
          if (!radio.checked) radio.click();
          return true;
        };
        if (tryPick()) return;
        watch = new MutationObserver(() => void (tryPick() && watch?.disconnect()));
        watch.observe(scope, { childList: true, subtree: true });
        stop = setTimeout(() => watch?.disconnect(), NEW_ROW_MS);
      });
    }
    return () => {
      scope.removeEventListener("submit", sent, true);
      scope.removeEventListener("click", pressed, true);
      watch?.disconnect();
      clearTimeout(stop);
    };
  });
  const done = () => {
    if (!added.alive()) return;
    if (cancelled) return toSandboxes(props.go, "add");
    added.wait();
  };
  return (
    <LPage label={t("settings.sandboxes.attachPlugin")}>
      <AttachPlugin kind="sandbox" done={done} />
      {/* Last, so it parts nothing: the form's column, where its choices are picked and its send is seen. */}
      <span hidden ref={(el) => (marker = el)} />
    </LPage>
  );
}

/** A budget typed in a text: blank (or 0) is none; else whole minutes up to the most. "" when nothing is wrong. */
export function budgetProblem(v: string, label: string): string {
  return "bad" in wholeIn(v, 0, MINUTES_MOST, 0) ? t("settings.sandboxes.minutes0BlankNoBudget", { label, minutesMost: String(MINUTES_MOST) }) : "";
}

/** A provider's page: "Provider", "Active", "Warm bases", "Jobs", "Budget", and "Remove {name}" last. */
function ProviderPage(props: { provider: Row; go: GoTo }): JSX.Element {
  const m = useModel();
  const p = () => props.provider;
  const id = () => str(p().id);
  const list = useProviders();
  const at = () => list().findIndex((x) => str(x.id) === id());
  const live = useJobsNow();
  const jobs = () => (standIn() ? standInNow(list().map((x) => str(x.id))) : live.now())?.providers.find((j) => str(j.id) === id());
  const limits = () => limitsOf(m.workspace(), id());
  const uses = () => usesOf(m, p());
  // Set aside for the jobs that name it (`sandbox_provider_pinned_only`), and until when.
  const pinned = usePinned(list);
  const { on: aside, left } = pinned.at(p);
  // What becomes of the jobs that name none: another provider takes them; or they wait, for the first whose time is up;
  // or, with no such time, they fail (`Pick::Never`, crates/hub/src/placement.rs).
  const elsewhere = createMemo(() => list().some((x) => str(x.id) !== id() && x.use_for_heavy_jobs === true && !pinned.on(x)));
  const waits = createMemo(() => list().some((x) => !!pinned.left(x)));
  // Its choices are made again only as one of them changes, never as the time moves on: an open menu keeps its place.
  const resets = createMemo(() => (left() ? dayClock(Number(limits().pinned_until), pinned.now()) : ""));
  const resetOptions = createMemo(() => autoResetChoices(resets()));
  const displayUsers = () => displayUsersOf(m, p());
  const trouble = () => providerTrouble(jobs());
  const F = () => fieldsOf(p());
  const listed = () => F().live_sandboxes || sandboxRunsThreads(p());
  // What a heavy job here may be (threads always run at its base size): its sizes and GPUs, and the member's ceiling.
  const integrated = useIntegrated();
  const res = () => effectiveResources(p(), integrated());
  const sizing = () => sizingOf(p());
  const gpus = () => supportsGpus(p(), integrated());
  const mac = () => res().macos;
  // Windows, and what its sandboxes may be: only on a hub that has their screens.
  const offered = () => hasFeature("sandbox_screens");
  const windows = () => (offered() ? res().windows : undefined);
  const supports = () => (offered() ? supportsWords(res(), hasScreens(p(), integrated())) : []);
  // A built-in provider that asks for more than its key: every field it needs, replaced together.
  const setup = () => (str(p().kind) === "integrated" ? setupOf(integrated().find((e) => str(e.id) === str(p().plugin))) : []);
  // Behind a provider that takes heavy jobs: only then may it take their overflow, said and set here.
  const behind = () => behindHeavy(list(), at());
  const removing = useAct(() => t("settingsInline.places.notRemoved"), (r) => hubWords(r, t("settingsInline.places.notRemoved")));
  const [asking, setAsking] = createSignal(false);
  let alive = true;
  onCleanup(() => void (alive = false));
  const update = (args: Row, fallback = t("settingsInline.form.notChanged")) => wrote("sandbox_provider.update", { provider: id(), ...args }, fallback);
  // Its jobs at once, then its jobs line read again, so the note under "Jobs" says what was just saved.
  const setJobs = async (to: JobCap): Promise<Wrote> => {
    const w = await update({ max_jobs: to }, t("settingsInline.settings.notSaved"));
    if (w === true) await live.load();
    return w;
  };
  // Priority: its rank among several, moved there in one step (`sandbox_provider.reorder`).
  const rankTo = (to: number): Promise<Wrote> => {
    const ids = list().map((x) => str(x.id));
    const from = ids.indexOf(id());
    if (from < 0 || to === from) return Promise.resolve(true);
    ids.splice(from, 1);
    ids.splice(to, 0, id());
    return putOrder(ids);
  };
  // How many of its sandboxes run at once, and of those jobs' and threads' (`sandbox_capacity_limits`).
  const waiting = useWaiting(() => (standIn() ? standInNow(list().map((x) => str(x.id))) : live.now()));
  const own = (): Caps => ({ sandboxes: capOf(limits().max_sandboxes), jobs: capOf(limits().max_jobs), threads: capOf(limits().max_threads) });
  const setCaps = async (to: Caps): Promise<Wrote> => {
    const w = await update(capArgs(to, { sandboxes: "max_sandboxes", jobs: "max_jobs", threads: "max_threads" }), t("settingsInline.settings.notSaved"));
    if (w === true) await live.load();
    return w;
  };
  // What "Jobs" holds beside its limit: with none of it, no such section under "Capacity".
  const jobRows = () => behind() || (res().sizes ?? []).length > 0 || !!res().max_vcpu || !!res().max_ram_gb || gpus() || !!mac() || !!windows();
  const count = () => (p().count !== undefined && p().count !== null ? Number(p().count) : 0);
  // What runs, as the live list last counted it (every viewport the same, whenever the provider's own count comes),
  // else the provider's count.
  const [listRunning, setListRunning] = createSignal<number | null>(null, { ownedWrite: true });
  const [listOther, setListOther] = createSignal(0, { ownedWrite: true });
  const [listCapped, setListCapped] = createSignal(false, { ownedWrite: true });
  const runningNow = () => listRunning() ?? count();
  // Being made or woken here and not listed yet: "Active" says them, as "Capacity" counts them.
  const starting = () => (capacity() ? startingOf(jobs()?.live_sandboxes, listRunning(), listOther(), listCapped()) : 0);
  // How many are active, for "Used by" with no one using it ([`activeCount`]): what the live list runs, or its running jobs, the larger.
  const activeNow = () => activeCount(runningNow(), jobs()?.running);
  // What stops with it (spec 7.12): its threads and its jobs, the projects whose runs or new discussions start there,
  // and the roles whose threads do, each with what becomes of it (`sandbox_provider_gone`).
  // What runs there as its row says it ([`providerRunningCounts`]): the removal's lead and its list count the same.
  const removingNow = () => {
    const { threads, jobs: running } = providerRunningCounts(p(), jobs());
    return threads + running;
  };
  const stops = (): Stops => {
    const running = providerRunningCounts(p(), jobs());
    const { projects, discussions, roles } = uses();
    return {
      groups: [
        { name: t("settingsInline.places.threads"), n: running.threads },
        { name: t("settings.sandboxes.jobs2"), n: running.jobs },
        { name: t("settingsInline.settings.projects"), items: projects.map((x) => x.name), n: projects.length, note: goneNote(projects) },
        { name: t("settings.sandboxes.discussions3"), items: discussions.map((x) => x.name), n: discussions.length, note: goneNote(discussions) },
        { name: t("settings.sandboxes.roles"), items: roles.map((r) => r.name), n: roles.length, note: goneNote(roles) },
      ],
    };
  };
  const remove = async () => {
    const name = str(p().name);
    if (!(await removing.act("sandbox_provider.remove", { provider: id() }))) return;
    setAsking(false);
    toast(t("settings.sandboxes.removed", { name }));
    if (alive) toSandboxes(props.go);
  };
  const minutes = (v: string) => {
    const got = wholeIn(v, 0, MINUTES_MOST, 0);
    return "bad" in got ? 0 : (got.n ?? 0);
  };
  const today = () => budgetWords(jobs()?.minutes_today, limits().daily_minutes);
  const month = () => budgetWords(jobs()?.minutes_month, limits().monthly_minutes);
  const said = (label: string, b: { line: string; word: string }) => {
    const line = `${label}${colon()}${b.line}`;
    return !b.line ? undefined : b.word ? sentences(line, b.word) : line;
  };
  return (
    <LPage label={str(p().name)}>
        <LSection find="Provider" name={t("settingsInline.places.provider")}>
          <LRows label={t("settingsInline.places.provider")}>
            <LText find="Name" name={t("settingsInline.devices.name")} value={str(p().name)} check={(v) => (v ? "" : t("settingsInline.projectPage.enterName"))} onSave={(v) => update({ name: v })} />
            <Show when={trouble()}>{(one) => <LRow find="State" name={t("settings.updates.state")} line={one().line} value={one().word} fault={one().fault} />}</Show>
            <Show when={setup().length > 1} fallback={<LText find="API key" name={t("settings.sandboxes.apiKey")} kind="key" value="saved" onSave={(v) => update({ key: v })} />}>
              <CredentialsRow setup={setup()} save={(key) => update({ key }, t("settingsInline.settings.notSaved"))} />
            </Show>
            <LSwitch
              find="Use for heavy jobs" name={t("settings.sandboxes.useHeavyJobs")}
              line={t("settings.sandboxes.buildsTestSuitesInstallsContainers")}
              checked={p().use_for_heavy_jobs === true}
              refused={t("settingsInline.form.notChanged")}
              onChange={(v) => update({ use_for_heavy_jobs: v })}
            />
            <Show when={routes() && p().use_for_heavy_jobs === true}>
              <LChoice
                find="Heavy-job routing" name={t("settings.sandboxes.heavyJobRouting")}
                line={!aside() ? undefined : t(elsewhere() ? "settings.sandboxes.onlyJobsNameItRunHere" : waits() ? "settings.sandboxes.onlyNamedOthersWait" : "settings.sandboxes.onlyNamedOthersFail")}
                value={aside() ? "pinned_only" : "normal"}
                refused={t("settingsInline.settings.notSaved")}
                options={[
                  { value: "normal", name: t("settings.sandboxes.routingNormal") },
                  { value: "pinned_only", name: t("settings.sandboxes.pinnedOnly") },
                ]}
                onChange={(v) => update(v === "pinned_only" && !elsewhere() ? { routing: v, pinned_for_s: PINNED_ALONE_S } : { routing: v }, t("settingsInline.settings.notSaved"))}
              />
              {/* The time it ends at is its own first choice, so what is set is always what is shown; any other counts from now. */}
              <Show when={aside()}>
                <LChoice
                  find="Auto-reset" name={t("settings.sandboxes.autoReset")}
                  line={left() ? t("settings.sandboxes.left", { left: left() }) : undefined}
                  value={resets() ? "at" : "0"}
                  refused={t("settingsInline.settings.notSaved")}
                  options={resetOptions()}
                  onChange={(v) => v === "at" || update({ routing: "pinned_only", pinned_for_s: Number(v) }, t("settingsInline.settings.notSaved"))}
                />
              </Show>
            </Show>
            <Show when={list().length > 1}>
              <LChoice find="Priority" name={t("settings.sandboxes.priority")} value={String(at())} refused={t("settingsInline.sandboxes.notMoved")} options={list().map((_, i) => ({ value: String(i), name: rankWords(i) }))} onChange={(v) => rankTo(Number(v))} />
            </Show>
            {/* What its Linux sandboxes start from, threads' and heavy jobs' alike, when none is asked for. One saved is
                always shown, so it can be cleared, whatever the provider lists now. */}
            <Show when={(res().templates ?? []).length > 0 || !!str(p().default_image)}>
              <LChoice find="Default template" name={t("settings.sandboxes.defaultTemplate")} value={templateValue(res(), str(p().default_image))} refused={t("settingsInline.settings.notSaved")} options={templateChoices(res(), str(p().default_image))} onChange={(v) => update({ default_image: v }, t("settingsInline.settings.notSaved"))} />
            </Show>
            <Show when={supports().length}>
              <LRow
                find="Supports"
                name={t("settings.sandboxes.supports")}
                line={
                  <span class="sbx-line">
                    <For each={supports()}>{(word) => <Chip class="sbx-chip">{word}</Chip>}</For>
                  </span>
                }
              />
            </Show>
            <LRow find="Used by" name={t("settingsInline.detailParts.used")} value={displayUsers().length ? <Parts parts={displayUsers()} /> : activeNow() ? t("settings.sandboxes.active", { activeNow: activeNow() }) : t("settingsInline.projectPage.none")} />
          </LRows>
        </LSection>
        {/* Whose threads and tasks it runs (`reach.set` on `sandbox_provider`): every work while it sets none of its
            own (`inherit`), Personal & Home only, or its own rows. */}
        <LReachSection
          target={{ kind: "sandbox_provider", provider: id() }}
          row={{ reach: (p().reach ?? null) as Row | null, rev: m.workspace()?.rev ?? 0 } as Row}
          name={str(p().name)}
          inherit={{ inheriting: !p().reach, from: reachOf(undefined), same: t("settingsInline.sandboxes.everywhere") }}
          data={{ "data-provider-reach": id() }}
        />
        <Show when={listed()}>
          <LSection find="Active" name={t("settings.sandboxes.active2")} note={runningNow() || starting() ? <Parts parts={activeNote(runningNow(), listOther(), starting())} /> : undefined}>
            <SandboxList
              provider={p()}
              list="live"
              starting={starting()}
              onRunning={(n, other, capped) => void (setListRunning(n), setListOther(other), setListCapped(capped))}
              onOpen={(s, label) => {
                seenSandbox(id(), s, label);
                toSandboxes(props.go, id(), str(s.id));
              }}
            />
          </LSection>
          <Show when={F().warm_bases}>
            <LSection find="Warm bases" name={t("settings.sandboxes.warmBases2")}>
              <SandboxList provider={p()} list="warm" />
            </LSection>
          </Show>
        </Show>
        <Show when={capacity()}>
          <CapacitySection
            own={own()}
            jobsDefault={JOBS_DEFAULT}
            live={{ sandboxes: runningOf(jobs()?.live_sandboxes), jobs: runningOf(jobs()?.running), threads: runningOf(jobs()?.thread_vms) }}
            note={jobs() ? <Parts parts={capacityParts(runningOf(jobs()?.live_sandboxes), own().sandboxes ?? UNLIMITED, waiting.at(id()))} /> : undefined}
            onQueue={waiting.at(id()) > 0 ? openQueue : undefined}
            write={setCaps}
          />
        </Show>
        {/* Main's fields (board #5651), each written from its row: refused, the row says what is saved again. */}
        <Show when={!capacity() || jobRows()}>
        <LSection find="Jobs" name={t("settings.sandboxes.jobs2")} note={jobs() ? jobsLine(jobs()!, behind() && p().use_for_heavy_jobs === true, aside()) : undefined}>
          <LRows label={t("settings.sandboxes.jobs2")}>
            {/* Read from the workspace row alone: a provider's default is never unlimited (8), so the polled count, a read
                behind, never holds the switch on once it is turned off. On a hub that limits sandboxes, "Capacity" has it. */}
            <Show when={!capacity()}>
              <LSwitch
                find="Unlimited" name={t("settings.sandboxes.unlimited")}
                line={t("settings.sandboxes.noPillLimitJobsSkip")}
                checked={isUnlimited(limits().max_jobs)}
                refused={t("settingsInline.settings.notSaved")}
                onChange={(on) => setJobs(on ? UNLIMITED : 0)}
              />
              <Show when={!isUnlimited(limits().max_jobs)}>
                <HeldCount name={t("settings.sandboxes.maxJobsOnce")} saved={Number(limits().max_jobs ?? jobs()?.max ?? 8) || 8} min={1} max={JOBS_MOST} refused={t("settingsInline.settings.notSaved")} write={(n) => setJobs(n)} />
              </Show>
            </Show>
            <Show when={behind()}>
              <LChoice
                find="Overflow" name={t("settings.sandboxes.overflow")}
                help={t("settings.sandboxes.takesHeavyJobsWhenProviders")}
                value={str(limits().overflow) || "after_wait"}
                refused={t("settingsInline.settings.notSaved")}
                options={[
                  { value: "never", name: t("settingsInline.advancedWords.never") },
                  { value: "when_full", name: t("settings.sandboxes.whenFull") },
                  { value: "after_wait", name: t("settings.sandboxes.afterWait") },
                ]}
                onChange={(v) => update({ overflow: v }, t("settingsInline.settings.notSaved"))}
              />
              <Show when={(str(limits().overflow) || "after_wait") === "after_wait"}>
                <HeldCount name={t("settings.sandboxes.waitSeconds")} saved={Number(limits().overflow_wait_s ?? 90)} min={0} max={3600} refused={t("settingsInline.settings.notSaved")} write={(n) => update({ overflow_wait_s: n }, t("settingsInline.settings.notSaved"))} />
              </Show>
            </Show>
            {/* One job's ceiling, each part sent alone: a size it names, numbers where it takes them, GPUs where it has
                them (on, a heavy job may ask for one up to Max GPU), and macOS where it has Macs. */}
            <Show when={(res().sizes ?? []).length}>
              <LChoice find="Max job size" name={t("settings.sandboxes.maxJobSize")} value={sizeValue(res(), sizing())} refused={t("settingsInline.settings.notSaved")} options={sizeChoices(res(), sizing().max_size)} onChange={(v) => update({ max_size: v }, t("settingsInline.settings.notSaved"))} />
            </Show>
            <Show when={res().max_vcpu}>
              {(most) => (
                <LText
                  find="Max vCPU" name={t("settings.sandboxes.maxVcpu")}
                  value={sizing().max_vcpu ? String(sizing().max_vcpu) : ""}
                  none={t("settings.sandboxes.default3")}
                  check={(v) => ceilingProblem(v, t("settings.sandboxes.maxVcpu"), most())}
                  onSave={(v) => update({ max_vcpu: ceilingOf(v, most()) }, t("settingsInline.settings.notSaved"))}
                />
              )}
            </Show>
            <Show when={res().max_ram_gb}>
              {(most) => (
                <LText
                  find="Max RAM, GiB" name={t("settings.sandboxes.maxRamGib")}
                  value={sizing().max_ram_gb ? String(sizing().max_ram_gb) : ""}
                  none={t("settings.sandboxes.default3")}
                  check={(v) => ceilingProblem(v, t("settings.sandboxes.maxRam"), most())}
                  onSave={(v) => update({ max_ram_gb: ceilingOf(v, most()) }, t("settingsInline.settings.notSaved"))}
                />
              )}
            </Show>
            <Show when={gpus()}>
              <LSwitch find="Allow GPUs" name={t("settings.sandboxes.allowGpus")} checked={sizing().allow_gpu} refused={t("settingsInline.form.notChanged")} onChange={(v) => update({ allow_gpu: v })} />
              <Show when={sizing().allow_gpu}>
                <LChoice find="Max GPU" name={t("settings.sandboxes.maxGpu")} value={gpuValue(res(), sizing())} refused={t("settingsInline.settings.notSaved")} options={gpuChoices(res(), sizing().max_gpu)} onChange={(v) => update({ max_gpu: v }, t("settingsInline.settings.notSaved"))} />
              </Show>
            </Show>
            {/* macOS where it has Macs (on, a heavy job may ask for one: a whole Mac, leased for its minimum). What a Mac
                is and its least lease on the row's own line, seen before it is turned on. */}
            <Show when={mac()}>
              {(m) => <LSwitch find="Allow macOS" name={t("settings.sandboxes.allowMacos")} line={macosHelp(m())} checked={!!sizing().allow_macos} refused={t("settingsInline.form.notChanged")} onChange={(v) => update({ allow_macos: v })} />}
            </Show>
            {/* Windows where it has it, off until it is turned on: its sizes and its licence on the row's own line. */}
            <Show when={windows()}>
              {(w) => <LSwitch find="Allow Windows" name={t("settings.sandboxes.allowWindows")} line={windowsHelp(w())} checked={!!sizing().allow_windows} refused={t("settingsInline.form.notChanged")} onChange={(v) => update({ allow_windows: v })} />}
            </Show>
          </LRows>
        </LSection>
        </Show>
        <LSection find="Budget" name={t("settings.sandboxes.budget")}>
          <LRows label={t("settings.sandboxes.budget")}>
            <LText
              find="Daily minutes" name={t("settings.sandboxes.dailyMinutes")}
              help={t("settings.sandboxes.manySandboxJobMinutesDay")}
              value={limits().daily_minutes ? String(limits().daily_minutes) : ""}
              none={t("settingsInline.projectPage.none")}
              line={said(t("settings.sandboxes.usedToday"), today())}
              check={(v) => budgetProblem(v, t("settings.sandboxes.daily"))}
              onSave={(v) => update({ daily_minutes: minutes(v) }, t("settingsInline.settings.notSaved"))}
            />
            <LText
              find="Monthly minutes" name={t("settings.sandboxes.monthlyMinutes")}
              value={limits().monthly_minutes ? String(limits().monthly_minutes) : ""}
              none={t("settingsInline.projectPage.none")}
              line={said(t("settings.sandboxes.usedMonth"), month())}
              check={(v) => budgetProblem(v, t("settings.sandboxes.monthly"))}
              onSave={(v) => update({ monthly_minutes: minutes(v) }, t("settingsInline.settings.notSaved"))}
            />
          </LRows>
        </LSection>
        <LDanger label={t("settingsInline.form.remove", { name: str(p().name) })} disabled={removing.busy()} why={asking() ? "" : removing.why()} onPress={() => setAsking(true)} />
      <Confirm
        open={asking()}
        title={t("settingsInline.detailParts.remove", { name: str(p().name) })}
        lead={removeLead(uses(), removingNow())}
        ok={t("settingsInline.settings.remove3")}
        strong
        busy={removing.busy()}
        why={removing.why()}
        stops={stops()}
        onOk={() => void remove()}
        onCancel={() => (setAsking(false), removing.setWhy(""))}
      />
    </LPage>
  );
}

/** A sandbox's page: its state with Wake or Stop, what it runs, its facts, and "Destroy sandbox" last. */
function SandboxPage(props: { provider: Row; id: string; go: GoTo }): JSX.Element {
  const m = useModel();
  const p = () => props.provider;
  const key = () => `${str(p().id)}/${props.id}`;
  const [row, setRow] = createSignal<Row | null>(seen.get(key()) ?? null, { ownedWrite: true });
  const [gone, setGone] = createSignal(false, { ownedWrite: true });
  const [away, setAway] = createSignal<ReadonlyMap<string, string>>(new Map(), { ownedWrite: true });
  const [pending, setPending] = createSignal<"" | "wake" | "stop" | "destroy">("", { ownedWrite: true });
  const [asking, setAsking] = createSignal<"" | "stop" | "destroy">("");
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  let alive = true;
  // A later read wins: a poll that comes back after a newer one (or after a press) never says "Running" again.
  let n = 0;
  const load = async () => {
    const mine = ++n;
    try {
      const a = await read<Row>("sandboxes.list", { provider: str(p().id), list: "live", q: props.id, page: 1, per_page: 50 });
      if (mine !== n || !alive) return;
      const s = ((a.items as Row[] | undefined) ?? []).find((x) => str(x.id) === props.id);
      const words = await readAway(s ? [s] : []);
      if (mine !== n || !alive) return;
      setAway(words);
      if (s) (seenSandbox(str(p().id), s, sandboxDisplayName(s, "")), setRow({ ...s, label: str(row()?.label) }), setGone(false));
      else setGone(true);
    } catch {
      /* The next read tries again. */
    }
  };
  onSettled(() => {
    void load();
    const t = setInterval(() => void load(), 15_000);
    return () => clearInterval(t);
  });
  onCleanup(() => void ((alive = false), n++));
  const s = () => row() ?? {};
  const name = () => sandboxDisplayName(s(), str(s().label) || t("settings.sandboxes.sandbox3"));
  const state = () => str(s().state);
  const F = () => fieldsOf(p());
  const thread = () => str(s().thread);
  const project = () => str(m.projects().find((x) => x.id === str(s().project))?.name);
  const kind = () => KIND_WORDS[str(s().kind)] ?? "";
  const job = () => str(s().job_name);
  const resumes = () => providerResumes(p());
  const term = () => (gone() || pending() ? null : terminalOf(s(), away()));
  const act = async (what: "wake" | "stop" | "destroy") => {
    const was = name();
    const erases = what === "stop" && stopErases(s());
    setAsking("");
    setWhy("");
    setPending(what);
    // What was read before the press is stale now: a read already out never writes over the answer.
    n++;
    const a = await send(what === "wake" ? "sandbox.wake" : "sandbox.stop", { provider: str(p().id), sandbox: props.id, ...(what === "destroy" ? { kill: true } : {}) }).answer.catch(() => null);
    if (!alive) return;
    setPending("");
    if (!a?.ok) return void setWhy(hubWords((a as { reason?: unknown } | null)?.reason, what === "wake" ? t("settings.sandboxes.notWoken") : what === "stop" ? t("settings.places.notStopped") : t("settings.sandboxes.notDestroyed")));
    if (what === "destroy") {
      toast(t("settings.sandboxes.destroyed", { was }));
      return toSandboxes(props.go, str(p().id));
    }
    if (what === "stop") toast(t("settings.sandboxes.stopped2", { was }));
    // Erased, it has no page to come back to: the provider's list, as after Destroy.
    if (erases) return toSandboxes(props.go, str(p().id));
    void load();
  };
  // A thread's sandbox on a provider that resumes it sleeps unasked; any other Stop asks first (spec 7.12).
  const stop = () => (stopAsks(s(), resumes()) ? setAsking("stop") : void act("stop"));
  const stateWord = () => (pending() === "wake" ? t("settings.sandboxes.waking") : pending() === "stop" || pending() === "destroy" ? t("settings.places.stopping") : (STATE_WORDS[state()] ?? ""));
  const facts = (): Array<[string, string]> =>
    (
      [
        [t("settings.sandboxes.image"), F().image ? str(s().image) : ""],
        [t("settings.sandboxes.up"), num(s().up_s) === undefined ? "" : up(Number(s().up_s))],
        [t("settings.devices.lastActive"), agoWords(s().last_active_at)],
        [t("settings.sandboxes.cpu"), F().resources ? cpuCell(s()) : ""],
        [t("settings.sandboxes.ram"), F().resources ? ramCell(s()) : ""],
        [t("settings.sandboxes.snapshots"), s().snapshots === false ? t("settings.sandboxes.snapshotsOff") : ""],
      ] as Array<[string, string]>
    ).filter(([, v]) => !!v);
  return (
    <Show when={!gone() || row()} fallback={<LEmpty text={t("settings.sandboxes.sandboxNoLongerHere")} />}>
      <LPage label={name()}>
        <Show when={gone()}>
          <LEmpty text={t("settings.sandboxes.sandboxNoLongerHere")} />
        </Show>
        <LSection find="Sandbox" name={t("settings.sandboxes.sandbox2")}>
          <LRows label={t("settings.sandboxes.sandbox2")}>
            <LRow
              find="State" name={t("settings.updates.state")}
              value={stateWord()}
              end={
                <Show when={!gone() && !pending()}>
                  <Show when={s().can_wake === true && state() === "sleeping"}>
                    <button type="button" class="u-btn" aria-label={t("settings.sandboxes.wake2", { name: name() })} onClick={() => void act("wake")}>
                      {t("settings.sandboxes.wake")}
                    </button>
                  </Show>
                  <Show when={F().stop_action && state() !== "sleeping"}>
                    <button type="button" class="u-btn" aria-label={t("settings.sandboxes.stop2", { name: name() })} onClick={stop}>
                      {t("settingsInline.projectPage.stop2")}
                    </button>
                  </Show>
                </Show>
              }
            />
            {/* It leads to the Terminal as a machine's own row does (Places); with nothing to open, a word for why. */}
            <Show when={term()}>
              {(one) => (
                <Show when={one().node} fallback={<LRow find="Terminal" name={t("settings.places.terminal")} value={one().word} />}>
                  {(node) => <LRow find="Terminal" name={t("settings.places.terminal")} value={t("settings.deviceConnections.ready")} onOpen={() => openTerminal(node(), name())} />}
                </Show>
              )}
            </Show>
            <Show when={kind()}>
              <LRow find="Type" name={t("settings.settings.type")} value={kind()} />
            </Show>
            <Show when={thread().startsWith("thr_")}>
              <LRow find="Thread" name={t("settingsInline.sandboxes.thread")} end={<ThreadName id={thread()} project={str(s().project)} title={str(s().thread_title)} class="sbxt" />} />
            </Show>
            <Show when={job()}>
              <LRow find="Job" name={t("settings.sandboxes.job")} value={job()} />
            </Show>
            <Show when={project()}>
              <LRow find="Project" name={t("settings.sandboxes.project2")} value={project()} />
            </Show>
            <For each={facts()}>{([k, v]) => <LRow name={k} value={v} />}</For>
          </LRows>
          <Show when={why()}>
            <Said class="q why" role="alert" text={why()} />
          </Show>
        </LSection>
        <Show when={F().stop_action && !gone()}>
          <LDanger label={t("settings.sandboxes.destroySandbox")} disabled={!!pending()} onPress={() => setAsking("destroy")} />
        </Show>
        <Confirm open={asking() === "stop"} title={t("settings.sandboxes.stop", { name: name() })} lead={stopLead(s(), resumes())} ok={t("settingsInline.projectPage.stop2")} strong={stopErases(s())} busy={!!pending()} onOk={() => void act("stop")} onCancel={() => setAsking("")} />
        <Confirm open={asking() === "destroy"} title={t("settings.sandboxes.destroy", { name: name() })} lead={destroyLead(s())} ok={t("settings.sandboxes.destroy2")} strong busy={!!pending()} onOk={() => void act("destroy")} onCancel={() => setAsking("")} />
      </LPage>
    </Show>
  );
}
