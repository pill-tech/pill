// A View on its own screen (Sidebar Pages S4, Surface 3), at `#/view/<slug>` or `#/p/<project>/view/<slug>`: the
// app's slim bar (44px on the desktop with no Back, 52px pushed with Back on a phone, the dock away) over the View's
// sandboxed frame. The bar holds its icon and title (no "Updated … ago": a View's edit time is not its data's), Refresh
// for a View with datasets, and its actions (Edit with agent, History, About this view, Rename, Move to…, Copy link,
// Hide from / Pin to sidebar, Delete view). On a hub that offers it, Customize stands in Edit with agent's place: its panel
// (`CustomizePanel.tsx`) opens beside the View's page, at `…/customize`, with the frame left as it is.
//
// The frame is the S3 runtime's (`mountPage`): the live Dark/Light and frame/pointer tokens pushed in, the member's own
// store synced across devices, its route kept in the address, the app's overlays for its menus, confirms, selects and
// toasts, and its approval bar for an action its machine's owner has not approved (`ApprovalBar`). A new version reloads
// it in place, or waits as "New version ready" while something typed in it is unsaved. A crash, or no `pill.ready()` in
// 5 s, is told against the version that failed; then the last good version is shown in its place, under a bar that
// names both (`v3 failed`, `Showing v2`, Retry, Fix with agent). The full fallback (Roll back to the last good
// version, or Fix with agent: an unsent brief) is shown only with no other version to show, or when that one fails too.
//
// An earlier version may be looked at in the frame's place (History, Preview): read only, under a bar that names it, with
// nothing acked, reported, leased or kept of it. Its host answers reads alone (`readOnlyHost`).
//
// The View is never handed the member's sidebar (#19528 Note 4): its host (`viewHost.ts`) knows this View alone.

import { Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Page } from "../kit/Page";
import { Btn, IconBtn } from "../kit/Button";
import { Menu, type MenuLine } from "../kit/Menu";
import { closeContextMenu, contextMenuState, isRtl, openContextMenu } from "../kit/ContextMenu";
import { appLocked } from "../shell/appLockState";
import { Confirm } from "../kit/Sheet";
import { Empty, Fail, Skeleton } from "../kit/States";
import { toast } from "../kit/Toast";
import { copyText } from "../clipboard";
import { useModel } from "../model";
import { discussBrief, go, goBack, hashOf, openThread, phone, place, pressedSinceStep, previousPlace, replacePlace, taskPlace, type Place } from "../route";
import { dropSidebarPeek, holdSidebarFocus, sidebarWidth } from "../shell/SidebarResize";
import { columnTakes } from "../shell/sidebarResize";
import { shownScreen } from "../shell/shownPlace";
import { ScreenTrail } from "../shell/ScreenTrail";
import { hubConfig, read, status, the, useRows } from "../sync";
import { hasFeature } from "../features";
import { mode } from "../theme";
import { Ic, str } from "../ui";
import { holdReload } from "../shell/unsaved";
import { LEFT, SILENT } from "../shell/frameGuard";
import { kitCss, mountPage, BundleCache, idbStore, createHostAuth } from "../sidebar-pages";
import type { AuthClient } from "../sidebar-pages/auth-sheet";
import type { Fault, PageMount, ThemeState } from "../sidebar-pages";
import type { OpenTarget } from "../sidebar-pages/types";
import { KIT_VERSION } from "../sidebar-pages/types";
import { blockOf, type Block, type Control, type Kept } from "../sidebar-pages/customize";
import { viewDiscussion } from "./discuss";
import { ICON_NAMES } from "../sidebar-pages/icons";
import { makeLeaveReport } from "./leaveReport";
import { ViewIcon, viewBadges } from "./ViewIcon";
import { makeHost, notApproved, readOnlyHost } from "./viewHost";
import { ApprovalBar, useApprovers } from "./ApprovalBar";
import { allowedHosts, disallow, makeLinks, pillAddresses } from "./links";
import { openPage, opensUnpressed } from "../settings/oauthCapture";
import { getPlatform } from "../platform";
import { DataAge, useDatasets } from "./DataAge";
import { ViewSwitcher } from "./ViewSwitcher";
import { dragViewTitle } from "./viewDrag";
import { makeOverlays } from "./HostOverlays";
import { HistorySheet } from "./HistorySheet";
import { AboutSheet } from "./AboutSheet";
import { RenameSheet } from "./RenameSheet";
import "./icon-choice.css";
import { MoveSheet } from "./MoveSheet";
import { DataSourcesSheet } from "./DataSourcesSheet";
import { CustomizePanel, PANEL_ID, settingsFor } from "./CustomizePanel";
import { BAR_WORDS_FROM, SIDE_FROM, customOf, foldsFor, panelWidth, rowsIn, saveWidth, savedWidth, valuesIn } from "./customize";
import { SetupHost } from "../settings/integrations/SetupSheet";
import type { Contracts } from "./contracts";
import { editViewBrief, fixViewBrief, type FaultKind } from "./briefs";
import { deleteView, hideView, pinView, readyAck, reportError, revertView } from "./commands";
import { viewPlace, viewsPlace } from "./data";
import { dataNow, iconOf, kitAt, layoutCss, pendingActions, refreshable, runRefresh, titleOf, VIEW_READY_MS, type ViewLayout, type ViewRow } from "./model";
import { frameFonts } from "./fonts";
import { takeUpdate, stockUpdateToast, useStockUpdates } from "./stockUpdates";
import { palette, shadeFor } from "../appearance/active";
import { accentOn } from "../appearance/palettes";
import { deviceInForce, prefsInForce } from "../appearance/store";
import "../i18n/catalogs/en/views";
import "../i18n/catalogs/en/viewRows";
import { activeLocale } from "../i18n/store";
import { t as tr } from "../i18n/t";

/** Bundles kept on this device by their hash, so a View opens without a round trip once seen (S3 cache). */
let cache: BundleCache | null = null;
function bundles(): BundleCache | null {
  if (cache) return cache;
  try {
    cache = typeof indexedDB === "undefined" ? null : new BundleCache(idbStore());
  } catch {
    cache = null;
  }
  return cache;
}

/**
 * A View's live HTML: from this device's cache by its hash, else the hub's (`sidebar_page.read` with `html`). The hub
 * answers with its own live version, which may be a newer one than this row's (its change still on its way here): then
 * the row's own is read, so what is mounted as a version, and under what its author was allowed, is that version.
 */
export async function bundleOf(v: Pick<ViewRow, "id" | "bundle" | "version">): Promise<string> {
  const fetch = async () => {
    const got = await read<{ html?: unknown; read_version?: unknown }>("sidebar_page.read", { page: v.id, html: true });
    if (typeof got.read_version === "number" && got.read_version !== v.version) return (await bundleAt(v.id, v.version)).html;
    return str(got.html);
  };
  const sha = v.bundle.replace(/^sha256:/, "");
  const c = bundles();
  if (!sha || !c?.enabled) return fetch();
  try {
    return await c.load(sha, fetch);
  } catch {
    return fetch();
  }
}

/**
 * A kept version's HTML (`sidebar_page.read` with `version`): the last good one, shown when the live one fails. And
 * whether that version declared Data Contract slots (the hub leases slots for the live version alone).
 */
export async function bundleAt(page: string, version: number): Promise<{ html: string; slots: boolean }> {
  const got = await read<{ html?: unknown; versions?: unknown }>("sidebar_page.read", { page, version, html: true });
  const html = str(got.html);
  if (!html) throw new Error(`version ${version} has no page`);
  const kept = Array.isArray(got.versions) ? (got.versions as Array<{ version?: unknown; contracts?: unknown }>).find((x) => x?.version === version) : undefined;
  return { html, slots: Array.isArray(kept?.contracts) && kept.contracts.length > 0 };
}

/** A View's own localStorage as the member left it, from any device (`__ls__:` keys of their own store). */
async function localStorageOf(page: string): Promise<Record<string, string>> {
  try {
    const got = await read<{ keys?: Array<{ key?: unknown; value?: unknown }> }>("sidebar_page.store_get", { page, scope: "member", prefix: "__ls__:", max_bytes: 256 * 1024 });
    const out: Record<string, string> = {};
    for (const e of got.keys ?? []) if (typeof e.key === "string" && typeof e.value === "string") out[e.key.replace(/^__ls__:/, "")] = e.value;
    return out;
  } catch {
    return {};
  }
}

const COARSE = typeof window !== "undefined" ? window.matchMedia("(pointer: coarse)") : null;
const [coarse, setCoarse] = createSignal(!!COARSE?.matches);
COARSE?.addEventListener("change", () => setCoarse(!!COARSE?.matches));

/** How the app is drawn around a View now: pushed into its frame live. */
function themeNow(): ThemeState {
  const safe = typeof document !== "undefined" ? parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--u-safe-b")) || 0 : 0;
  const shade = shadeFor(mode());
  return { mode: shade, frame: phone() ? "phone" : "desk", pointer: coarse() ? "coarse" : "fine", safeB: safe, kb: 0, palette: palette(), accent: accentOn(prefsInForce().accent, palette()[shade], shade), scale: deviceInForce().fontScale / 100 };
}

const [windowW, setWindowW] = createSignal(typeof window !== "undefined" ? window.innerWidth : 1440, { ownedWrite: true });
if (typeof window !== "undefined") window.addEventListener("resize", () => setWindowW(window.innerWidth));
const device = (): Storage | null => {
  try {
    return localStorage;
  } catch {
    return null;
  }
};
/** The width the Customize panel was dragged to on this device; null for its own. */
const [wanted, setWanted] = createSignal<number | null>(savedWidth(device()), { ownedWrite: true });
/** How many pages of a slot's rows are read for a setting's options: enough for the 100 it shows. */
const OPTION_PAGES = 5;

/** The most a menu waits for the press that asked for it to give the View's frame the focus (a View may ask with no press). */
const FOCUS_MOST_MS = 200;

export function ViewScreen(props: { view: Accessor<ViewRow> }): JSX.Element {
  const m = useModel();
  const v = props.view;
  const projectName = () => (v().project ? str(m.projects().find((p) => p.id === v().project)?.name) || null : null);
  const [state, setState] = createSignal<"loading" | "ready" | "fault" | "failed" | "newer">("loading");
  const [fault, setFault] = createSignal<Fault | null>(null);
  // The live version failed to start and the last good one is shown in its place: which failed, which shows, why, and
  // the HTML shown (mounted again as it is when the measure changes).
  const [fellBack, setFellBack] = createSignal<{ failed: number; good: number; fault: Fault; html?: string } | null>(null);
  // A new version waiting while something typed in the View is unsaved: its HTML and its number, mounted on a press.
  const [fresh, setFresh] = createSignal<{ html: string; version: number } | null>(null);
  // An earlier version looked at in the live one's place, read only, and whether it is being reverted to now.
  const [preview, setPreview] = createSignal<number | null>(null);
  const [reverting, setReverting] = createSignal(false);
  const [picking, setPicking] = createSignal(false);
  const [sheet, setSheet] = createSignal<null | "history" | "about" | "rename" | "move" | "sources" | "delete" | "approve">(null);
  const [asked, setAsked] = createSignal<string | null>(null);
  const approvers = useApprovers();
  /** An action tried and not approved: named first in the bar until it is, so a View that tries two in turn swaps nothing. */
  const ask = (action: string) => setAsked((was) => (was !== null && untrack(() => pendingActions(v())).some((a) => a.name === was) ? was : action));
  const [refreshing, setRefreshing] = createSignal(false);
  const [deleting, setDeleting] = createSignal(false);
  // A menu the View asks for where it was pressed: the app's own context menu, held over the part of the frame on screen
  // and placed from the frame's own corner, on screen or not.
  const overlays = makeOverlays({
    frame: () => {
      const box = untrack(phone) ? null : mount?.frame?.getBoundingClientRect();
      if (!box) return null;
      const [left, top] = [Math.max(0, box.left), Math.max(0, box.top)];
      return { seen: { left, top, width: Math.min(window.innerWidth, box.right) - left, height: Math.min(window.innerHeight, box.bottom) - top }, corner: { left: box.left, top: box.top } };
    },
    locked: () => untrack(appLocked),
    rtl: isRtl,
    settled: (then) => {
      const until = Date.now() + FOCUS_MOST_MS;
      const look = () => (document.activeElement === mount?.frame || Date.now() >= until ? then() : void setTimeout(look, 8));
      look();
    },
    open: openContextMenu,
    close: (lines) => void (untrack(contextMenuState)?.lines === lines && closeContextMenu()),
    watch: (heard) => createEffect(() => contextMenuState()?.lines ?? null, heard),
  });
  // The App lock covers the app, and the View behind it runs on: what it had open never stands over the lock.
  createEffect(appLocked, (on) => void (on && overlays.closeAsks()));
  // Another View from this one's name, its data's age, and an earlier version looked at: only on a hub that offers them.
  const viewsV2 = createMemo(() => hasFeature("views_ux_v2"));
  const data = useDatasets(v, viewsV2);
  const stops: Array<() => void> = [];
  let canvas: HTMLDivElement | undefined;
  let mount: PageMount | null = null;
  // The version and the measure the frame shows now (a fault is told against this version, never a newer one waiting).
  let mounted = 0;
  let mountedLayout: ViewLayout | null = null;
  let acked = 0;
  let unhold: (() => void) | null = null;
  // Left: a read still under way when the member went elsewhere mounts nothing, hears nothing and reports nothing.
  let gone = false;
  // A View's own `leave`, told against it only once the app's window is seen to stay.
  const leaveReport = makeLeaveReport({ ear: window });
  // The View's Data Contract slots under the lease for the mounted version (F2).
  let contracts: Contracts | null = null;
  // Data sources, and everything the View's slots do (`contracts.ts`): only on a hub that offers them.
  const dataSources = createMemo(() => hasFeature("view_data_contracts"));
  const prime = () => {
    // An earlier version looked at holds no lease: the hub leases slots for the live one alone.
    if (untrack(preview) !== null) return;
    if (untrack(dataSources) && untrack(v).contracts.length) contracts?.prime();
  };
  // Moved on by every start the member, a new version or a fallback asks for: a read answered after a newer one began
  // mounts nothing.
  let boot = 0;
  // Whether the mounted frame said `pill.ready()`: only a failure before it falls back (a mount torn down for a
  // navigation no longer knows).
  let readied = false;
  // The page mounted, as it was published, and the live version's settings block: undefined until one is read, and the last
  // one's until a new version is.
  let mountedHtml = "";
  const [live, setLive] = createSignal<{ block: Block | null } | undefined>(undefined, { ownedWrite: true });
  const readLive = (html: string) => void setLive({ block: blockOf(html) });

  // The View's own route, kept as the query after its slug: a change of the address reaches the View, and the View's
  // own `route.set` writes the address over (no new entry: a View's filters are not screens).
  const routeNow = (): Record<string, string> => {
    const s = shownScreen();
    return s.kind === "view" ? { ...(s.params ?? {}) } : {};
  };
  // Its settings (`pill-customize`): only on a hub that offers them. `customizing`: the address has the panel open.
  const customizes = createMemo(() => hasFeature("view_customize"));
  const customizing = createMemo(() => {
    const s = shownScreen();
    return s.kind === "view" && s.customize === true;
  });
  const settings = settingsFor(untrack(v).id);
  /** What is kept for them now, what was changed here and is on its way over it; null where the hub offers none. */
  const keptSettings = createMemo(() => (customizes() ? settings.values(customOf(v())) : null));
  /** Whether a place is this View (its params aside). */
  const isThisView = (p: Place | null): boolean => {
    const view = untrack(v);
    return p?.screen.kind === "view" && p.screen.slug === view.slug && p.project === (view.project ?? null);
  };
  /** Whether the live address is still this View's: what `route.set` may write over. */
  const onThisView = (): boolean => isThisView(untrack(place));
  const routeHeard = new Set<(p: Record<string, string>) => void>();
  // Opening or closing the panel (its button, Back, Forward) is no move of the View's: its route stays as the View has it
  // now, written over the entry stepped to, whatever that one kept. A press that opens the View at a route of its own (a
  // link to it) is a move like any other, the panel closed by it.
  let panelWas = untrack(customizing);
  let routeWas = untrack(routeNow);
  createEffect(
    () => JSON.stringify([routeNow(), customizing()]),
    () => {
      const [p, panel] = [untrack(routeNow), untrack(customizing)];
      const same = JSON.stringify(p) === JSON.stringify(routeWas);
      if (panel !== panelWas) {
        panelWas = panel;
        if (!same && onThisView() && !pressedSinceStep()) return replacePlace(viewPlace(untrack(v), routeWas, panel));
      }
      if (same) return;
      routeWas = p;
      for (const fn of [...routeHeard]) fn(p);
    },
  );

  const openTarget = (t: OpenTarget) => {
    const row = (kind: string) => the().row(kind, t.id) as Record<string, unknown> | null | undefined;
    if (t.kind === "thread") return openThread(t.id, str(row("thread")?.project) || null);
    if (t.kind === "outcome") return go({ project: str(row("outcome")?.project) || v().project, screen: { kind: "outcome", id: t.id } });
    if (t.kind === "item") {
      const it = row("item");
      // On its outcome's page, or its project's "Other" when it is in none.
      const to = it ? taskPlace(str(it.project) || v().project, t.id, str(it.outcome) || null) : null;
      if (to) return go(to);
    }
    if (t.kind === "wiki" && v().project) return go({ project: v().project, screen: { kind: "wiki", slug: t.id } });
    if (t.kind === "deliverable") return go({ project: v().project, screen: { kind: "deliverable", id: t.id } });
    toast(tr("views.screen.thatCantBeOpenedFromHere"));
  };

  // A web page outside Pill, for the version in the frame. An earlier one looked at is asked about each time.
  const linksOffered = createMemo(() => hasFeature("view_open_links"));
  const openLink = makeLinks({
    from: () => {
      if (gone || !untrack(linksOffered) || !mount?.alive || untrack(appLocked) || !onThisView()) return null;
      const { id, author_since } = untrack(v);
      return { member: untrack(status)?.member ?? null, page: id, version: mounted, since: untrack(preview) === null ? author_since : null };
    },
    ask: overlays.link,
    open: openPage,
    // The desktop app's shell opens it (`pill_open_outside`), with no press asked for.
    opensUnasked: () => getPlatform().kind === "desktop" || opensUnpressed(),
    own: () => untrack(() => pillAddresses(location.href, hubConfig(), status())),
  });
  // A welcome of a hub that does not offer them: what was being asked about goes unanswered.
  createEffect(linksOffered, (on) => void (on || overlays.closeLink()));
  // The sites it may open with no ask, for About: read as it is opened, and again as one is taken back.
  const [taken, setTaken] = createSignal(0);
  const linkFrom = () => ({ member: status()?.member ?? null, page: v().id, since: v().author_since });
  const allowed = createMemo(() => (taken(), sheet() === "about" && linksOffered() ? allowedHosts(linkFrom()) : []));
  const takeBack = (host: string) => (disallow(untrack(linkFrom), host), void setTaken((n) => n + 1));

  // The member's sign-ins for this View (S5b `pill.auth`): the host's own sheet, closed with the screen. A View in a
  // sealed project never asks for a sign-in shared by all the member's Views.
  const authGone = new AbortController();
  const sealed = () => {
    const project = untrack(v).project;
    const row = project ? (the().row("project", project) as Record<string, unknown> | null | undefined) : null;
    const compartment = str(row?.compartment);
    const c = compartment ? (the().row("compartment", compartment) as Record<string, unknown> | null | undefined) : null;
    return c?.sealed === true;
  };
  // The device's sign-in calls, typed against the host's: a change of either side's signature fails the build.
  const authClient: AuthClient = {
    pageAuthStatus: (provider, opts) => the().pageAuthStatus(provider, opts),
    pageAuthConnect: (provider, bundle, opts) => the().pageAuthConnect(provider, bundle, opts),
    pageAuthDisconnect: (provider, opts) => the().pageAuthDisconnect(provider, opts),
    onSidebarPageAuthChanged: (fn) => the().onSidebarPageAuthChanged(fn),
  };
  const auth = createHostAuth({ client: authClient, page: untrack(v).id, view: titleOf(untrack(v)), sealed: sealed(), signal: authGone.signal });
  const host = makeHost({
    // The version the frame shows (a dirty mount keeps its own while a newer one waits), never relabelled with the
    // live row's: every call, and the contract lease, is told against what is mounted.
    view: () => ({ id: v().id, version: mounted || v().version }),
    route: {
      get: routeNow,
      set: (p) => {
        // Only over this View's own address: a View still drawn while a move away waits on its thread (`useShown`), or
        // one already gone, never writes over the move under way.
        if (gone || !onThisView()) return;
        replacePlace(viewPlace(v(), p, untrack(customizing)));
      },
      subscribe: (emit) => {
        routeHeard.add(emit);
        return () => void routeHeard.delete(emit);
      },
    },
    menu: overlays.menu,
    confirm: overlays.confirm,
    select: overlays.select,
    // A write to a slot: the host's own sheet, never the frame's confirm (F3).
    mutation: overlays.mutation,
    open: openTarget,
    link: { offered: () => untrack(linksOffered), open: openLink },
    discuss: (b) => discussBrief(viewDiscussion(untrack(v), b)),
    badge: { offered: () => untrack(() => hasFeature("sidebar_view_badges")), now: () => untrack(() => ({ badge: v().badge, rev: v().rev })) },
    needsApproval: (a) => ask(a),
    onStop: (s) => stops.push(s),
    onContracts: (c) => (contracts = c),
    contractsEnabled: () => untrack(dataSources),
    auth,
  });

  /** Lets the frame go, with what it held: a held reload (something typed) and an open menu, confirm or select. */
  const drop = () => {
    mount?.destroy();
    mount = null;
    readied = false;
    unhold?.();
    unhold = null;
    // A version that waited on what was typed in it goes with it (the next start mounts what is live).
    setFresh(null);
    overlays.close();
  };

  /**
   * The live version failed before `pill.ready()` and `good` worked: its HTML read and mounted in the frame's place,
   * under the bar. Not read, or the View left or started again meanwhile: the full fallback, or nothing.
   */
  const fallBack = async (failed: number, good: number, f: Fault) => {
    const at = ++boot;
    setFellBack({ failed, good, fault: f });
    setState("loading");
    // The broken frame goes at once: nothing of it runs, holds a reload or keeps an overlay open while v{good} is read.
    drop();
    let kept: { html: string; slots: boolean } | null = null;
    try {
      kept = await bundleAt(untrack(v).id, good);
    } catch {
      kept = null;
    }
    if (gone || at !== boot) return;
    // A new version arrived while nothing was mounted: that one, never the old good one.
    if (untrack(v).version !== failed) {
      setFellBack(null);
      return void start();
    }
    // Not read, or a version with Data Contract slots (leased for the live version alone): the full fallback.
    if (!kept || kept.slots) {
      setFellBack(null);
      setFault(f);
      return void setState("fault");
    }
    setFellBack({ failed, good, fault: f, html: kept.html });
    void start({ html: kept.html, version: good });
  };

  /** Whether this app has the kit a version was made for: one made for a newer kit is never mounted to break. */
  const drawable = (version: number) => kitAt(untrack(v), version) <= KIT_VERSION;
  /** The live version needs a newer app: said in the frame's place, which goes with all it held. */
  const needsNewer = () => {
    boot++;
    setPreview(null);
    setReverting(false);
    setFellBack(null);
    setFault(null);
    drop();
    contracts?.drop();
    setState("newer");
  };

  // One that only stopped answering is never told to an agent as one that tried to leave, nor as one that threw.
  const faultKind = (f: Fault | null): FaultKind => (f?.kind === "timeout" ? "timeout" : f?.kind === "navigation" ? (f.detail === SILENT ? "silent" : "navigation") : "crash");
  /** Mounts the View's frame; `html` when it is in hand already (a version that waited), else read. */
  const start = async (ready?: { html: string; version: number }) => {
    if (gone) return;
    const began = boot;
    const view = untrack(v);
    setFault(null);
    // Made for a newer kit than this app has (its helpers would be missing): say so, never mount it to break. By the
    // version to be shown, which may be an earlier one than the live.
    if (!drawable(ready?.version ?? view.version)) return needsNewer();
    setState("loading");
    let html = "";
    let ls: Record<string, string> = {};
    let fonts = "";
    const member = the().hasFeature("sidebar_page_member_store");
    try {
      [html, ls, fonts] = await Promise.all([ready ? ready.html : bundleOf(view), member ? localStorageOf(view.id) : Promise.resolve({}), frameFonts()]);
    } catch {
      if (!gone && began === boot) (setFellBack(null), setState("failed"));
      return;
    }
    if (gone || began !== boot || !canvas || mount) return;
    const at = untrack(v);
    mounted = ready ? ready.version : view.version;
    mountedHtml = html;
    if (mounted === at.version) readLive(html);
    mountedLayout = at.layout;
    readied = false;
    mount = mountPage(
      {
        parent: canvas,
        html,
        kitCss: kitCss + layoutCss(at.layout),
        fontCss: fonts,
        host: untrack(preview) === null ? host : readOnlyHost(host),
        theme: themeNow(),
        kit: kitAt(at, mounted),
        title: titleOf(view),
        localStorage: ls,
        memberStore: member,
        pageAuth: untrack(preview) === null && the().hasFeature("sidebar_page_auth"),
        pageId: view.id,
        settings: untrack(keptSettings),
        readyMs: VIEW_READY_MS,
        onReady: () => {
          if (gone) return;
          readied = true;
          setState("ready");
          // An earlier version looked at: never told as the last that worked.
          if (untrack(preview) !== null) return;
          const at = untrack(v);
          if (acked !== mounted && at.last_good_version !== mounted) {
            acked = mounted;
            void readyAck(at.id, mounted);
          }
        },
        onFault: (f) => {
          if (gone) return;
          // The app's own sandbox host page never started: a load failure (Try again), never told against the View.
          if (f.kind === "host") {
            console.warn("[view] sandbox host fault:", f.detail);
            setFellBack(null);
            return void setState("failed");
          }
          // An earlier version looked at: back to the live one, and nothing told against it.
          if (untrack(preview) !== null) {
            toast(readied ? tr("views.screen.stopped", { version: String(mounted) }) : tr("views.screen.notLoaded", { version: String(mounted) }));
            return endPreview();
          }
          const failed = mounted;
          const booted = readied;
          setFault(f);
          const errs = f.kind === "navigation" ? [] : f.errors;
          const last = errs[errs.length - 1];
          // Told against the version that failed, whatever is shown next.
          const page = untrack(v).id;
          const told: Parameters<typeof reportError>[2] = {
            source: f.kind === "timeout" ? "ready_timeout" : "runtime",
            message: f.kind === "navigation" ? f.detail : last?.message || (f.kind === "timeout" ? "pill.ready() was not called within 5 s" : "the view stopped"),
            ...(last?.stack ? { stack: last.stack } : {}),
            console: errs.map((e) => e.message),
          };
          const report = () => void reportError(page, failed, told);
          // A `leave` may be the app's own window going, heard first: told once the app is seen to stay.
          if (f.kind === "navigation" && f.detail === LEFT) leaveReport.schedule(report);
          else report();
          // Failed before `pill.ready()` with a version that worked to show instead: never the one shown already, never
          // again from a fallback, and never for a View with Data Contract slots (the hub leases them for the live
          // version alone: Roll back brings the good one back whole).
          const now = untrack(v);
          const good = now.last_good_version;
          if (!booted && !untrack(fellBack) && good && good !== failed && !now.contracts.length && drawable(good)) return void fallBack(failed, good, f);
          setFellBack(null);
          setState("fault");
        },
        onDirty: (d) => {
          // An earlier version looked at keeps nothing, so what is typed in it holds no reload.
          if (untrack(preview) !== null) return;
          if (d && !unhold) unhold = holdReload();
          if (!d && unhold) (unhold(), (unhold = null));
        },
        onPicked: (p) => {
          setPicking(false);
          mount?.pick(false);
          if (p) discussBrief(editViewBrief(untrack(v), projectName(), p));
        },
      },
      { doc: document, win: window },
    );
    // A View with Data Contract slots: its lease opened now, for the version just mounted.
    prime();
    // A newer version published while nothing was mounted (its change heard with no frame to show it in): taken now as
    // any new version is, never left behind the one just mounted. The version that failed, its good one shown in its
    // place, waits for Retry.
    const live = untrack(v).version;
    if (untrack(preview) !== null) return;
    if (live !== mounted && live !== untrack(fellBack)?.failed) follow();
  };
  onSettled(() => void start());

  /** Shows a version: in the frame as it is, or a new frame when the measure changed or the frame is gone. */
  const show = (next: { html: string; version: number }) => {
    if (!mount) return;
    if (!drawable(next.version)) return needsNewer();
    boot++;
    // The last good version again, in a new measure (it waited while something typed in it was unsaved): still in the
    // failed one's place, under its bar.
    const fb = untrack(fellBack);
    if (!(fb && next.version === fb.good && untrack(v).version === fb.failed)) setFellBack(null);
    setFresh(null);
    setFault(null);
    setState("loading");
    if (!mount.alive || untrack(v).layout !== mountedLayout) {
      drop();
      return void start(next);
    }
    mounted = next.version;
    mountedHtml = next.html;
    readied = false;
    // The menu, confirm or select the document before this one asked for goes with it.
    overlays.closeAsks();
    mount.reload({ html: next.html, kit: kitAt(untrack(v), next.version), force: true });
    // The lease moves on with the version shown.
    prime();
  };

  // A new version: in place at once, or waiting as "New version ready" while something typed in it is unsaved (the
  // frame's own version stays the one it shows, so a fault of it is told against that one). Also run once a frame
  // mounts, for a version published while there was none.
  function follow() {
    // An earlier version is looked at: a new live one never takes its place. The one a revert from it made does.
    if (untrack(preview) !== null) return void (untrack(reverting) && endPreview());
    const { version, layout } = untrack(v);
    const fb = untrack(fellBack);
    // Nothing is shown while the live version needs a newer app: one this app has the kit for (a revert) starts anew.
    if (!mount && untrack(state) === "newer") return void (drawable(version) && tryAgain());
    // A frame let go on a failure (its fallback not read, or the full fallback after it): a new version starts anew.
    if (!mount) {
      if (!fb && untrack(state) === "fault" && version !== mounted) tryAgain();
      return;
    }
    // Shown as it is now: nothing waits any more (its measure changed while something typed in it was unsaved, then
    // changed back).
    if (version === mounted && layout === mountedLayout) return void setFresh(null);
    // The version that failed, its last good one shown in its place: never mounted again unasked (only Retry does).
    // A new measure mounts the good one again under it, or waits as "New version ready" while something typed in it is
    // unsaved, as a new version does; back in the measure it shows, nothing waits.
    if (fb && version === fb.failed) {
      if (layout === mountedLayout) return void setFresh(null);
      if (fb.html) {
        const next = { html: fb.html, version: fb.good };
        if (mount.dirty) return void setFresh(next);
        show(next);
      }
      return;
    }
    const view = untrack(v);
    bundleOf(view).then(
      (html) => {
        if (gone || !mount || untrack(v).version !== version) return;
        // Its settings are the ones a change is held to now, whether it is shown yet or waits.
        readLive(html);
        // An earlier version was opened while this one was read: the live one never loads in its frame, under its bar.
        if (untrack(preview) !== null) return;
        // Shown already, by another read of the same version (its measure changed while this one was read): neither
        // loaded again nor said to be waiting.
        if (version === mounted && untrack(v).layout === mountedLayout) return;
        // Failed meanwhile, mounted by another read of it, and its last good version shown in its place: only Retry
        // mounts it again.
        if (untrack(fellBack)?.failed === version) return;
        if (mount.dirty) return void setFresh({ html, version });
        show({ html, version });
      },
      () => {
        // Not read now: the frame keeps the version it shows, and the next change or Try again reads it again.
      },
    );
  }
  // Keyed by the two alone, as a string: any other change of the row (its freshness, a reported error) runs nothing.
  createEffect(() => `${v().version}|${v().layout}`, follow);
  // Dark and Light, the frame and the pointer: pushed in, never by reloading.
  createEffect(themeNow, (t) => mount?.theme(t));
  // The View's settings: told to the page where it stands, or (one that hears none) put in as its frame is loaded again,
  // where it was scrolled to. With something unsaved typed in it that waits for the press a new version waits for.
  createEffect(
    () => JSON.stringify(keptSettings()),
    (text) => {
      if (!mount?.alive) return;
      const same = { html: mountedHtml, version: mounted };
      if (mount.customize(JSON.parse(text) as Kept | null)) {
        // Put back as the frame has them (refused, or by the member) before the press they waited for: nothing waits.
        return void setFresh((waits) => (waits?.version === same.version && waits.html === same.html && untrack(v).layout === mountedLayout ? null : waits));
      }
      if (mount.dirty) setFresh((waits) => waits ?? same);
      else show(same);
    },
  );
  // The app's language: the kit's own words and the page's `lang` go in as a frame is mounted, so a View open as it
  // changes is mounted again. One with something unsaved typed in it, or an earlier version looked at, keeps its frame
  // until it is next opened.
  createEffect(activeLocale, (_now, was) => {
    if (was === undefined || !mount || mount.dirty || untrack(preview) !== null || untrack(fellBack)) return;
    const version = mounted;
    void bundleOf(untrack(v)).then(
      (html) => {
        if (gone || !mount || mount.dirty || untrack(preview) !== null || mounted !== version || untrack(v).version !== version) return;
        show({ html, version });
      },
      () => {
        // Not read now: the frame stays as it is.
      },
    );
  });
  // Mounted (its HTML kept on this device) before the hub's welcome said it offers them: opened now. A welcome of a hub
  // that does not: the lease held is let go, with any sheet open under it.
  createEffect(dataSources, (on) => {
    if (!on) contracts?.drop();
    else if (mount) prime();
  });
  // A welcome of a hub that does not offer the preview: back to the live version.
  createEffect(viewsV2, (on) => {
    if (!on && untrack(preview) !== null) endPreview();
  });

  onCleanup(() => {
    gone = true;
    leaveReport.stop();
    authGone.abort();
    mount?.destroy();
    mount = null;
    for (const s of stops.splice(0)) s();
    overlays.close();
    unhold?.();
  });

  const tryAgain = () => {
    boot++;
    // Always the live version: an earlier one looked at is let go with its frame.
    setPreview(null);
    setReverting(false);
    setFellBack(null);
    drop();
    void start();
  };
  /** Shows a kept version in the live one's place, read only. */
  const startPreview = async (version: number) => {
    if (!untrack(viewsV2)) return;
    // Made for a newer kit than this app has: said, and what is shown stays.
    if (!drawable(version)) return void toast(tr("views.screen.thisViewNeedsANewerPill"));
    // The live frame would go with what was typed in it: kept until that is saved, as a new version waits for it. An
    // earlier version looked at keeps nothing, so from one to another nothing is lost.
    if (untrack(preview) === null && mount?.dirty) return void toast(tr("views.screen.somethingTypedInThisViewIs"));
    const at = ++boot;
    setFellBack(null);
    setPicking(false);
    setPreview(version);
    setState("loading");
    drop();
    // The live version's lease goes with its frame: none is held while an earlier one is looked at.
    contracts?.drop();
    let kept: { html: string; slots: boolean } | null = null;
    try {
      kept = await bundleAt(untrack(v).id, version);
    } catch {
      kept = null;
    }
    if (gone || at !== boot) return;
    // Slots are leased for the live version alone, so one that declares any would show nothing of its data.
    if (!kept || kept.slots) {
      toast(kept ? tr("views.screen.noPreview", { version: String(version) }) : tr("views.screen.couldNotLoad", { version: String(version) }));
      return endPreview();
    }
    void start({ html: kept.html, version });
  };
  /** Back to the live version, as it is now. */
  function endPreview() {
    tryAgain();
  }
  /** Reverted (from the bar, or in History) while an earlier version is looked at: on to the live one that made. */
  const reverted = (was: number) => {
    if (gone || untrack(preview) === null) return;
    // The new version may have been heard already; else `follow` ends the preview as it is.
    if (untrack(v).version !== was) endPreview();
    else setReverting(true);
  };
  const revertToPreview = async () => {
    const to = untrack(preview);
    if (to === null) return;
    const was = untrack(v).version;
    setReverting(true);
    const done = await revertView(untrack(v).id, to);
    toast(done.ok ? tr("views.history.revertedToVVersion", { version: String(to) }) : done.why);
    if (gone) return;
    if (done.ok) reverted(was);
    else setReverting(false);
  };
  const loadFresh = () => {
    const next = fresh();
    if (!next) return;
    // Made for a newer kit than this app has: said, and the frame stays with what was typed in it.
    if (!drawable(next.version)) return void toast(tr("views.screen.thisViewNeedsANewerPill"));
    show(next);
  };
  const rollBack = async () => {
    const done = await revertView(v().id);
    toast(done.ok ? tr("views.screen.rolledBackToTheLastVersion") : done.why);
  };
  const fixWithAgent = () => {
    // Under the bar, the fault of the version that failed (the one shown is fine).
    const f = fault() ?? fellBack()?.fault ?? null;
    discussBrief(fixViewBrief(v(), projectName(), faultKind(f), f && f.kind !== "navigation" && f.kind !== "host" ? f.errors : []));
  };
  const editWithAgent = () => {
    // An earlier version is looked at: its parts are not the live one's, so none is picked from it.
    if (mount?.ready && preview() === null) {
      setPicking(true);
      mount.pick(true);
    } else discussBrief(editViewBrief(v(), projectName(), null));
  };
  /** What no setting does: described to an agent, in a new discussion. */
  const describeChange = () => discussBrief(editViewBrief(v(), projectName(), null));
  const stopPicking = (brief: boolean) => {
    setPicking(false);
    mount?.pick(false);
    if (brief) discussBrief(editViewBrief(v(), projectName(), null));
  };
  const refresh = async () => {
    setRefreshing(true);
    const page = v().id;
    // What one of them needs approved opens under the press itself, before any runs: they may take minutes between them,
    // and a sheet that came up then would meet whatever the member was pressing. Only for who may approve it: anyone else
    // has Details in the bar, and no sheet over the View they can do nothing with. One the hub refuses later than that,
    // as one the View tries by itself, is only named in the bar.
    const needs = pendingActions({ ...v(), actions: refreshable(v()) }).find((a) => approvers.who(a) === "you");
    if (needs && sheet() === null) {
      setAsked(needs.name);
      setSheet("approve");
    }
    // "Refreshed" only when every action ran: one waiting for its machine says so.
    const said = await runRefresh(refreshable(v()), {
      run: (action) => read("sidebar_page.action_run", { page, action }),
      notApproved,
      asked: ask,
    });
    setRefreshing(false);
    void data.reload();
    if (said) toast(said);
  };
  const copyLink = async () => {
    const url = `${location.origin}${location.pathname}${location.search}${hashOf(viewPlace(v()))}`;
    toast((await copyText(url)) ? tr("views.pinned.linkCopied") : tr("views.copyFailed"));
  };
  const togglePin = async () => {
    const pinned = v().status === "pinned";
    const done = pinned ? await hideView(v().id) : await pinView(v().id);
    toast(done.ok ? (pinned ? tr("views.screen.hiddenFromSidebar") : tr("views.pinned.pinnedToSidebar")) : done.why);
  };
  const remove = async () => {
    setDeleting(true);
    const project = v().project;
    const done = await deleteView(v().id);
    setDeleting(false);
    setSheet(null);
    if (!done.ok) return void toast(done.why);
    toast(tr("views.screen.viewDeleted"));
    go(viewsPlace(project), { replace: true });
  };

  // A newer version of a built-in View, unedited: its new version is then shown as any is (at once, or waiting as "New
  // version ready" while something typed in it is unsaved), the one before kept in History. None while an earlier
  // version is looked at, read only: neither the bar's Update nor a phone's menu has it then, as the bar has no Refresh.
  const updates = useStockUpdates(() => [v()]);
  const update = () => (preview() === null ? updates(v()) : null);
  const [updating, setUpdating] = createSignal(false);
  const updateNow = async () => {
    const to = update();
    if (!to || updating()) return;
    setUpdating(true);
    const done = await takeUpdate(to);
    setUpdating(false);
    toast(stockUpdateToast(to, done));
  };

  // Customize: for the live version alone, and one this app can draw. The bar has it; on a phone whose bar has Refresh there
  // is no room beside the name, and it is first in the menu. Where neither has it, Edit with agent stands as it did.
  const customizable = () => customizes() && preview() === null && state() !== "newer";
  const refreshes = () => refreshable(v()).length > 0 && preview() === null;
  const panel = createMemo(() => customizable() && customizing());
  const customizeInBar = () => customizable() && !(phone() && refreshes());
  const openPanel = () => go(viewPlace(v(), routeNow(), true));
  // Its `×`, the bar's button and the last step down close it in one, whatever its height: `closing` tells its own guard so.
  let closing = false;
  const closePanel = () => {
    closing = true;
    try {
      // Back to the View it was opened over, at whatever route that entry has (the View's own now is written over it), so no
      // Back is spent on the View twice.
      const behind = previousPlace();
      if (isThisView(behind) && !(behind!.screen as { customize?: true }).customize) goBack();
      else go(viewPlace(v(), routeNow()), { replace: true });
    } finally {
      closing = false;
    }
  };
  const [paneW, setPaneW] = createSignal(0, { ownedWrite: true });
  let paneSize: ResizeObserver | undefined;
  onCleanup(() => paneSize?.disconnect());
  const hostW = () => paneW() || windowW();
  const form = (): "side" | "sheet" => (!phone() && windowW() >= SIDE_FROM ? "side" : "sheet");
  const beside = () => panel() && form() === "side";
  const panelW = () => panelWidth(hostW(), wanted());
  const barWords = () => !phone() && hostW() - (beside() ? panelW() : 0) >= BAR_WORDS_FROM;
  // The sidebar gives the View its room back while the panel would leave it too little, as for a file Expanded.
  const folds = createMemo(() => beside() && foldsFor(windowW(), columnTakes(windowW(), sidebarWidth()), wanted()));
  onCleanup(holdSidebarFocus(folds));
  createEffect(folds, (on) => (on ? dropSidebarPeek : undefined));
  // Toasts stand over the View meanwhile: beside the panel and under the View's bar (unified.css `.u-toast-stack`).
  createEffect(
    () => (panel() ? (beside() ? panelW() : 0) : null),
    (w) => {
      if (w === null) return;
      const root = document.documentElement;
      root.dataset.uToastUnderBar = "1";
      root.style.setProperty("--u-toast-beside", `${w}px`);
      return () => {
        delete root.dataset.uToastUnderBar;
        root.style.removeProperty("--u-toast-beside");
      };
    },
  );
  const members = useRows("member", () => (panel() ? { kind: "member" } : null));
  const shared = () => members().filter((x) => x.revoked !== true).length > 1;
  /** The values of a field in the View's own data, for a setting chosen from them: null when its source is not read. */
  const readOptions = async (from: NonNullable<Control["from"]>): Promise<string[] | null> => {
    if ("dataset" in from) {
      const got = await read<{ data?: unknown }>("sidebar_page.dataset_get", { page: untrack(v).id, name: from.dataset });
      return valuesIn(rowsIn(got.data), from.field);
    }
    if (!untrack(dataSources) || !contracts) return null;
    const rows: Array<Record<string, unknown>> = [];
    let cursor: unknown;
    for (let i = 0; i < OPTION_PAGES; i++) {
      const got = (await contracts.call(from.slot, "list", { limit: 100, ...(cursor ? { cursor } : {}) }, {})) as { ok?: unknown; data?: { next?: unknown } } | null;
      if (got?.ok !== true) return rows.length ? valuesIn(rows, from.field) : null;
      rows.push(...rowsIn(got.data));
      cursor = got.data?.next;
      if (!cursor || valuesIn(rows, from.field).length >= 100) break;
    }
    return valuesIn(rows, from.field);
  };
  // Closed, the focus goes back to what opens it: the bar's button, or the menu that has it.
  let screen: HTMLDivElement | undefined;
  createEffect(panel, (on, was) => {
    if (on || !was) return;
    const at = document.activeElement;
    if (at && at !== document.body && at.isConnected && !at.closest(".vwc")) return;
    requestAnimationFrame(() => (screen?.querySelector<HTMLElement>(".vwc-btn") ?? screen?.querySelector<HTMLElement>(".vw-more"))?.focus({ preventScroll: true }));
  });

  const items = (): MenuLine[] => [
    // Where the bar has no Update of its own. Never both: a tenth row would put Delete under an iPad menu's fold.
    ...(phone() && update() ? [{ value: "update", label: tr("views.screen.updateTo", { version: update()!.to }), icon: "i-up" }] : []),
    ...(!customizable() ? [{ value: "edit", label: tr("views.screen.editWithAgent"), icon: "i-edit" }] : customizeInBar() ? [] : [{ value: "customize", label: tr("views.customize.customize"), icon: "i-edit" }, "-" as const]),
    { value: "history", label: tr("views.history.history"), icon: "i-clock" },
    { value: "about", label: tr("views.about.aboutThisView"), icon: "i-tip" },
    ...(dataSources() && v().contracts.length ? [{ value: "sources", label: tr("views.sources.dataSources"), icon: "i-plug" }] : []),
    { value: "rename", label: tr("views.pinned.rename"), icon: "i-words" },
    { value: "move", label: tr("views.pinned.moveTo"), icon: "i-swap" },
    { value: "copy", label: tr("views.screen.copyLink"), icon: "i-link" },
    v().status === "pinned" ? { value: "pin", label: tr("views.screen.hideFromSidebar"), icon: "i-minus" } : { value: "pin", label: tr("views.draft.pinToSidebar"), icon: "i-pin" },
    "-",
    { value: "delete", label: tr("views.screen.deleteView"), danger: true },
  ];
  const onItem = (value: string) => {
    if (value === "update") void updateNow();
    else if (value === "edit") editWithAgent();
    else if (value === "customize") openPanel();
    else if (value === "history" || value === "about" || value === "rename" || value === "move" || value === "sources" || value === "delete") setSheet(value);
    else if (value === "copy") void copyLink();
    else if (value === "pin") void togglePin();
  };

  // Roll back: to a last good version other than the live one (a revert brings back its actions and slots too, so it
  // is offered even when that version failed to show here).
  const rollable = () => {
    const good = v().last_good_version;
    return !!good && good !== v().version;
  };

  return (
    <div
      class="main vw-host"
      data-customize={panel() ? form() : undefined}
      style={beside() ? { "--vwc-w": `${panelW()}px` } : undefined}
      ref={(el: HTMLDivElement) => {
        screen = el;
        if (typeof ResizeObserver === "undefined") return;
        paneSize?.disconnect();
        paneSize = new ResizeObserver(() => setPaneW(el.clientWidth));
        paneSize.observe(el);
      }}
    >
    <Page
      class="vw-screen"
      layout="full"
      title={titleOf(v())}
      // Its name drags as a reference to it, into a composer beside it or a project of the rail.
      titleRef={(el) => dragViewTitle(el, v)}
      trail={<ScreenTrail />}
      titleEnd={
        <>
          <span class={viewBadges() ? "vw-bar-ic is-own" : "vw-bar-ic"} aria-hidden="true">
            <ViewIcon name={iconOf(v(), ICON_NAMES)} own={v().own} />
          </span>
          <Show when={viewsV2()}>
            <ViewSwitcher id={v().id} project={v().project ?? null} />
          </Show>
        </>
      }
      tools={
        <>
          {/* A phone's bar keeps its title: there it is first in the menu, and said in All views. */}
          <Show when={!phone() && update()}>
            {(to) => (
              <Btn title={tr("views.screen.updateTo", { version: to().to })} disabled={updating()} aria-busy={updating() ? "true" : undefined} onClick={() => void updateNow()}>
                {tr("views.screen.update")}
              </Btn>
            )}
          </Show>
          <Show when={viewsV2() && !phone()}>
            <DataAge sets={data.sets()} onOpen={() => setSheet("about")} />
          </Show>
          <Show when={refreshes()}>
            <IconBtn icon="i-loop" label={refreshing() ? tr("viewRows.screen.refreshing") : tr("views.screen.refresh")} disabled={refreshing()} aria-busy={refreshing() ? "true" : undefined} onClick={() => void refresh()} />
          </Show>
          <Show when={customizeInBar()}>
            <Btn
              kind="quiet"
              icon="i-edit"
              class={barWords() ? "vwc-btn" : "vwc-btn is-icon"}
              title={barWords() ? undefined : tr("views.customize.customize")}
              aria-label={tr("views.customize.customize")}
              aria-expanded={panel() ? "true" : "false"}
              aria-controls={panel() ? PANEL_ID : undefined}
              onClick={() => (panel() ? closePanel() : openPanel())}
            >
              {tr("views.customize.customize")}
            </Btn>
          </Show>
          <Menu label={tr("views.screen.viewActions")} triggerClass="u-ib vw-more" trigger={<Ic i="i-more" class="u-ic" />} items={items()} onSelect={onItem} align="end" />
        </>
      }
    >
      <div class="vw-stage" data-layout={v().layout} data-state={state()}>
        {/* A phone's bar has no room beside its centred name: only a refresh that failed earns a line there. */}
        <Show when={viewsV2() && phone() && dataNow(data.sets())?.state === "failed"}>
          <div class="vw-dataline">
            <DataAge sets={data.sets()} onOpen={() => setSheet("about")} />
          </div>
        </Show>
        <ApprovalBar view={v()} approvers={approvers} asked={asked()} open={sheet() === "approve"} onOpen={(open) => setSheet(open ? "approve" : null)} onApproved={(names) => setAsked((was) => (was !== null && names.includes(was) ? null : was))} />
        <Show when={picking()}>
          <div class="vw-pickbar" role="status">
            <span>{tr("views.screen.pickThePartToChange")}</span>
            <span class="vw-pickbar-a">
              <Btn kind="quiet" onClick={() => stopPicking(true)}>
                {tr("views.screen.skip")}
              </Btn>
              <Btn onClick={() => stopPicking(false)}>{tr("views.cancel")}</Btn>
            </span>
          </div>
        </Show>
        <Show when={preview() !== null}>
          <div class="vw-fellback">
            <span class="vw-fellback-t vw-previewing" role="status">
              <Ic i="i-clock" class="u-ic" />
              <b>v{preview()}</b> <span>{tr("views.screen.previewReadOnly")}</span>
            </span>
            <span class="vw-pickbar-a">
              <Btn kind="quiet" onClick={endPreview}>
                {tr("views.screen.backToVVersion", { version: String(v().version) })}
              </Btn>
              <Btn aria-busy={reverting() ? "true" : undefined} disabled={reverting()} onClick={() => void revertToPreview()}>
                {tr("views.history.revertToVversion", { version: String(preview()) })}
              </Btn>
            </span>
          </div>
        </Show>
        <Show when={fellBack()}>
          <div class="vw-fellback">
            <span class="vw-fellback-t" role="status">
              <Ic i="i-fault" class="u-ic" />
              <b>{tr("views.screen.versionFailed", { version: String(fellBack()?.failed) })}</b>{" "}
              <span>{tr("views.screen.showingVVersion", { version: String(fellBack()?.good) })}</span>
            </span>
            <span class="vw-pickbar-a">
              <Btn kind="quiet" onClick={tryAgain}>
                {tr("views.screen.retry")}
              </Btn>
              <Btn onClick={fixWithAgent}>{tr("views.screen.fixWithAgent")}</Btn>
            </span>
          </div>
        </Show>
        <Show when={fresh()}>
          <button type="button" class="vw-fresh" onClick={loadFresh}>
            {tr("views.screen.newVersionReady")}
          </button>
        </Show>
        <div class="vw-canvas" ref={(el: HTMLDivElement) => (canvas = el)}>
          <Show when={state() === "loading"}>
            <div class="vw-sk">
              <Skeleton lines={6} />
            </div>
          </Show>
          <Show when={state() === "newer"}>
            <div class="vw-over" role="status">
              <Empty
                icon="i-fault"
                title={tr("views.screen.thisViewNeedsANewerPill")}
                text={tr("views.screen.updatePillToOpenIt")}
                actions={
                  <Btn kind="pri" onClick={() => location.reload()}>
                    {tr("views.screen.reload")}
                  </Btn>
                }
              />
            </div>
          </Show>
          <Show when={state() === "failed"}>
            <div class="vw-over">
              <Fail text={tr("views.screen.thisViewCouldNotBeLoaded")} onRetry={tryAgain} />
            </div>
          </Show>
          <Show when={state() === "fault"}>
            <div class="vw-over vw-fault" role="alert">
              <Empty
                icon="i-fault"
                title={fault()?.kind === "timeout" ? tr("views.screen.thisViewDidNotFinishLoading") : tr("views.screen.thisViewStoppedWorking")}
                text={rollable() ? tr("views.screen.rollBackText", { version: String(v().last_good_version) }) : tr("views.screen.askAnAgentToFixIt")}
                actions={
                  <>
                    <Show when={rollable()}>
                      <Btn onClick={() => void rollBack()}>{tr("views.screen.rollBack")}</Btn>
                    </Show>
                    <Btn kind="pri" onClick={fixWithAgent}>
                      {tr("views.screen.fixWithAgent")}
                    </Btn>
                    <Btn kind="quiet" onClick={tryAgain}>
                      {tr("views.pinned.tryAgain")}
                    </Btn>
                  </>
                }
              />
            </div>
          </Show>
          {/* A press in the frame is never heard out here: with a menu over it, one closes the menu, as anywhere else. */}
          <Show when={overlays.menuOver()}>
            <div class="vw-menu-over" aria-hidden="true" style={{ position: "absolute", inset: "0", "z-index": "1" }} />
          </Show>
        </div>
        {/* A phone's edge swipe reaches Back over the frame, which would otherwise take every touch at its edge. */}
        <Show when={phone()}>
          <div class="vw-edge" aria-hidden="true" />
        </Show>
      </div>
      <HistorySheet open={sheet() === "history"} view={v()} onClose={() => setSheet(null)} onReverted={reverted} previewing={preview()} onPreview={viewsV2() ? (n) => void startPreview(n) : undefined} />
      <AboutSheet open={sheet() === "about"} view={v()} sets={viewsV2() ? data.sets() : null} sites={allowed()} onTakeBack={takeBack} onClose={() => setSheet(null)} />
      <Show when={sheet() === "sources" && dataSources()}>
        <DataSourcesSheet open view={v()} onClose={() => setSheet(null)} />
      </Show>
      <Show when={sheet() === "rename"}>
        <RenameSheet open view={v()} onClose={() => setSheet(null)} />
      </Show>
      <MoveSheet open={sheet() === "move"} view={v()} onClose={() => setSheet(null)} follow />
      <Confirm
        open={sheet() === "delete"}
        title={tr("views.screen.deleteThisView")}
        lead={tr("views.screen.deleteText")}
        ok={tr("views.screen.deleteView")}
        danger
        busy={deleting()}
        onOk={() => void remove()}
        onCancel={() => setSheet(null)}
      />
      {overlays.view()}
      {/* The sign-in sheet Data sources' Connect and Allow writes open over the View (F3). */}
      <SetupHost />
    </Page>
    {/* Beside the page, never in it or round it: the View's frame is the same element with the panel open or closed. */}
    <Show when={panel()}>
      <CustomizePanel
        view={v()}
        block={live() === undefined && state() === "failed" ? null : live()?.block}
        settings={settings}
        form={form()}
        host={hostW()}
        width={panelW()}
        onWidth={(next, done) => {
          setWanted(next);
          if (done) saveWidth(device(), next);
        }}
        read={readOptions}
        shared={shared()}
        onDescribe={describeChange}
        onVersions={() => setSheet("history")}
        closing={() => closing}
        onClose={closePanel}
      />
    </Show>
    </div>
  );
}

/** A View or pin address that names nothing here (gone, moved, or never seen by this member). */
export function ViewMissing(props: { project: string | null }): JSX.Element {
  return (
    <div class="main vw-host">
    <Page class="vw-screen" layout="reading" title={tr("views.screen.viewNotFound")} trail={<ScreenTrail />}>
      <Empty icon="i-layers" title={tr("views.screen.thisViewIsNotHere")} text={tr("views.screen.itMayHaveBeenDeletedOr")} actions={<Btn onClick={() => go(viewsPlace(props.project))}>{tr("views.screen.allViews")}</Btn>} />
    </Page>
    </div>
  );
}
