// Search (board 10h; UNIFIED_SPEC 7.1, Search; slices S7 and S9): one field over the whole workspace the device
// holds, opened from the sidebar's head, the dock and ⌘K. It has no address: a box over the screen on the desktop, a
// screen of its own on the phone. Under the field a filter row: the project choice ("All projects", "Home", each
// project), the kinds ("All", "Discussions", "Threads", "Tasks", "Outcomes", one at a time) and the switch "Search
// thread text", off at the start of every search and never saved. "Go to" comes first, then the four categories in the
// member's own order, each folding from its head and moved by its grip (saved for every device with
// `member.set_ui_prefs`), then "Rules" and "Routines". Titles are searched on the device; thread text is asked of the
// hub (`threads.search`) and listed after the title hits, a thread found both ways once. Outcomes of every state are
// listed, open first, then later, then settled: the "Hide settled" switches hide folds in the lists, never here.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isMachine, resolveMemberUiPrefs } from "@pill/sync";
import type { ListSpec, MemberUiPrefsPatch, Row, SearchCategory, ThreadSearchHit, ThreadSearchKind } from "@pill/sync";
import { Command, CommandGroup, CommandGroupLabel, CommandInput, CommandItem, CommandList } from "@ui-sdk/solid/command";
import { Dialog, DialogBackdrop, DialogContent, DialogTitle } from "@ui-sdk/solid/dialog";
import { useModel } from "../model";
import { type Place, type Screen, asJump, back, canGoBack, canGoForwardHistory, go, goForward, openThread, phone, place, settingsAt, taskPlace } from "../route";
import { cancelWarmIntent, lineReady, status, the, useListLoaded, usePage, usePicks, useRow, useRows, useRowsLoaded, warm, warmIntent, workingSetActive } from "../sync";
import { hasFeature } from "../features";
import "../i18n/catalogs/en/panels";
import { localeNow } from "../i18n/current";
import { t, tIn } from "../i18n/t";
import type { Key } from "../i18n/types";
import { toast } from "../kit/Toast";
import { announce } from "../shell/Announcer";
import { composing } from "../shell/inlineRename";
import { lastTurnAt, shortAgo } from "../shell/threadOrder";
import { hubCheckIn } from "../thread/messageable";
import type { ListedRoles } from "../thread/messageable";
import { Kbd, Spin } from "../kit/Button";
import { Toggle } from "../kit/Field";
import { ASSISTANT_NAME, Ic, ProjectIcon, now, str } from "../ui";
import { seedStart, startOffers } from "./starts";
import { CATEGORY_NAMES, KINDS, LIFT_PX, PROJECTS_FIELD_PAST, SEARCH_THREAD_FIELDS, TEXT_WAIT_MS, TITLE_WAIT_MS, dropCategory, inChoice, isSearchDiscussion, moveCategory, movedWords, outcomeStateWord, shownOf, snippetParts, sortOutcomes, textHitsAfter, textProjectOf, titlePageQuery, titleSearchKind, titledHeldOf, cutQuery, goToMatches, hubTitleWords, offered, screenDisplayName } from "./order";
import type { ProjectChoice, SearchKind } from "./order";
import { isRemoteRule, remoteRuleHit } from "../settings/remoteCommands";
import { BUILT_IN, EMPTY_ACTIONS_LIMIT, emptyActions, idleThreads, matchCommands, onPaletteRegistryChange, paletteCommands } from "./commands";
import type { PaletteCommand, PaletteContext, PaletteEffects } from "./commands";
import { commandScores, frecencyEntries, frecencyKey, onFrecencyChange, pruneFrecency, ranked, recordVisit } from "./frecency";
import type { FrecencyEntry, FrecencyTarget } from "./frecency";
import { mode, setTheme, shownTheme } from "../theme";
import { getPlatform } from "../platform";
import { sendSaid } from "../shell/sendSaid";
import { settleIdleSaid } from "../shell/settle";
import { isApplePlatform } from "../shell/newShortcut";
import { jobWaiters } from "../shell/grouping";
import { draftedThreads, hasDraft } from "../drafts";
import { groupsOf, queueIds } from "../asks/focusQueue";
import { inboxScopeOf, isHomeScope } from "../asks/inboxScope";
import { besideOf, leaveBeside, openBeside } from "../thread/besideStore";
import type { Beside } from "../thread/besideStore";
import { openDeliverable } from "../thread/DeliverableCard";
import { findMoveRows, moveRows } from "../thread/blocks";
import { moveThreadSaid } from "../thread/MoveTo";
import type { MoveRow } from "../thread/blocks";
import { openVaultAdd } from "../settings/vaultAddState";
import { useVaultOwner } from "../settings/vaultParts";
import { listDeliverables } from "../deliverables/hubBridge";
import { openView, useViewsLoaded } from "../views/data";
import { viewName } from "../views/model";
import "./search.css";
import { SyncChromeStatus, SyncHeadLine, SyncOfflineBar } from "../shell/InitialSync";
import { overviewOffered } from "../project/overviewOffered";
import { terminalAway, terminalOffered } from "../terminal/offered";
import { sessionLabel, terminalSessions } from "../terminal/sessions";
import { openedFrom, searching as open, setSearching as setOpen } from "./state";

export { open as searching, setOpen as setSearching };

/** What a screen is called: its name's key, said as it is drawn. */
type ScreenName = Extract<Key, "panels.search.inboxHistory" | `common.${"overview" | "inbox" | "routines" | "queue" | "files" | "terminal" | "wiki" | "deliverables" | "roles" | "agentActivity" | "views" | "settings"}`>;
/** The screens search goes to by name (16a's `goto` part). */
const SCREENS: Array<[ScreenName, Screen]> = [
  // A project's, where it lists the outcomes: the sidebar does not then, so "outcomes" finds it too (`ALSO`).
  ["common.overview", { kind: "overview" }],
  // The view is the Inbox (ruling 45); "Needs you" stays only as a thread's state word.
  ["common.inbox", { kind: "needs" }],
  // Every ask and notice, past ones too (Inbox History), Home's or the project's.
  ["panels.search.inboxHistory", { kind: "needs", history: true }],
  ["common.routines", { kind: "runs" }],
  ["common.queue", { kind: "queue" }],
  ["common.files", { kind: "files" }],
  ["common.terminal", { kind: "terminal" }],
  ["common.wiki", { kind: "wiki" }],
  ["common.deliverables", { kind: "deliverables" }],
  ["common.roles", { kind: "roles" }],
  ["common.agentActivity", { kind: "agent-discussions" }],
  // All views, a project's and Home's: every View and pinned Deliverable, hidden and suggested ones among them (the
  // project's `…` menu has no Views, owner 19 Dec 2026).
  ["common.views", { kind: "views" }],
  ["common.settings", { kind: "settings-page" }],
];

/** What tells a screen "Go to" names from the others: its kind, Inbox History apart from the Inbox. */
const screenKey = (screen: Screen): string => (screen.kind === "needs" && screen.history ? "needs-history" : screen.kind);

/** Whether a screen is named here: a project's Overview, Inbox History and the Terminal only on a hub that offers them, every other always. */
const screenOffered = (screen: Screen): boolean => !terminalAway(screen) && (screen.kind !== "overview" || overviewOffered()) && (!(screen.kind === "needs" && screen.history) || hasFeature("inbox_history"));

/** A screen's English name, where the app speaks another language: the words typed find it by either. */
const englishName = (name: ScreenName): string | undefined => (localeNow() === "en" ? undefined : tIn("en", name));

/** What else a screen is found by: what it holds, in the app's language and in English. */
const ALSO: Partial<Record<Screen["kind"], "common.outcomes">> = { overview: "common.outcomes" };
const alsoFound = (screen: Screen): string[] | undefined => {
  const key = ALSO[screen.kind];
  return key && [t(key), tIn("en", key)];
};

/** A screen's name by its key, for Recent. */
const SCREEN_NAME = new Map<string, ScreenName>(SCREENS.map(([name, screen]) => [screenKey(screen), name]));

/**
 * What a place is to the palette's Recent (`frecency.ts`): a thread, an outcome, a View, or a screen "Go to" names;
 * anything else (a new discussion, a Deliverable, an Ask opened) is no target of its own.
 */
function visitOf(p: Place): FrecencyTarget | null {
  const s = p.screen;
  if (s.kind === "thread") return { kind: "thread", id: s.id, project: p.project };
  if (s.kind === "outcome") return { kind: "outcome", id: s.id, project: p.project };
  if (s.kind === "view") return { kind: "view", id: s.slug, project: p.project };
  const k = s.kind === "settings" ? "settings-page" : screenKey(s);
  // Files and the Terminal belong to no project (as "Go to" offers them, once, from Home).
  if (k === "overview" && !(p.project && overviewOffered())) return null;
  if (SCREEN_NAME.has(k)) return { kind: "screen", id: k, project: k === "files" || k === "terminal" ? null : p.project };
  return null;
}

/** The file each thread last had beside it, while the app is open: the palette's "Open Deliverable panel" brings it back. */
const besideWas = new Map<string, Beside>();

/** The palette's commands' effects on the app (`commands.ts`). */
const EFFECTS: Omit<PaletteEffects, "moveThread"> = {
  addToVault: () => openVaultAdd(openedFrom()),
  setTheme: (to) => {
    setTheme(to);
    toast(t(to === "dark" ? "panels.search.done.dark" : to === "light" ? "panels.search.done.light" : "panels.search.done.system"));
  },
  pin: (thread, on) => {
    const id = toast(t(on ? "panels.search.done.pinned" : "panels.search.done.unpinned"));
    sendSaid("thread.pin", { thread, on }, t(on ? "panels.search.failed.pin" : "panels.search.failed.unpin"), id);
  },
  openAsk: (project, ask) => go({ project, screen: ask ? { kind: "needs", ask } : { kind: "needs" } }, { via: "jump" }),
  openDeliverablePanel: (thread) => {
    const was = besideWas.get(thread);
    if (was && !phone()) return void openBeside(thread, { target: was.target });
    // Answered after the member moved on (another thread, another screen): nothing opens and nothing is said.
    const still = () => {
      const sc = place().screen;
      return sc.kind === "thread" && sc.id === thread;
    };
    void listDeliverables({ thread, limit: 1 }).then(
      (l) => {
        if (!still()) return;
        const d = l.deliverables[0];
        if (!d) return void toast(t("panels.search.noDeliverables"));
        openDeliverable(thread, d.id);
      },
      () => void (still() && toast({ text: t("panels.search.failed.panel"), tone: "fault" })),
    );
  },
  closeDeliverablePanel: (thread) => {
    const b = besideOf(thread);
    if (b) besideWas.set(thread, b);
    void leaveBeside(thread);
  },
  leaveDeliverable: () => void back(),
  // The hub settles what is idle there; the threads with a draft on this device are left out beside the one shown.
  settleIdle: (project, exclude) => void settleIdleSaid(project, [...exclude, ...draftedThreads()]),
  newDiscussion: (project) => go({ project, screen: { kind: "new" } }),
  openSettings: (project) => go(project ? settingsAt("projects", project) : settingsAt()),
  back: () => void back(),
  forward: () => void goForward(),
  toast: (text) => void toast(text),
};

interface Hit {
  kind: string;
  id: string;
  name: string;
  /** A project's screen: the project's name `name` starts with, cut before the screen's where the row is short of room. */
  lead?: string;
  second?: string;
  /** What was said, for a thread found by its text: the found words marked. */
  snippet?: string;
  /** A thread's short time, at the row's end. */
  at?: number;
  project: string | null;
  /** A screen: its name says its place ("Cobalt Inbox"), so a reader hears no ", in Cobalt" after it. */
  screen?: boolean;
  go: () => void;
}

/** One category's hits: by title, then (thread text on) by what was said; and how asking for the text stands. */
interface Cat {
  cat: SearchCategory;
  hits: Hit[];
  text: "off" | "wait" | "fail" | "done";
  /** How many of `hits` were found by title on this device (the rest by what was said). */
  titled?: number;
}

function ProjectMark(props: { project: Row | undefined; icon?: string }): JSX.Element {
  // A hit of no project leads with a mark of its own (a house for Home's threads and screens), so
  // every name starts on one edge down the list.
  return (
    <Show when={props.project} fallback={<Ic i={props.icon ?? "i-home"} class="ic s pi rc-out" />}>
      {(p) => <ProjectIcon name={str(p().name)} icon={p().icon} class="pi" />}
    </Show>
  );
}

/** A place's mark in "Move thread to…": the project's icon, or Home's. */
function MovePlaceMark(props: { r: MoveRow }): JSX.Element {
  return (
    <Show when={props.r.project} fallback={<Ic i="i-home" class="ic s pai" />}>
      {(p) => <ProjectIcon name={str(p().name)} icon={p().icon} class="pi" />}
    </Show>
  );
}

/** The member's own order and folds of the four categories, as their row says, a change shown at once. */
function usePrefs() {
  const me = useRow("member", () => status()?.member ?? null);
  const [order, setOrder] = createSignal<SearchCategory[] | null>(null);
  const [folded, setFolded] = createSignal<Record<SearchCategory, boolean> | null>(null);
  // The row's answer takes the place of what was shown at once.
  createEffect(me, () => {
    setOrder(null);
    setFolded(null);
  });
  const prefs = () => resolveMemberUiPrefs(me() ?? null);
  const send = (patch: MemberUiPrefsPatch) => {
    try {
      // Refused: what was shown at once goes back to what the row says, and the member is told.
      void the()
        .setMemberUiPrefs(patch)
        .answer.then(
          (a) => a.ok || (setOrder(null), setFolded(null), toast(t("common.notSaved"))),
          () => (setOrder(null), setFolded(null)),
        );
    } catch {
      // No hub yet: the change holds on this screen only.
    }
  };
  return {
    order: () => order() ?? prefs().searchOrder,
    folded: (c: SearchCategory) => (folded() ?? prefs().searchCollapsed)[c] === true,
    setOrder: (next: SearchCategory[]) => (setOrder(next), send({ search_order: next })),
    fold: (c: SearchCategory, on: boolean) => {
      setFolded({ ...(folded() ?? prefs().searchCollapsed), [c]: on });
      send({ search_collapsed: { [c]: on } });
    },
  };
}

/** Thread text: asked of the hub for "Discussions" and "Threads" while the switch is on, the newest question alone kept. */
function useThreadText(query: () => string, on: () => boolean, choice: () => ProjectChoice, kind: () => SearchKind) {
  const [got, setGot] = createSignal<Record<ThreadSearchKind, { state: "off" | "wait" | "fail" | "done"; hits: ThreadSearchHit[] }>>({
    discussions: { state: "off", hits: [] },
    threads: { state: "off", hits: [] },
  });
  const [again, setAgain] = createSignal(0);
  let asked = 0;
  createEffect(
    () => ({ q: query().trim(), on: on(), choice: choice(), kind: kind(), n: again() }),
    (a) => {
      const ask = ++asked;
      const kinds = (["discussions", "threads"] as const).filter((k) => a.kind === "all" || a.kind === k);
      if (!a.on || !a.q || !kinds.length) return void setGot({ discussions: { state: "off", hits: [] }, threads: { state: "off", hits: [] } });
      const waits = (k: ThreadSearchKind) => (kinds.includes(k) ? { state: "wait" as const, hits: [] } : { state: "off" as const, hits: [] });
      setGot({ discussions: waits("discussions"), threads: waits("threads") });
      const timer = setTimeout(() => {
        for (const k of kinds) {
          let p: Promise<{ hits: ThreadSearchHit[] }>;
          try {
            p = the().searchThreads({ query: cutQuery(a.q), project: textProjectOf(a.choice), kind: k });
          } catch {
            p = Promise.reject(new Error("no hub"));
          }
          p.then(
            (r) => ask === asked && setGot((g) => ({ ...g, [k]: { state: "done" as const, hits: (r.hits ?? []).filter((h) => inChoice(a.choice, h.project ?? null)) } })),
            () => ask === asked && setGot((g) => ({ ...g, [k]: { state: "fail" as const, hits: [] } })),
          );
        }
      }, TEXT_WAIT_MS);
      return () => clearTimeout(timer);
    },
  );
  return { got, retry: () => setAgain((n) => n + 1) };
}

/** What the query finds in the device's copy, by kind. */
function useHits(query: () => string, choice: () => ProjectChoice, text: ReturnType<typeof useThreadText>, done: () => void) {
  const m = useModel();
  // Every thread by the few fields Search reads: one subscription for the list, never one per row.
  const threads = usePicks(() => ({ kind: "thread" }), [...SEARCH_THREAD_FIELDS]);
  // The Hive roles and the workspace's, as the sidebar reads them: a project thread in any other role is a task.
  const hiveRoles = useListLoaded(() => ({ kind: "role", where: { project_role: "hive" } }));
  const workspaceRoles = useListLoaded(() => ({ kind: "role", where: { "scope.kind": "workspace" } }));
  const roles = createMemo((): ListedRoles | undefined => {
    const h = hiveRoles();
    const w = workspaceRoles();
    return h && w ? { hive: new Set(h), workspace: new Set(w) } : undefined;
  });
  const items = useRows("item", () => ({ kind: "item", where: { state: "open" } }));
  /** Threads holding an open item's claim, live or of unknown lease: "Settle idle threads" leaves them be. */
  const claimedThreads = createMemo<ReadonlySet<string>>(() => {
    const out = new Set<string>();
    const at = now();
    for (const i of items()) {
      const c = i.claim as Row | null | undefined;
      const lease = Number(c?.lease_until ?? 0);
      if (c && typeof c.thread === "string" && (!lease || lease > at)) out.add(c.thread);
    }
    return out;
  });
  // Every state: open, later and settled (S9; R17). Settled ones are found here even where a list hides them.
  const outcomesRead = useRowsLoaded("outcome", () => ({ kind: "outcome" }));
  const outcomes = outcomesRead.rows;
  const rules = useRows("rule", () => ({ kind: "rule" }));
  // The machines, for a remote command's standing approval: Find says its machine's name in place of the rule's key,
  // and lists it only for a machine Places has a page for.
  const nodes = useRows("node", () => ({ kind: "node" }));
  const machines = createMemo(() => nodes().filter(isMachine));
  const routines = useRows("routine", () => ({ kind: "routine" }));
  const projects = createMemo(() => new Map(m.projects().map((p) => [str(p.id), p])));
  const outcomeTitle = createMemo(() => new Map(outcomes().map((o) => [str(o.id), str(o.title)])));
  const scopeOf = (r: Row) => str(((r.scope ?? {}) as Row).project) || null;
  // A result opened is a jump across the app: Back returns to the screen it was searched from (the sidebar's on a
  // desktop, #38479).
  const close = (f: () => void) => () => (done(), asJump(f));
  // The place, while "All projects" is chosen: Home or the project.
  const placeOf = (project: string | null) => (choice().kind === "all" ? (project ? str(projects().get(project)?.name) : t("common.home")) : undefined);
  const q = () => query().trim().toLowerCase();
  const has = (...s: string[]) => s.some((x) => x.toLowerCase().includes(q()));
  const within = (project: string | null) => inChoice(choice(), project);

  // Settings is a place (Settings 1): Home's opens the list of areas, a project's its own page there.
  const openScreen = (screen: Screen, project: string | null) => close(() => (screen.kind === "settings-page" ? go(project ? settingsAt("projects", project) : settingsAt()) : go({ project, screen: screen.kind === "overview" && !phone() ? { kind: "none" } : screen })));
  // The project's own screens, then Home's, by the start of the name; any project's by its name first ("cobalt inbox").
  const goTo = createMemo<Hit[]>(() => {
    if (!q()) return [];
    return goToMatches(q(), {
      screens: SCREENS.filter(([, screen]) => screenOffered(screen)).map(([name, screen]) => ({ key: screenKey(screen), name: t(name), english: englishName(name), also: alsoFound(screen), screen })),
      here: place().project,
      projects: m.projects().map((p) => ({ id: str(p.id), name: str(p.name), archived: p.state === "archived" })),
      within,
      offered,
    }).map(({ id, name, lead, project, screen }) => ({ kind: "screen", id, name, lead, second: undefined, project, screen: true, go: openScreen(screen, project) }));
  });
  // The terminals open now (once the Terminal has listed them), by their tab's words: `MacBook Pro, zsh, work`.
  const openTerminals = createMemo<Hit[]>(() =>
    !q()
      ? []
      : (terminalOffered() ? terminalSessions() : [])
          .filter((s) => !s.exited && has(sessionLabel(s), "terminal", t("common.terminal")))
          .slice(0, 6)
          .map((s) => ({
            kind: "terminal",
            id: `terminal:${s.node}:${s.id}`,
            name: sessionLabel(s),
            second: t("common.terminal"),
            project: null,
            screen: true,
            go: close(() => go({ project: null, screen: { kind: "terminal", node: s.node, session: s.id } })),
          })),
  );

  // A project's discussions as the sidebar lists them (`listedThread`, the hub's own rules); every other thread is a
  // thread, and a hidden check-in neither.
  const threadHits = (disc: boolean): Hit[] => {
    const { keys, picked } = threads();
    const r = roles();
    return keys
      .map((id) => ({ id, t: picked[id] ?? {} }))
      .filter(({ id, t }) => has(str(t.title)) && !hubCheckIn(t["origin.hidden"]) && isSearchDiscussion(t, r, id) === disc && within(str(t.project) || null))
      .sort((a, b) => lastTurnAt(b.t) - lastTurnAt(a.t))
      .map(({ id, t }) => ({ kind: "thread", id, name: str(t.title), second: placeOf(str(t.project) || null), at: lastTurnAt(t) || undefined, project: str(t.project) || null, go: close(() => openThread(id, str(t.project) || null)) }));
  };
  // A thread found by its words shows once in all of Search: never in either group when a title hit shows it, nor in
  // both groups. The rules are the same on both sides, and read the same fields: at rest, a thread's row on this device
  // is cut (`slim_thread`) and carries no `turn_by`, but keeps `joined_at` (G15), which the hub reads too. They can
  // still differ for a moment: this device may know a reply the hub has not said yet (`joinedHere`), and a row from
  // before the hub kept `joined_at` may be a discussion to the hub by its last turn alone. The dedupe keeps such a
  // thread to one group.
  const untitled = () => t("panels.search.untitledThread");
  const withText = (k: ThreadSearchKind, titled: Hit[], seen: Iterable<string>): Cat => {
    const t = text.got()[k];
    const more = textHitsAfter(
      [...titled.map((h) => h.id), ...seen],
      t.hits,
    ).map((h) => ({ kind: "text", id: h.thread_id, name: h.title || untitled(), second: placeOf(h.project ?? null), snippet: h.snippet || h.excerpt, at: h.at, project: h.project ?? null, go: close(() => openThread(h.thread_id, h.project ?? null)) }));
    return { cat: k, hits: [...titled, ...more], text: t.state, titled: titled.length };
  };

  const cats = createMemo<Record<SearchCategory, Cat>>(() => {
    if (!q()) return { discussions: { cat: "discussions", hits: [], text: "off" }, threads: { cat: "threads", hits: [], text: "off" }, tasks: { cat: "tasks", hits: [], text: "off" }, outcomes: { cat: "outcomes", hits: [], text: "off" } };
    return {
      ...(() => {
        const disc = threadHits(true);
        const rest = threadHits(false);
        const d = withText("discussions", disc, rest.map((h) => h.id));
        const r = withText("threads", rest, [...disc.map((h) => h.id), ...d.hits.map((h) => h.id)]);
        return { discussions: d, threads: r };
      })(),
      tasks: {
        cat: "tasks",
        text: "off",
        hits: items()
          .filter((i) => has(str(i.title), str(i.body)) && within(str(i.project) || null))
          .map((i) => ({ kind: "item", id: str(i.id), name: str(i.title), second: outcomeTitle().get(str(i.outcome)) ?? placeOf(str(i.project) || null), project: str(i.project) || null, go: close(() => {
              // On its outcome's page, or its project's "Other" when it is in none.
              const to = taskPlace(str(i.project) || null, str(i.id), str(i.outcome) || null);
              if (to) go(to);
            }) })),
      },
      outcomes: {
        cat: "outcomes",
        text: "off",
        hits: sortOutcomes(outcomes().filter((o) => has(str(o.title)) && within(str(o.project) || null))).map((o) => ({
          kind: "outcome",
          id: str(o.id),
          name: str(o.title),
          // A later or settled outcome says so under its name; an open one says its place.
          second: outcomeStateWord(o.state) ?? placeOf(str(o.project) || null),
          project: str(o.project) || null,
          go: close(() => go({ project: str(o.project), screen: { kind: "outcome", id: str(o.id) } })),
        })),
      },
    };
  });

  const fixed = createMemo<Array<["panels.search.group.rules" | "common.routines", Hit[]]>>(() => {
    if (!q()) return [];
    return [
      [
        "panels.search.group.rules",
        rules().flatMap((r): Hit[] => {
          // A remote command's standing approval: by its machine's name and where it holds, opening that machine's
          // Remote commands; one revoked or a sealed thread's is never listed (its words name the key).
          if (isRemoteRule(r)) {
            const hit = remoteRuleHit(r, machines(), m.projects());
            if (!hit || !has(hit.name, hit.second) || !within(scopeOf(r))) return [];
            return [{ kind: "rule", id: str(r.id), name: hit.name, second: hit.second, project: scopeOf(r), go: close(() => go(settingsAt("places", hit.node, "remote-commands"))) }];
          }
          // A project's rules live on its wiki's Rules page, which is where one opens.
          if (!scopeOf(r) || !has(str(r.text)) || !within(scopeOf(r))) return [];
          return [{ kind: "rule", id: str(r.id), name: str(r.text), project: scopeOf(r), go: close(() => go({ project: scopeOf(r), screen: { kind: "wiki", slug: "rules" } })) }];
        }),
      ],
      [
        "common.routines",
        routines()
          .filter((r) => has(str(r.name)) && within(scopeOf(r)))
          .map((r) => ({ kind: "routine", id: str(r.id), name: str(r.name), project: scopeOf(r), go: close(() => go({ project: scopeOf(r), screen: { kind: "runs", id: str(r.id) } })) })),
      ],
    ];
  });
  // Each View and pin by its name (Wave N10), every one this member sees but those archived: opened at its own address.
  const viewsRead = useViewsLoaded();
  const views = viewsRead.views;
  const viewHits = createMemo<Hit[]>(() => {
    if (!q()) return [];
    return views()
      .map((v) => ({ v, name: viewName(v.title) }))
      .filter(({ v, name }) => v.status !== "archived" && has(name) && within(v.project))
      .map(({ v, name }) => ({ kind: "view", id: v.id, name: name || t("common.view"), second: placeOf(v.project), project: v.project, go: close(() => openView(v)) }));
  });

  /**
   * A Recent target as a row (Wave N10), its name read live where the device holds it (a thread renamed since, an
   * outcome retitled), the name it had when last opened where it does not; null for one with no name at all.
   */
  const recentHit = (e: FrecencyEntry): Hit | null => {
    const base = { kind: "recent", id: frecencyKey(e), at: e.at };
    if (e.kind === "thread") {
      const t = threads().picked[e.id];
      const name = str(t?.title) || e.title;
      const project = t ? str(t.project) || null : e.project;
      return name ? { ...base, name, project, go: close(() => openThread(e.id, project)) } : null;
    }
    if (e.kind === "outcome") {
      const name = outcomeTitle().get(e.id) || e.title;
      return name ? { ...base, name, project: e.project, go: close(() => go({ project: e.project, screen: { kind: "outcome", id: e.id } })) } : null;
    }
    if (e.kind === "view") {
      const v = views().find((x) => x.slug === e.id && x.project === e.project);
      if (v?.status === "archived") return null;
      const name = viewName(v?.title, e.title);
      return name ? { ...base, name, project: e.project, go: close(() => (v ? openView(v) : go({ project: e.project, screen: { kind: "view", slug: e.id } }))) } : null;
    }
    if (e.kind === "screen") {
      const baseName = SCREEN_NAME.get(e.id);
      const screen = SCREENS.find(([, sc]) => screenKey(sc) === e.id)?.[1];
      if (!baseName || !screen || !screenOffered(screen)) return null;
      const projectName = e.project ? str(projects().get(e.project)?.name) : "";
      return { ...base, name: screenDisplayName(t(baseName), projectName), lead: projectName.trim() || undefined, second: undefined, project: e.project, screen: true, go: openScreen(screen, e.project) };
    }
    return null;
  };
  /** A target's name now, as the device holds it: kept with a visit, for when the row is no longer held. */
  const titleOf = (t: FrecencyTarget): string | undefined =>
    t.kind === "thread" ? str(threads().picked[t.id]?.title) || undefined : t.kind === "outcome" ? outcomeTitle().get(t.id) || undefined : t.kind === "view" ? viewName(views().find((v) => v.slug === t.id && v.project === t.project)?.title) || undefined : undefined;
  /**
   * The outcomes and Views there are now, once their lists are read whole on a copy caught up (null before): what Recent
   * keeps of them (a View archived is gone too).
   */
  const present = createMemo(() => {
    if (!outcomesRead.loaded() || !viewsRead.loaded() || !status()?.caughtUp) return null;
    return {
      outcomes: new Set(outcomes().map((o) => str(o.id))),
      views: new Set(views().filter((v) => v.status !== "archived").map((v) => `${v.project ?? ""}:${v.slug}`)),
    };
  });
  return { goTo, openTerminals, cats, fixed, projects, viewHits, threads, recentHit, titleOf, roles, claimedThreads, present };
}

/** A hit's row: its project's mark, its name, a second line (the place, a task's outcome, a state, what was said) and a thread's time. */
function HitRow(props: { h: Hit; projects: Map<string, Row> }): JSX.Element {
  const h = () => props.h;
  const thread = () => (h().kind === "thread" || h().kind === "text" ? h().id : null);
  return (
    <CommandItem
      class={h().second || h().snippet ? "rr r2" : "rr"}
      value={`${h().kind}:${h().id}`}
      label={h().name}
      // A thread, or a line said in one: warmed as the pointer rests on it or presses it, as a sidebar row is (`hive/warm.ts`).
      onPointerEnter={() => thread() && warmIntent(thread()!)}
      onPointerLeave={() => thread() && cancelWarmIntent(thread()!)}
      onPointerDown={() => thread() && warm(thread()!)}
    >
      <ProjectMark project={h().project ? props.projects.get(h().project!) : undefined} icon={h().kind === "start" ? "i-compose" : undefined} />
      <span class="rn one">
        <Show when={h().lead} fallback={h().name}>
          {(lead) => (
            <span class="rnp" dir="auto">
              <span class="one">{lead()}</span>
              <span class="rnp-t">{h().name.slice(lead().length)}</span>
            </span>
          )}
        </Show>
        {/* A Start row names its project in its own words ("Message Hive in X"): never "in X" twice. */}
        <Show when={h().project && !h().screen && h().kind !== "start"}>
          <span class="sr">{t("panels.search.row.inProject", { project: str(props.projects.get(h().project!)?.name) })}</span>
        </Show>
      </span>
      <Show when={h().at}>
        <span class="ra num">{shortAgo(h().at, now())}</span>
      </Show>
      <Show when={h().snippet} fallback={
        <Show when={h().second}>
          <span class="rw one">
            {h().second}
          </span>
        </Show>
      }>
        <span class="rw one srs">
          <span class="sr">{t("panels.search.row.said")}</span>
          <For each={snippetParts(h().snippet!)}>{(p) => (p.mark ? <mark>{p.text}</mark> : <>{p.text}</>)}</For>
        </span>
      </Show>
    </CommandItem>
  );
}

/** The project choice: "All projects", "Home" and each project; a list of more than eight has its own field. */
function ProjectPick(props: { value: ProjectChoice; onChange: (c: ProjectChoice) => void; open: boolean; setOpen: (o: boolean) => void }): JSX.Element {
  const m = useModel();
  const [q, setQ] = createSignal("");
  let button: HTMLButtonElement | undefined;
  let box: HTMLDivElement | undefined;
  const live = () => m.projects().filter((p) => p.state !== "archived");
  const all = (): Array<{ c: ProjectChoice; name: string; row?: Row }> => [{ c: { kind: "all" }, name: t("panels.search.allProjects") }, { c: { kind: "home" }, name: t("common.home") }, ...live().map((p) => ({ c: { kind: "project", id: str(p.id) } as ProjectChoice, name: str(p.name), row: p }))];
  /** Home is found by its English name in any language. */
  const names = (o: { c: ProjectChoice; name: string }) => (o.c.kind === "home" ? `${o.name}\n${tIn("en", "common.home")}` : o.name).toLowerCase();
  const shown = () => all().filter((o) => !q().trim() || o.c.kind === "all" || names(o).includes(q().trim().toLowerCase()));
  const nameOf = (c: ProjectChoice) => all().find((o) => same(o.c, c))?.name ?? t("panels.search.allProjects");
  const same = (a: ProjectChoice, b: ProjectChoice) => a.kind === b.kind && (a.kind !== "project" || a.id === (b as { id: string }).id);
  const close = (back = true) => {
    props.setOpen(false);
    setQ("");
    if (back) button?.focus();
  };
  createEffect(
    () => props.open,
    (o) => {
      if (!o) return;
      requestAnimationFrame(() => box?.querySelector<HTMLElement>("input, [aria-selected=true], [role=option]")?.focus());
      const away = (e: PointerEvent) => !box?.contains(e.target as Node) && e.target !== button && !button?.contains(e.target as Node) && close(false);
      document.addEventListener("pointerdown", away, true);
      return () => document.removeEventListener("pointerdown", away, true);
    },
  );
  const walk = (e: KeyboardEvent) => {
    // Escape closes the list first; the box stays (UNIFIED_SPEC 7.1, Search, "States and keys").
    if (e.key === "Escape") return void (e.preventDefault(), e.stopPropagation(), close());
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    e.stopPropagation();
    const opts = [...(box?.querySelectorAll<HTMLElement>("[role=option]") ?? [])];
    const at = opts.indexOf(document.activeElement as HTMLElement);
    opts[Math.max(0, Math.min(opts.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
  };
  return (
    <div class="spj">
      <button ref={(b: HTMLButtonElement) => (button = b)} type="button" class="spj-b" aria-haspopup="listbox" aria-expanded={props.open ? "true" : "false"} aria-label={t("panels.search.projectPick", { name: nameOf(props.value) })} onClick={() => (props.open ? close() : props.setOpen(true))}>
        <span class="one">{nameOf(props.value)}</span>
        <Ic i="i-chev" class="ic s chv" />
      </button>
      <Show when={props.open}>
        <div ref={(d: HTMLDivElement) => (box = d)} class="spj-l" onKeyDown={walk}>
          <Show when={all().length - 2 > PROJECTS_FIELD_PAST}>
            <label class="spj-f">
              <Ic i="i-search" class="ic s" />
              <input type="search" autocorrect="off" spellcheck="false" aria-label={t("panels.search.searchProjects")} placeholder={t("panels.search.searchProjects")} value={q()} onInput={(e) => setQ(e.currentTarget.value)} />
            </label>
          </Show>
          <div role="listbox" aria-label={t("common.projects")}>
            <For each={shown()} keyed={(o) => (o.c.kind === "project" ? o.c.id : o.c.kind)}>
              {(o) => (
                <button type="button" role="option" class="spj-o" aria-selected={same(o().c, props.value) ? "true" : "false"} onClick={() => (props.onChange(o().c), close())}>
                  <Show when={o().row} fallback={<span class="pi" aria-hidden="true" />}>
                    {(r) => <ProjectIcon name={str(r().name)} icon={r().icon} class="pi" />}
                  </Show>
                  <span class="one">{o().name}</span>
                  <Show when={same(o().c, props.value)}>
                    <Ic i="i-check" class="ic s" />
                  </Show>
                </button>
              )}
            </For>
          </div>
        </div>
      </Show>
    </div>
  );
}

/** The kinds, one at a time. */
function KindPick(props: { value: SearchKind; onChange: (k: SearchKind) => void }): JSX.Element {
  return (
    <div class="skd" role="radiogroup" aria-label={t("panels.search.kinds")}>
      <For each={KINDS}>
        {(k) => (
          <button type="button" role="radio" class="skd-k" aria-checked={props.value === k.value ? "true" : "false"} onClick={() => props.onChange(k.value)}>
            {k.name}
          </button>
        )}
      </For>
    </div>
  );
}

export function Search(): JSX.Element {
  const [query, setQuery] = createSignal("");
  const [kind, setKind] = createSignal<SearchKind>("all");
  const [choice, setChoice] = createSignal<ProjectChoice>({ kind: "all" });
  const [textOn, setTextOn] = createSignal(false);
  const [listOpen, setListOpen] = createSignal(false);
  // "Show more" presses for a kind alone.
  const [more, setMore] = createSignal(0);
  const prefs = usePrefs();
  const text = useThreadText(query, textOn, choice, kind);
  const hits = useHits(query, choice, text, () => setOpen(false));
  // On a working set (Wave S3b) every project's open tasks are read a page at a time while Search is open (threads are
  // searched on the hub already): Tasks, alone, offers "Load more" once every task read is listed.
  const tasksPage = usePage("items", () => (open() ? {} : null));
  // Thread titles are matched against the threads the device holds. On a working set a hub that narrows pages
  // (`threads_page_filters`, Wave S3c) is asked for the titles holding the words, every bucket of the place chosen, once
  // they rest (`TITLE_WAIT_MS`): a settled thread older than any first page is found by its title. A hub from before it
  // is read for its newest settled threads as Search opens, and older ones wait for thread text.
  const narrows = createMemo(() => workingSetActive() && status()?.threadsPageFilters === true);
  // A hub that scopes pages too (`threads_page_scopes`): Discussions and Threads, each alone, page on their own.
  const narrowsScopes = createMemo(() => workingSetActive() && status()?.threadsPageScopes === true);
  const searchKind = createMemo(() => titleSearchKind(kind(), narrowsScopes()));
  usePage("threads", () => (open() && workingSetActive() && !narrows() ? { bucket: "settled" as const } : null));
  /**
   * The words a title search on the hub asks for: empty while Search is shut, on an older hub, with fewer than two
   * characters, or while Tasks or Outcomes alone show (`hubTitleWords`).
   */
  const titleWords = createMemo(() => (open() && narrows() ? hubTitleWords(query(), kind()) : ""));
  const [titleAsked, setTitleAsked] = createSignal("", { ownedWrite: true });
  createEffect(titleWords, (w) => {
    // No words: cleared at once. New words: asked once they rest, the wait cancelled by the next change or a close.
    if (!w) return void setTitleAsked("");
    const t = setTimeout(() => setTitleAsked(w), TITLE_WAIT_MS);
    return () => clearTimeout(t);
  });
  /** How many threads the device finds by title now, of the kind the page holds: the hub's pages count past them. */
  const titledHeld = () => titledHeldOf(hits.cats(), searchKind());
  const titlePage = usePage("threads", () => (titleAsked() && titleWords() ? titlePageQuery(titleAsked(), choice(), searchKind()) : null), { held: titledHeld });
  /** The hub's title search for the words shown has not answered yet: "Nothing found" waits for it. */
  const titleSearching = () => {
    const w = titleWords();
    if (!w) return false;
    if (titleAsked() !== w) return true;
    const st = titlePage.state();
    return st.loading || (!st.started && lineReady());
  };
  const tasksMore = (cat: SearchCategory) => cat === "tasks" && tasksPage.hasMore();
  const titleMore = (cat: SearchCategory) => (cat === "discussions" || cat === "threads") && titlePage.hasMore();
  const hubMore = (cat: SearchCategory) => tasksMore(cat) || titleMore(cat);
  /**
   * One kind alone (Tasks, Discussions or Threads), every hit read listed and the hub holding more: its row reads the
   * next page rather than listing more.
   */
  const readsHub = (g: { cat: SearchCategory; hits: unknown[] }) => kind() !== "all" && g.hits.length <= limit() && hubMore(g.cat);
  const readHub = (cat: SearchCategory) => (cat === "tasks" ? tasksPage.more() : titlePage.more());
  // A lifted category (its grip pressed, or its head dragged past 4px), and where it would land.
  const [lifted, setLifted] = createSignal<SearchCategory | null>(null);
  /** A head was dragged by the mouse and dropped: the click that follows the drop is no press on it. */
  let dragged = false;
  const [slot, setSlot] = createSignal<number | null>(null);
  /** The hits' list, where the heads are. */
  const listEl = () => (typeof document === "undefined" ? null : document.querySelector<HTMLElement>(".srw .res"));

  // Every search starts afresh: thread text off on every open and every new search (never saved), the choices at first.
  createEffect(open, (o) => {
    if (!o) return;
    setTextOn(false);
    setKind("all");
    setChoice({ kind: "all" });
    setMore(0);
    setListOpen(false);
  });
  createEffect(
    () => query().trim() === "",
    (empty) => {
      if (empty) setTextOn(false);
    },
  );
  createEffect(kind, () => void setMore(0));

  // ---- the palette (Wave N10): Recent and Actions on an empty open, Actions and Views among the hits, and "Move thread
  // to…" inside the palette itself
  const m = useModel();
  /** The member signed in: Recent is theirs alone on a device shared or paired again. */
  const member = () => status()?.member ?? null;
  const vaultOwner = useVaultOwner();
  /** A sub-mode of the palette: "Move thread to…" lists the places in the field's stead. */
  const [sub, setSub] = createSignal<"move" | null>(null, { ownedWrite: true });
  // Recent and the registry are read anew as either changes.
  const [visits, setVisits] = createSignal(0, { ownedWrite: true });
  const [registry, setRegistry] = createSignal(0, { ownedWrite: true });
  onSettled(() => {
    const a = onFrecencyChange(() => setVisits((n) => n + 1));
    const b = onPaletteRegistryChange(() => setRegistry((n) => n + 1));
    return () => (a(), b());
  });
  // Each place the member opens is a visit, wherever it was opened from (the sidebar, a link, the palette).
  createEffect(place, (p) => {
    const t = visitOf(p);
    // Kept only once the member is known: never under the shared bare key while the app is still signing in.
    if (t && member()) recordVisit({ ...t, title: hits.titleOf(t) }, { member: member() });
  });
  // Recent forgets an outcome deleted and a View deleted or archived, once both lists are read whole on a copy caught
  // up: never from a copy still filling in.
  createEffect(
    () => ({ have: hits.present(), who: member() }),
    ({ have, who }) => {
      if (!have || !who) return;
      pruneFrecency((e) => (e.kind === "outcome" ? have.outcomes.has(e.id) : e.kind === "view" ? have.views.has(`${e.project ?? ""}:${e.id}`) : true), { member: who });
    },
  );
  // Closed any way (a hit or a command picked, ⌘K, Escape, the phone's Back): the next open starts afresh, on Recent
  // and Actions.
  createEffect(open, (o) => {
    if (!o) {
      setSub(null);
      setQuery("");
    }
  });
  // What "Settle idle threads" must never settle, read only while the palette is open (as the sidebar's Waiting fold
  // reads them while it is on): a queued or running job whose end wakes a thread, a pending wake, and any open Ask.
  const queuedJobSpec = (): ListSpec | null => (open() ? { kind: "job", where: { notify_on_end: true, state: "queued" } } : null);
  const runningJobSpec = (): ListSpec | null => (open() ? { kind: "job", where: { notify_on_end: true, state: "running" } } : null);
  const wakeSpec = (): ListSpec | null => (open() ? { kind: "wake", where: { state: "pending", "target.kind": "thread" } } : null);
  const askSpec = (): ListSpec | null => (open() ? { kind: "ask", where: { state: "open" } } : null);
  const queuedJobPicks = usePicks(queuedJobSpec, ["notify_thread", "thread"]);
  const runningJobPicks = usePicks(runningJobSpec, ["notify_thread", "thread"]);
  const wakePicks = usePicks(wakeSpec, ["target.thread"]);
  const askPicks = usePicks(askSpec, ["thread"]);
  // The picks start empty before the device's copy answers: until all four lists have, nothing is offered as idle.
  const safetyLoaded = [useListLoaded(queuedJobSpec), useListLoaded(runningJobSpec), useListLoaded(wakeSpec), useListLoaded(askSpec)];
  const safetyReady = () => safetyLoaded.every((l) => l() !== undefined);
  const jobThreads = createMemo(() => jobWaiters([...Object.values(queuedJobPicks().picked), ...Object.values(runningJobPicks().picked)]));
  const wakeThreads = createMemo(() => new Set(Object.values(wakePicks().picked).map((w) => w["target.thread"]).filter((t): t is string => typeof t === "string")));
  const askedThreads = createMemo(() => {
    const out = new Set(m.needsThread());
    for (const a of Object.values(askPicks().picked)) if (typeof a.thread === "string") out.add(a.thread);
    return out;
  });
  const apple = isApplePlatform();
  // New thread's ⌘N / Ctrl+N reaches the app outside a browser tab only (the apps, an installed PWA).
  const newShortcutWorks = getPlatform().kind !== "web" || (typeof matchMedia === "function" && matchMedia("(display-mode: standalone)").matches);
  const shownThread = () => {
    const sc = place().screen;
    return sc.kind === "thread" ? sc.id : null;
  };
  const threadRow = useRow("thread", () => (open() ? shownThread() : null));
  const ctx = createMemo<PaletteContext>(() => {
    const p = place();
    const tid = shownThread();
    const row = threadRow();
    const asks = m.asks();
    const order = queueIds(groupsOf(asks));
    const first = order[0] ? asks.find((a) => str(a.id) === order[0]) : undefined;
    const picks = hits.threads();
    return {
      project: p.project,
      // Named for a command bound to the place shown (Settle idle threads' `2 in Cobalt`), whatever the scope pick reads.
      placeName: p.project ? str(hits.projects().get(p.project)?.name) || null : t("common.home"),
      screen: p.screen.kind,
      homeInbox: isHomeScope(inboxScopeOf(p)),
      thread: tid ? { id: tid, title: str(row?.title), project: row ? str(row.project) || null : p.project, pinned: row?.pinned === true, movable: !str(((row?.assistant ?? {}) as Row).contact_id) } : null,
      theme: shownTheme(),
      shown: mode() === "paper" ? "light" : "dark",
      asks: { count: order.length, first: first ? { id: str(first.id), project: m.projectOf(first) || null } : null },
      deliverable: { beside: !!tid && !!besideOf(tid), screen: p.screen.kind === "deliverable" },
      idle: open() && safetyReady() && hits.roles() && status()?.caughtUp ? idleThreads(picks.keys, picks.picked, { project: p.project, current: tid, roles: hits.roles(), claimed: hits.claimedThreads(), asked: askedThreads(), jobThreads: jobThreads(), wakeThreads: wakeThreads(), drafted: hasDraft, at: now() }) : [],
      apple,
      newShortcutWorks,
      canBack: canGoBack(),
      canForward: canGoForwardHistory(),
      vaultAdd: hasFeature("composer_superpowers") && vaultOwner(),
    };
  });
  const commands = createMemo<PaletteCommand[]>(() => (registry(), open() ? paletteCommands(ctx(), BUILT_IN) : []));
  /** The Actions listed: on an empty open the contextual ones and those run most; with words, those the words find. */
  const actions = createMemo<PaletteCommand[]>(() => {
    if (!open() || sub() || kind() !== "all") return [];
    const q = query().trim();
    if (q) return matchCommands(commands(), q);
    visits();
    // One more where Add item to vault is offered, so it takes the place of none that was listed.
    return emptyActions(commands(), ctx(), commandScores(frecencyEntries({ member: member() }), Date.now()), EMPTY_ACTIONS_LIMIT + (ctx().vaultAdd ? 1 : 0));
  });
  /** Recent, on an empty open: up to five places by frecency, never the one shown now. */
  const recent = createMemo<Hit[]>(() => {
    visits();
    if (!open() || sub() || kind() !== "all" || query().trim()) return [];
    const here = visitOf(place());
    const hereKey = here ? frecencyKey(here) : null;
    const seen = new Set<string>();
    const out: Hit[] = [];
    for (const e of ranked(frecencyEntries({ member: member() }), Date.now(), { keep: (x) => x.kind !== "command" && frecencyKey(x) !== hereKey })) {
      // A thread moved since is one target: listed once, where it is now.
      const once = e.kind === "thread" ? `thread:${e.id}` : frecencyKey(e);
      if (seen.has(once) || (e.kind === "thread" && e.id === here?.id && here.kind === "thread")) continue;
      const h = hits.recentHit(e);
      if (!h) continue;
      seen.add(once);
      out.push(h);
      if (out.length >= 5) break;
    }
    return out;
  });
  const views = () => (kind() === "all" && !sub() ? hits.viewHits() : []);
  /** Opens "Move thread to…": the field cleared for a place's name, the focus kept in it. */
  const enterMove = () => {
    setQuery("");
    setSub("move");
    requestAnimationFrame(() => document.querySelector<HTMLElement>(".srw .pcm input")?.focus());
  };
  /** Back from a sub-mode to the palette, the field cleared. */
  const leaveSub = () => {
    setSub(null);
    setQuery("");
    requestAnimationFrame(() => document.querySelector<HTMLElement>(".srw .pcm input")?.focus());
  };
  const fx: PaletteEffects = { ...EFFECTS, moveThread: enterMove };
  /** A command run: counted for its rank, the palette closed unless the command keeps it open, then done. */
  const runCommand = (c: PaletteCommand) => {
    const at = ctx();
    if (member()) recordVisit({ kind: "command", id: c.id, project: null, title: c.title }, { member: member() });
    // Done: the next open starts empty, on Recent and Actions (a close from here is not the dialog's own, which clears).
    if (!c.keepOpen) (setOpen(false), setQuery(""));
    // A command of another screen's that throws is its own fault: the palette is closed and the app goes on.
    try {
      asJump(() => c.run(at, fx));
    } catch (err) {
      console.error("palette command failed:", c.id, err);
    }
  };
  /** The places "Move thread to…" lists: Home, then every open project, the thread's own place among them. */
  const moveList = createMemo<MoveRow[]>(() => (sub() === "move" ? moveRows(m.projects(), ctx().thread?.project ?? null) : []));
  const moveShown = () => findMoveRows(moveList(), query());
  const pickMove = (r: MoveRow) => {
    const t = ctx().thread;
    if (!t || r.here) return;
    setOpen(false);
    setSub(null);
    setQuery("");
    // The head's "Move to" move (`thread/MoveTo.tsx`): moved at once, the screen following it over the same entry, a
    // toast with Undo (an Open once the screen has gone elsewhere), and a refusal said as the thread goes back.
    const from = moveList().find((x) => x.here);
    const sc = place().screen;
    moveThreadSaid({ thread: t.id, to: r, from, backTo: from ? from.id : t.project, title: t.title || undefined, follow: sc.kind === "thread" && sc.id === t.id });
  };

  // Escape in an empty search closes it at once: one press, heard first so that no other listener keeps it or acts on
  // it too. Words in the field are cleared first (the field's own Escape); an open project list or a lifted head takes
  // the press for itself.
  createEffect(open, (shown) => {
    if (!shown) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
      if (query() !== "" || listOpen() || lifted() !== null) return;
      if (!(e.target instanceof Element) || !e.target.closest(".srw .pcm")) return;
      // In "Move thread to…", Escape goes back to the palette, which stays open.
      if (sub()) return void (e.preventDefault(), e.stopPropagation(), leaveSub());
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
    };
    window.addEventListener("keydown", esc, true);
    return () => window.removeEventListener("keydown", esc, true);
  });

  /** The categories shown: in the member's order while every kind shows, else the one chosen. */
  const shownCats = createMemo<Cat[]>(() => {
    const k = kind();
    const c = hits.cats();
    if (sub()) return [];
    const order = k === "all" ? prefs.order() : [k];
    // A category shows while it holds a hit, or asks or failed to ask for thread text.
    return order.map((x) => c[x]).filter((g) => g.hits.length > 0 || g.text === "wait" || g.text === "fail");
  });
  /**
   * Go to's screens, then the terminals open. Open Settings (Actions, just above) opens the place shown's Settings:
   * while it is listed, Go to never lists that same page again under it (`sett`), only Home's or another place's.
   */
  const goTo = () => {
    if (kind() !== "all" || sub()) return [];
    const opensHere = actions().some((c) => c.id === "settings");
    const here = `settings-page:${place().project ?? "home"}`;
    return [...hits.goTo().filter((h) => !(opensHere && h.kind === "screen" && h.id === here)), ...hits.openTerminals()];
  };
  /**
   * The words typed, as a message: to the Hive of the project shown (or the one searched in), and to the assistant.
   * A press opens a new thread there with the words in its composer, after any draft it holds (`seedStart`); nothing
   * is sent until the member sends it. A jump, as every hit is. Last, so what is found
   * always comes first; first when nothing is.
   */
  const starts = createMemo<Hit[]>(() => {
    const words = query().trim();
    if (!open() || !words || sub() || kind() !== "all") return [];
    const start = (to: string | null) => () => {
      setOpen(false);
      setQuery("");
      asJump(() => {
        seedStart(to, words);
        go({ project: to, screen: { kind: "new" } });
      });
    };
    return startOffers({
      words,
      choice: choice(),
      here: place().project,
      projectName: (id) => str(m.projects().find((p) => str(p.id) === id)?.name),
      assistant: str(m.workspace()?.assistant_name) || ASSISTANT_NAME,
    }).map((o) => ({ kind: "start", id: o.id, name: o.name, second: words, project: o.to, go: start(o.to) }));
  });
  const fixed = () => (kind() === "all" && !sub() ? hits.fixed().filter(([, h]) => h.length) : []);
  // The two ways to search wider, offered with Nothing found: thread text (not on a phone) and every project.
  const widerText = () => !textOn() && !phone() && (kind() === "all" || kind() === "discussions" || kind() === "threads");
  const widerProjects = () => choice().kind !== "all";
  const nothing = () => !!query().trim() && !sub() && !actions().length && !views().length && !goTo().length && !fixed().length && !shownCats().length && !titleSearching();
  const limit = () => shownOf(kind(), more());

  const byValue = createMemo(() => {
    const map = new Map<string, () => void>();
    if (sub() === "move") {
      for (const r of moveShown()) if (!r.here) map.set(`move:${r.id ?? "home"}`, () => pickMove(r));
      return map;
    }
    for (const c of actions()) map.set(`cmd:${c.id}`, () => runCommand(c));
    for (const h of [...recent(), ...goTo(), ...starts(), ...views().slice(0, limit()), ...fixed().flatMap(([, x]) => x.slice(0, limit()))]) map.set(`${h.kind}:${h.id}`, h.go);
    for (const g of shownCats()) {
      if (kind() === "all" && prefs.folded(g.cat)) continue;
      for (const h of g.hits.slice(0, limit())) map.set(`${h.kind}:${h.id}`, h.go);
      // "Show all" chooses the kind; "Show more" lists 20 more.
      map.set(`more:${g.cat}`, () => (readsHub(g) ? readHub(g.cat) : kind() === "all" ? setKind(g.cat) : setMore((n) => n + 1)));
    }
    return map;
  });

  // ---- the move of a category: its grip (at once), its head by a mouse past 4px, the Up and Down keys on the grip
  const say = (cat: SearchCategory, order: SearchCategory[]) => announce(movedWords(CATEGORY_NAMES[cat], order.indexOf(cat) + 1, order.length));
  const moveBy = (cat: SearchCategory, by: number) => {
    const next = moveCategory(prefs.order(), cat, by);
    if (!next) return;
    prefs.setOrder(next);
    say(cat, next);
    // The focus stays on the grip of the category moved.
    requestAnimationFrame(() => listEl()?.querySelector<HTMLElement>(`[data-cat="${cat}"] .scg-g`)?.focus());
  };
  /** Where a pointer at `y` would drop the lifted category: an index into the order as shown. */
  const slotAt = (y: number) => {
    const heads = [...(listEl()?.querySelectorAll<HTMLElement>("[data-cat]") ?? [])];
    const at = heads.findIndex((h) => y < h.getBoundingClientRect().top + h.getBoundingClientRect().height / 2);
    return at < 0 ? heads.length : at;
  };
  const lift = (cat: SearchCategory, e: PointerEvent, grip: boolean) => {
    if (kind() !== "all" || e.button !== 0) return;
    dragged = false;
    const start = e.clientY;
    let up = grip;
    const target = e.currentTarget as HTMLElement;
    if (up) {
      e.preventDefault();
      setLifted(cat);
      target.setPointerCapture?.(e.pointerId);
    }
    const move = (ev: PointerEvent) => {
      if (!up && Math.abs(ev.clientY - start) > LIFT_PX) ((up = true), setLifted(cat), target.setPointerCapture?.(ev.pointerId));
      if (up) setSlot(slotAt(ev.clientY));
    };
    const stop = (put: boolean) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", escape, true);
      const to = slot();
      setLifted(null);
      setSlot(null);
      if (!put || to === null) return;
      const shown = shownCats().map((g) => g.cat);
      // A drop between shown heads: before the one it lands on, after the last shown one otherwise.
      const order = prefs.order();
      const rest = order.filter((c) => c !== cat);
      const others = shown.filter((c) => c !== cat);
      const before = shown.slice(to).find((c) => c !== cat);
      const at = before ? rest.indexOf(before) : others.length ? rest.indexOf(others[others.length - 1]!) + 1 : order.indexOf(cat);
      const next = dropCategory(order, cat, at);
      if (next.join() === order.join()) return;
      prefs.setOrder(next);
      say(cat, next);
    };
    // A drop that lifted the head is no press: the click the head gets after it does not fold it (P2-1).
    const end = () => ((dragged = up && !grip), stop(up));
    const cancel = () => stop(false);
    // Escape puts a lifted head back.
    const escape = (ev: KeyboardEvent) => ev.key === "Escape" && up && (ev.preventDefault(), ev.stopPropagation(), stop(false));
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", escape, true);
  };

  const filterRow = () => (
    <div class="sfr" role="group" aria-label={t("panels.search.filters")}>
      <Show when={phone()}>
        <ProjectPick value={choice()} onChange={setChoice} open={listOpen()} setOpen={setListOpen} />
      </Show>
      <KindPick value={kind()} onChange={setKind} />
      <Show when={!phone()}>
        <Toggle class="stx" label={t("panels.search.threadText")} checked={textOn()} onChange={setTextOn} />
      </Show>
    </div>
  );

  const Category = (p: { g: Cat }) => {
    const g = () => p.g;
    const name = () => CATEGORY_NAMES[g().cat];
    const alone = () => kind() !== "all";
    const isFolded = () => !alone() && prefs.folded(g().cat);
    const headId = () => `scg-${g().cat}`;
    const waiting = () => g().text === "wait";
    return (
      <div class={{ rg: true, scg: true, lift: lifted() === g().cat }} role="group" aria-labelledby={headId()} data-cat={g().cat}>
        <div class={{ rgl: true, "scg-h": true, "scg-over": slot() !== null && shownCats()[slot()!]?.cat === g().cat && lifted() !== g().cat }}>
          <Show when={!alone()} fallback={<span id={headId()} class="scg-n">{name()}</span>}>
            <button
              type="button"
              id={headId()}
              class="scg-t"
              aria-expanded={isFolded() ? "false" : "true"}
              onClick={() => (dragged ? (dragged = false) : prefs.fold(g().cat, !isFolded()))}
              onPointerDown={(e: PointerEvent) => e.pointerType === "mouse" && lift(g().cat, e, false)}
            >
              <span class="scg-n">{name()}</span>
              <span class="scg-c num">{g().hits.length}</span>
              <Ic i="i-chev" class="ic s chv" />
            </button>
          </Show>
          <Show when={waiting()}>
            <Spin label={t("panels.search.threadText.searching")} />
          </Show>
          <Show when={!alone()}>
            <button
              type="button"
              class="scg-g"
              aria-label={t("panels.search.move", { name: name() })}
              title={t("panels.search.move", { name: name() })}
              onPointerDown={(e: PointerEvent) => lift(g().cat, e, true)}
              onKeyDown={(e: KeyboardEvent) => {
                if (e.key === "ArrowUp" || e.key === "ArrowDown") (e.preventDefault(), e.stopPropagation(), moveBy(g().cat, e.key === "ArrowUp" ? -1 : 1));
              }}
            >
              <Ic i="i-grip" class="ic s" />
            </button>
          </Show>
        </div>
        <Show when={!isFolded() && lifted() === null}>
          <For each={g().hits.slice(0, limit())} keyed={(h) => `${h.kind}:${h.id}`}>
            {(h) => <HitRow h={h()} projects={hits.projects()} />}
          </For>
          <Show when={g().text === "fail"}>
            <p class="stf" role="alert">
              <span>{t("panels.search.threadText.failed")}</span>
              <button type="button" class="lk" onClick={() => text.retry()}>
                {t("common.tryAgain")}
              </button>
            </p>
          </Show>
          <Show when={g().hits.length > limit() || hubMore(g().cat)}>
            <CommandItem class="rr mo" value={`more:${g().cat}`} label={readsHub(g()) ? t("panels.search.loadMore") : alone() ? t("panels.search.showMore") : t("panels.search.showAllOf", { name: name() })}>
              <span>{readsHub(g()) ? t("panels.search.loadMore") : alone() ? t("panels.search.showMore") : t("panels.search.showAll")}</span>
            </CommandItem>
          </Show>
        </Show>
      </div>
    );
  };

  const Fixed = (p: { name: string; hits: Hit[] }) => (
    <CommandGroup class="rg">
      <CommandGroupLabel class="rgl">{p.name}</CommandGroupLabel>
      <For each={p.hits.slice(0, limit())} keyed={(h) => `${h.kind}:${h.id}`}>
        {(h) => <HitRow h={h()} projects={hits.projects()} />}
      </For>
    </CommandGroup>
  );

  /** An Action's row: its icon, its name, then a token and the shortcut that really runs it, at the end. */
  const ActionRow = (p: { c: PaletteCommand }) => (
    <CommandItem class="rr pa" value={`cmd:${p.c.id}`} label={p.c.title}>
      <Ic i={p.c.icon ?? "i-bolt"} class="ic s pai" />
      <span class="rn one">{p.c.title}</span>
      <Show when={p.c.meta || p.c.shortcut}>
        <span class="ra pam">
          <Show when={p.c.meta}>
            <span class="pat num">{p.c.meta}</span>
          </Show>
          <Show when={p.c.shortcut}>{(k) => <Kbd keys={k()} />}</Show>
        </span>
      </Show>
    </CommandItem>
  );

  const Actions = (p: { list: PaletteCommand[] }) => (
    <CommandGroup class="rg">
      <CommandGroupLabel class="rgl">{t("panels.search.group.actions")}</CommandGroupLabel>
      <For each={p.list} keyed={(c) => c.id}>
        {(c) => <ActionRow c={c()} />}
      </For>
    </CommandGroup>
  );

  /** "Move thread to…": Home and every open project, the thread's own place a line that reads "Here now". */
  const MoveList = () => (
    <CommandGroup class="rg">
      <CommandGroupLabel class="rgl">{t("common.projects")}</CommandGroupLabel>
      <For each={moveShown()} keyed={(r) => r.id ?? "home"}>
        {(r) => (
          <Show
            when={!r().here}
            fallback={
              <div class="rr pmh" role="option" aria-disabled="true" aria-selected="false">
                <MovePlaceMark r={r()} />
                <span class="rn one">{r().name}</span>
                <span class="ra">{t("panels.search.meta.hereNow")}</span>
              </div>
            }
          >
            <CommandItem class="rr" value={`move:${r().id ?? "home"}`} label={r().name}>
              <MovePlaceMark r={r()} />
              <span class="rn one">{r().name}</span>
            </CommandItem>
          </Show>
        )}
      </For>
    </CommandGroup>
  );

  /** The sub-mode named in the field's row: pressed, back to the palette. */
  const SubChip = () => (
    <button type="button" class="psub" aria-label={t("panels.search.sub.moveBack")} title={t("panels.search.sub.back")} onClick={() => leaveSub()}>
      <span class="one">{t("panels.search.sub.move")}</span>
      <Ic i="i-x" class="ic s" />
    </button>
  );

  // A component, made where it is drawn: inside <Command>, whose context CommandInput reads. JSX kept in a constant is
  // made at once, outside it, and halts the app as it starts ("<CommandInput> must be used inside <Command>").
  const SearchField = () => (
    <>
      <CommandInput aria-label={t("common.search")} placeholder={t(sub() ? "panels.search.field.project" : "common.search")} autocomplete="off" autocorrect="off" spellcheck="false" />
      <Show when={query().length > 0}>
        <button type="button" class="ib clr" aria-label={t("panels.search.field.clear")} onClick={() => setQuery("")}>
          <Ic i="i-x" class="ic s" />
        </button>
      </Show>
    </>
  );

  return (
    <Dialog open={open()} onOpenChange={(o: boolean) => (setOpen(o), o || setQuery(""))}>
      <div class="s10h srw">
        <DialogBackdrop class="veil" />
        <DialogContent class={phone() ? "srp" : "pal"}>
          <DialogTitle class="sr">{t("common.search")}</DialogTitle>
          <Command
            class="pcm"
            query={query()}
            onQueryChange={(q: string) => setQuery(q)}
            filter={() => true}
            onAction={(v: string) => byValue().get(v)?.()}
          >
            <Show
              when={phone()}
              fallback={
                <div class={query().trim() || sub() ? "pf" : "pf nilq"}>
                  <Ic i="i-search" class="ic s" />
                  <Show when={sub()}>
                    <SubChip />
                  </Show>
                  <SearchField />
                  <Show when={!sub()}>
                    <ProjectPick value={choice()} onChange={setChoice} open={listOpen()} setOpen={setListOpen} />
                  </Show>
                </div>
              }
            >
              {/* On a phone the search is the screen (board 10h): back, and the field in the header. */}
              <header class="pgh">
                {/* Back leaves "Move thread to…" first, then Search. */}
                <button type="button" class="ib" aria-label={t("common.back")} onClick={() => (sub() ? leaveSub() : setOpen(false))}>
                  <Ic i="i-back" />
                </button>
                <div class="pf">
                  <Show when={sub()}>
                    <SubChip />
                  </Show>
                  <SearchField />
                </div>
                <SyncChromeStatus />
                <SyncHeadLine />
              </header>
              <SyncOfflineBar />
            </Show>
            <Show when={!sub()}>
              {filterRow()}
              {/* The phone: the switch is a row of its own once there are words. */}
              <Show when={phone() && query().trim()}>
                <Toggle class="stx stx-row" label={t("panels.search.threadText")} checked={textOn()} onChange={setTextOn} />
              </Show>
            </Show>
            <CommandList class="res" aria-label={t("panels.search.results")}>
              <Show when={sub() === "move" && moveShown().length > 0}>
                <MoveList />
              </Show>
              {/* An empty open: where the member was lately, then what can be done here. */}
              <Show when={recent().length}>
                <Fixed name={t("panels.search.group.recent")} hits={recent()} />
              </Show>
              <Show when={actions().length}>
                <Actions list={actions()} />
              </Show>
              <Show when={goTo().length}>
                <Fixed name={t("panels.search.group.goTo")} hits={goTo()} />
              </Show>
              <For each={shownCats()} keyed={(g) => g.cat}>
                {(g) => <Category g={g()} />}
              </For>
              <Show when={views().length}>
                <Fixed name={t("common.views")} hits={views()} />
              </Show>
              <For each={fixed()} keyed={([name]) => name}>
                {(f) => <Fixed name={t(f()[0])} hits={f()[1]} />}
              </For>
              <Show when={starts().length}>
                <Fixed name={t("common.start")} hits={starts()} />
              </Show>
            </CommandList>
            <Show when={sub() === "move" && !moveShown().length}>
              <div class="nil snil" role="status">
                <span>{t("panels.search.noMatch")}</span>
              </div>
            </Show>
            {/* Under the Start offers nothing is said to be missing: only the ways to search wider stay, and with none
                of them the box is not drawn at all (no empty band under the offers). */}
            <Show when={nothing() && (starts().length === 0 || widerText() || widerProjects())}>
              <div class="nil snil" role={starts().length === 0 ? "status" : undefined}>
                <Show when={starts().length === 0}>
                  <span>{t("panels.search.nothing")}</span>
                </Show>
                <Show when={widerText()}>
                  <button type="button" class="lk" onClick={() => setTextOn(true)}>
                    {t("panels.search.threadText")}
                  </button>
                </Show>
                <Show when={widerProjects()}>
                  <button type="button" class="lk" onClick={() => setChoice({ kind: "all" })}>
                    {t("panels.search.everyProject")}
                  </button>
                </Show>
              </div>
            </Show>
          </Command>
        </DialogContent>
      </div>
    </Dialog>
  );
}
