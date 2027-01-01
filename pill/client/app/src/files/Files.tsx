// Files (spec 7.6; slices F2 to F4 and F7): what is on the member's machines, in one order on both frames: machine,
// location, folders, file. Read by the machine itself (nothing is copied to the hub).
//
// Addresses, the shipped grammar (`route.ts`): `#/files`, `#/files/<node>`, `#/files/<node>/<absolute path>`. With no
// path the screen shows the root (`FilesRoot.tsx`); a path names a folder or a file alike. The location is never in
// the address: it is the volume whose mount path is the longest start of the path.
//
// Desktop: the root in the kit's wide column; a folder with its path bar stuck at the top (the location button, then
// the crumbs under the mount, folded past four parts), a filter from twelve entries, the column heads "Name", "Size",
// "Modified", rows of 32px; a file in the reader beside the list once the pane is wide enough (a container query on
// the screen's own root: the pane decides, never the window; ruling 4), else in the list's place. No Back (ruling 32).
//
// Phone: a pushed stack. The root (the name in the bar, no large title), a folder (Back, its name as a button that
// opens "Where this folder is", `{location}, {n} items`, the search button and "Sort and more"; rows of 56px with size
// and date on their second line), a file (no dock; its foot holds "Start thread", and "More" in its bar holds
// "Download", "Copy path" and "Show in folder"). Back returns from each.
//
// Fixed on the way (7.6): a folder that reads again keeps its rows; "No machine is paired yet" never shows before the
// machines have loaded.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, flush, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isMachine } from "@pill/sync";
import type { Row as SyncRow } from "@pill/sync";
import { Toggle } from "@ui-sdk/solid/toggle";
import { copyText } from "../clipboard";
import { Btn, Kbd } from "../kit/Button";
import { Menu } from "../kit/Menu";
import type { MenuLine } from "../kit/Menu";
import { List, Row } from "../kit/Row";
import { Search } from "../kit/Search";
import { Sheet } from "../kit/Sheet";
import { Empty, Fail, Skeleton } from "../kit/States";
import { ReaderTrouble } from "./ReaderTrouble";
import { toast } from "../kit/Toast";
import { placeIcon } from "../kit/permission";
import { afterStep, beforeFlow, beforeLeave, closeTo, discussBrief, go, goBack, phone, place, previousPlace, replacePlace, stepInFlight } from "../route";
import { shownPlace, shownScreen } from "../shell/shownPlace";
import type { Place } from "../route";
import { climb, isCrumbOf, sayAbove, type Above, type Crumb } from "../shell/breadcrumbs";
import { Crumbs } from "../kit/Crumbs";
import { ScreenTrail } from "../shell/ScreenTrail";
import { the, useHealth, useRows, useRowsLoaded } from "../sync";
import { macOf } from "../cua/access";
import { readFailureOf } from "./filesReads";
import { sidebarReturns } from "../shell/SidebarResize";
import { terminalOffered } from "../terminal/offered";
import { Ic, str } from "../ui";
import { ReadStopped } from "../attach/transfer";
import type { DeliverablePlacement } from "../deliverables/adapterContract";
import { DeliverableStateShell, DeliverableView } from "../deliverables/DeliverableView";
import { stepHold, type FileSiblings, type HeldStep, type StepBy, type StepDir } from "../deliverables/FileSteps";
import type { DeliverableSaveCheck } from "../deliverables/DeliverableSurface";
import { useExpandedFocus } from "../deliverables/expandedFocus";
import { placementCloses } from "../deliverables/surfaceModel";
import { findNodeDeliverable, nodeFileAddress, stagesForDrag } from "../deliverables/hubBridge";
import { fileBrief, seedNewDraft } from "../deliverables/threadBrief";
import type { DeliverableRecord, DeliverableSelector } from "../deliverables/types";
import { FilesRoot } from "./FilesRoot";
import { useVolumes } from "./Locations";
import { MidPath } from "./MidPath";
import { TroubleBlock } from "./Trouble";
import { modKey, openGoTo } from "./GoTo";
import {
  CHECK_AGAIN_MS,
  HOME,
  KEPT_HIDDEN,
  KEPT_NODE,
  baseName,
  bytes,
  changed,
  crumbsUnder,
  emptyWords,
  factsLine,
  failureOf,
  folderLine,
  folderRead,
  iconOf,
  isKnownFile,
  joinPath,
  keepValue,
  keptValue,
  markFile,
  mountName,
  nextSort,
  nodeOnline,
  notAFolder,
  offlineListing,
  parentOf,
  pickNode,
  plainPath,
  readError,
  tooLargeHere,
  rowRevealLabel,
  showsFilter,
  sortEntries,
  stateWord,
  takeReveal,
  visibleEntries,
  volumeAt,
} from "./explorer";
import type { Entry, ReadFailure, Sort, SortKey, Trouble, Volume } from "./explorer";
import { kindOf } from "./fileLinks";
import { download as save, readWholeBlob } from "./threadFile";
import { streamDownload } from "./streamSave";
import { savesNatively, transfer } from "./download";
import type { Transfer } from "./download";
import { FILE_SAVE_MOST } from "../platform/index";
import { useReveal } from "./reveal";
import { desktopFilesAvailable, mintedStage, openDefaultLocalFile, localNodeOr, useNativeFileDrag } from "./desktopNative";
import { useThisComputer } from "../thread/thisComputer";
import type { DragOut } from "./desktopNative";
import "../design/files-explorer.css";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { useViews } from "../views/data";
import { filePin, toggleFilePin } from "../views/pins";
import { folderShownOn, projectFolders as sentFoldersOf } from "../settings/projectPage";
import "../i18n/catalogs/en/deliverables";
import "../i18n/catalogs/en/files";
import "../i18n/catalogs/en/filesScreen";
import { t } from "../i18n/t";
import { asSentence } from "../shell/refusals";

export { bytes, changed } from "./explorer";

/** Rows asked for a page at a time. */
const PAGE = 200;
/** Folders kept read, so one opened again shows its rows at once while it is read again. */
const KEPT_FOLDERS = 12;

/** The file Files shows: which file, and what its row said of it. */
/** How long the reader waits to learn whether a file is a deliverable before it opens it as the file alone. */
const FILE_DELIVERABLE_WAIT_MS = 1_500;

interface Shown {
  node: string;
  path: string;
  name: string;
  size: number;
  modified: number | null;
  loading: boolean;
  error?: string;
  trouble?: Trouble | null;
}

/** A folder as the node read it. */
interface Listing {
  node: string;
  /** The path asked for (`~`), and the one the node resolved it to. */
  asked: string;
  path: string;
  entries: Entry[];
  after: string | null;
  error: string;
  failure?: ReadFailure | null;
  loading: boolean;
  /** The machine went away while these rows were on screen: they are read again when it is back. */
  stale?: boolean;
}

/** The folders read lately, by machine and path: shown at once when opened again, and read again under them. */
const keptFolders = new Map<string, Listing>();
const keepFolder = (l: Listing) => {
  if (l.error || l.loading) return;
  const k = `${l.node}\n${l.path}`;
  keptFolders.delete(k);
  keptFolders.set(k, l);
  while (keptFolders.size > KEPT_FOLDERS) keptFolders.delete(keptFolders.keys().next().value as string);
};
const keptFolder = (node: string, path: string) => keptFolders.get(`${node}\n${plainPath(path)}`);

const entryOf = (e: SyncRow): Entry => ({
  name: str(e.name),
  kind: str(e.kind) || "file",
  size: e.size === undefined || e.size === null ? null : Number(e.size),
  modified: e.modified === undefined || e.modified === null ? null : Number(e.modified),
  hidden: e.hidden === true,
});

const isDot = (e: Entry) => e.hidden === true || e.name.startsWith(".");

/** The least width of the pane that shows a file beside its folder's list (files-explorer.css `@container fx`). */
const SPLIT_LEAST = 680;

export function Files(): JSX.Element {
  const { rows: nodeRows, loaded: nodesLoaded } = useRowsLoaded("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const projects = useRows("project", () => ({ kind: "project" }));
  const health = useHealth();
  // The member's machines: a sandbox a provider started is none, and a revoked node is gone.
  const nodes = createMemo(() => nodeRows().filter(isMachine));
  const online = (n: SyncRow | undefined) => !!n && nodeOnline(n, health()?.places as SyncRow[] | undefined);
  const screen = () => {
    const s = shownScreen();
    return s.kind === "files" ? s : { kind: "files" as const };
  };
  const at = createMemo(() => pickNode(nodes(), online, screen().node, keptValue(KEPT_NODE)));
  const nodeId = () => str(at()?.id);
  const machine = () => str(at()?.name) || t("filesScreen.thisMachine");
  const many = () => nodes().length > 1;
  const nameOfNode = (id: string) => str(nodes().find((n) => n.id === id)?.name);
  const up = () => online(at());
  const volumes = useVolumes(nodeId, machine, up);
  const vols = (): readonly Volume[] => volumes.answer()?.volumes ?? [];
  const macos = () => macOf(at()).macos;
  const os = () => volumes.answer()?.os ?? (/windows/i.test(str(at()?.os)) ? "windows" : "");
  // This computer, in the desktop app (Wave N4): its files open in their default app, show in Finder by the shell
  // itself and drag out from where they are.
  const thisComputer = localNodeOr(nodeId, useThisComputer(nodeId));
  // Show in Finder / Explorer / Files: from the volumes Files polls already (`can_reveal`, the machine's system).
  const reveal = useReveal({ node: nodeId, machine, answer: () => volumes.answer(), online: up, local: thisComputer });

  // ---------------------------------------------------------------- where: the root, a folder, a file
  // A path the address names that turned out to be a file: drawn again once it is known.
  const [learned, setLearned] = createSignal(0);
  const asked = () => screen().path;
  const fileAt = createMemo(() => {
    learned();
    const p = asked();
    return p && nodeId() && isKnownFile(nodeId(), p) ? plainPath(p) : null;
  });
  /** The folder on screen: the address's path, or the folder of the file it names; none at the root. */
  const folder = createMemo(() => {
    const f = fileAt();
    if (f) return parentOf(f) ?? f;
    return asked() || null;
  });

  /** Goes to a folder or a file on a machine: the address says both, so a reload or a link opens the same thing. */
  const open = (node: string, path: string | null, opts: { file?: boolean; replace?: boolean } = {}) => {
    if (opts.file && path) markFile(node, path);
    // The folder on screen keeps its filter while a file in it opens or closes: what is stepped through is what is listed.
    const dir = opts.file && path ? parentOf(plainPath(path)) : path;
    if (node !== nodeId() || !dir || plainPath(dir) !== plainPath(here())) setQuery("");
    setMoreError("");
    const to = { project: null, screen: { kind: "files" as const, node, ...(path ? { path: plainPath(path) } : {}) } };
    if (opts.replace) replacePlace(to);
    else go(to);
  };
  const toRoot = () => open(nodeId(), null);
  /** A folder's own address on this machine; null: the machine's page of locations. */
  const folderAt = (path: string | null): Place => ({ project: null, screen: { kind: "files", node: nodeId(), ...(path ? { path } : {}) } });
  const choose = (node: string) => {
    keepValue(KEPT_NODE, node);
    open(node, null);
  };
  // An address naming a machine that is gone (unpaired, or never this hub's): the machine shown, at its root. On a phone
  // that root would let go of what is behind (`route.ts`), so a file or folder opened from a screen goes back to it, over
  // any others opened on that machine, and says why. Come back to by a Back still on its way, what is behind is known
  // once that lands: asked again then.
  const leaveGone = (): void => {
    const a = untrack(screen);
    const id = untrack(nodeId);
    if (closed || !untrack(nodesLoaded) || !a.node || !id || a.node === id || untrack(nodes).some((n) => n.id === a.node)) return;
    if (untrack(place).screen.kind !== "files") return;
    const opened = untrack(phone) && !!a.path;
    if (opened && stepInFlight()) return afterStep(leaveGone);
    const gone = (p: Place) => p.screen.kind === "files" && p.screen.node === a.node;
    const from = opened ? untrack(() => beforeFlow(gone)) : null;
    if (from) {
      toast({ text: t("filesScreen.machineAway", { name: baseName(a.path!) }), tone: "fault" });
      return closeTo(from, gone);
    }
    replacePlace({ project: null, screen: { kind: "files", node: id } });
  };
  createEffect(() => `${nodesLoaded() ? 1 : 0}\u0000${screen().node ?? ""}\u0000${nodeId()}`, leaveGone);

  // ---------------------------------------------------------------- the folder
  const [listing, setListingSignal] = createSignal<Listing | null>(null);
  // What the signal holds, at once: under Solid 2 a set is not read back until it settles.
  let listingNow: Listing | null = null;
  const setListing = (l: Listing | null) => {
    listingNow = l;
    if (l) keepFolder(l);
    setListingSignal(l);
  };
  // Why the last Show more read nothing: the button stays, to ask again.
  const [moreError, setMoreError] = createSignal("");
  // Read again (Check again, Try again, a drive back): the same folder is read anew under its rows.
  const [again, setAgain] = createSignal(0);
  let reads = 0;
  // Files has left the screen: what it was still reading is let go.
  let closed = false;
  onSettled(() => () => {
    closed = true;
    reads++;
  });
  const readPage = async (node: string, path: string, after: string | null) => {
    const got = (await the().files({ what: "folder", node, path, after, limit: PAGE })).page ?? {};
    return {
      path: plainPath(str(got.path) || path),
      entries: ((got.entries as SyncRow[] | undefined) ?? []).map(entryOf),
      after: (got.after as string | null | undefined) ?? null,
      error: str(got.error),
      failure: readFailureOf(got),
    };
  };
  /** Reads the folder on screen; resolves once it has answered, with whether it read. */
  let settle: ((ok: boolean) => void) | null = null;
  // Check again asked for the folder on screen to be read anew: taken by the next read, once.
  let forceNext = false;
  let againTimer: ReturnType<typeof setTimeout> | undefined;
  onSettled(() => () => clearTimeout(againTimer));
  // Keyed by its words, so the health's heartbeat (which redraws the node's row) never reads the folder again.
  createEffect(
    () => `${nodeId()}\u0000${folder() ?? ""}\u0000${up() ? 1 : 0}\u0000${again()}`,
    (key) => {
      const [node, path, on] = key.split("\u0000") as [string, string, string, string];
      const was = listingNow;
      if (!path) {
        reads++;
        return void setListing(null);
      }
      if (!node || on !== "1") {
        // What was being read on the machine that went away is let go too. Rows on screen stay (marked to be read
        // again), so a health beat that says offline for a moment never blanks the folder when it is back.
        reads++;
        return void setListing(offlineListing(was, node));
      }
      const forced = forceNext && was?.node === node && (was.asked === path || was.path === path);
      forceNext = false;
      const plan = forced ? "refresh" : folderRead(was, node, path);
      if (plan === "keep") return;
      const n = ++reads;
      // Read again: the rows on screen stay while it reads, and a folder read lately shows its rows at once.
      const kept = keptFolder(node, path);
      setListing(
        plan === "refresh" && was
          ? { ...was, asked: path, loading: true, stale: false }
          : kept
            ? { ...kept, asked: path, loading: true, stale: false }
            : { node, asked: path, path, entries: [], after: null, error: "", loading: true },
      );
      setMoreError("");
      void readPage(node, path, null).then(
        (page) => {
          if (n !== reads) return;
          // The address named a file: it opens in the reader, its folder listed beside it.
          if (page.error && notAFolder(page.error)) {
            markFile(node, path);
            settle?.(true);
            return void setLearned((v) => v + 1);
          }
          setListing({ node, asked: path, path: page.path, entries: page.entries, after: page.after, error: page.error, failure: page.failure, loading: false });
          settle?.(!page.error);
          // Home resolved: the address names the folder itself. Only while Files is on screen.
          const now = untrack(place).screen;
          if (closed || now.kind !== "files" || untrack(fileAt)) return;
          if (!page.error && page.path !== path && now.node === node && now.path === path) replacePlace({ project: null, screen: { kind: "files", node, path: page.path } });
          else if (!now.node && !page.error) replacePlace({ project: null, screen: { kind: "files", node, path: page.path } });
        },
        (err: unknown) => {
          if (n !== reads) return;
          setListing({ node, asked: path, path, entries: [], after: null, error: String((err as Error)?.message ?? err), loading: false });
          settle?.(false);
        },
      );
    },
  );
  // A first read says so after 300ms (7.6): the skeleton, and "Reading {name}" in a live region already on the page.
  const [slow, setSlow] = createSignal(false);
  let slowTimer: ReturnType<typeof setTimeout> | undefined;
  onSettled(() => () => clearTimeout(slowTimer));
  createEffect(
    () => !!listing()?.loading && !listing()?.entries.length,
    (waiting) => {
      clearTimeout(slowTimer);
      if (!waiting) return void setSlow(false);
      slowTimer = setTimeout(() => setSlow(true), 300);
    },
  );
  /** Check again and Try again: the volumes looked at afresh, then the folder read again. */
  const readAgain = async () => {
    await volumes.check().catch(() => null);
    const done = new Promise<boolean>((r) => (settle = r));
    forceNext = true;
    setAgain((v) => v + 1);
    clearTimeout(againTimer);
    const ok = await Promise.race([done, new Promise<boolean>((r) => (againTimer = setTimeout(() => r(false), CHECK_AGAIN_MS)))]);
    clearTimeout(againTimer);
    settle = null;
    return ok;
  };
  const [more, setMore] = createSignal(false);
  const readMore = async () => {
    const l = listing();
    if (!l?.after || more()) return;
    const n = reads;
    setMore(true);
    setMoreError("");
    try {
      const page = await readPage(l.node, l.path, l.after);
      if (n !== reads) return;
      if (page.error) return void setMoreError(readError(page.error, nameOfNode(l.node)));
      const have = new Set(l.entries.map((e) => e.name));
      setListing({ ...l, entries: [...l.entries, ...page.entries.filter((e) => !have.has(e.name))], after: page.after });
    } catch (err) {
      if (n === reads) setMoreError(readError(String((err as Error)?.message ?? err), nameOfNode(l.node)));
    } finally {
      setMore(false);
    }
  };
  const here = () => listing()?.path ?? folder() ?? HOME;
  // The Terminal opens a new shell on this machine in the folder shown (its home when it is the home: `~` is no path a
  // node takes).
  const openTerminalHere = () => go({ project: null, screen: { kind: "terminal", node: nodeId(), ...(here() && here() !== HOME ? { cwd: here() } : {}) } });
  const location = () => volumeAt(here(), vols());
  /** What the folder's failed read shows: the calm block where the node named why, else the failure line. */
  const failure = createMemo(() => {
    const l = listing();
    if (!l?.error) return null;
    return failureOf(l.failure, l.error, { machine: machine(), os: os(), macos: macos(), path: l.path, kept: vols() });
  });

  // ---------------------------------------------------------------- a drive that goes while its folder is open
  const [gone, setGone] = createSignal<string | null>(null);
  let lastVol: Volume | null = null;
  createEffect(
    () => volumes.state(),
    (st) => {
      const list = st.answer?.volumes ?? [];
      const here_ = untrack(here);
      const now = untrack(folder) ? volumeAt(here_, list) : undefined;
      const same = (a: Volume, b: Volume) => a.id === b.id || plainPath(a.path) === plainPath(b.path);
      if (lastVol && lastVol.kind !== "home" && lastVol.kind !== "internal" && st.gone.some((g) => same(g, lastVol!)) && !list.some((v) => same(v, lastVol!))) {
        setGone(lastVol.name);
        return;
      }
      if (untrack(gone) && lastVol && list.some((v) => same(v, lastVol!))) {
        setGone(null);
        forceNext = true;
        setAgain((v) => v + 1);
      }
      if (now) lastVol = now;
    },
  );
  createEffect(
    () => `${nodeId()}\u0000${folder() ?? ""}`,
    () => {
      lastVol = null;
      setGone(null);
    },
  );
  const goneTrouble = (): Trouble | null => {
    const name = gone();
    return name ? { status: "unmounted", word: t("files.place.unmounted"), title: t("files.place.gone", { name }), sentence: t("files.place.plugIn", { machine: machine() }), steps: [], fault: false, icon: "i-plug" } : null;
  };

  // ---------------------------------------------------------------- rows
  const [query, setQuery] = createSignal("");
  const [hidden, setHidden] = createSignal(keptValue(KEPT_HIDDEN) === "1");
  const [sort, setSort] = createSignal<Sort>({ key: "name", dir: "asc" });
  const rows = createMemo(() => sortEntries(visibleEntries(listing()?.entries ?? [], { query: query(), hidden: hidden() }), sort()));
  const hiddenCount = createMemo(() => (listing()?.entries ?? []).filter(isDot).length);
  const showHidden = (v: boolean) => {
    setHidden(v);
    keepValue(KEPT_HIDDEN, v ? "1" : null);
  };
  const sortBy = (key: SortKey) => setSort((s) => nextSort(s, key));
  const ariaSort = (key: SortKey) => (sort().key === key ? (sort().dir === "asc" ? "ascending" : "descending") : "none");

  // The row a file was opened from, to take the focus back when the file closes; "Show in folder"'s row, once drawn.
  let lastRow: HTMLElement | null = null;
  let listEl: HTMLElement | undefined;
  let rootEl: HTMLElement | undefined;
  createEffect(
    () => (listing()?.loading ? "" : `${listing()?.node ?? ""}\u0000${listing()?.path ?? ""}\u0000${rows().length}`),
    (k) => {
      const l = untrack(listing);
      if (!k || !l) return;
      const path = takeReveal(l.node, l.path);
      if (!path) return;
      setTimeout(() => {
        const row = listEl?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"] .fx-n`);
        row?.scrollIntoView({ block: "center" });
        row?.focus({ preventScroll: true });
      }, 0);
    },
  );

  // ---------------------------------------------------------------- the path bar
  // The folders projects send: a row each on the root. One bound to a machine only on that machine (RF-2); an unbound
  // one on the machine the project runs on (any when it names none).
  const projectFolders = createMemo(() => {
    const out: Array<{ label: string; project: string; path: string; title: string }> = [];
    const seen = new Set<string>();
    for (const p of projects()) {
      if (str(p.state) === "archived") continue;
      for (const f of sentFoldersOf(p)) {
        if (!folderShownOn(f, str(p.target), nodeId()) || seen.has(f.path)) continue;
        seen.add(f.path);
        out.push({ label: baseName(f.path) || str(p.name), project: str(p.name), path: f.path, title: `${str(p.name)}: ${f.path}` });
      }
    }
    return out;
  });
  /** The path bar's folders, after the location button: those above the one shown as crumbs, and its own name last. */
  const path = createMemo(() => crumbsUnder(here(), location()?.path));
  const pathAbove = createMemo((): Crumb[] => path().slice(0, -1).map((c) => ({ key: c.path, to: folderAt(c.path), label: c.name, icon: { kind: "sprite", i: "i-folder" }, pending: false })));
  const locationItems = (): MenuLine[] => [
    ...vols().map((v) => ({ value: `v:${v.id}`, label: v.name, icon: placeIcon(v.kind), hint: stateWord(v), checked: location()?.id === v.id })),
    ...(vols().length ? (["-"] as MenuLine[]) : []),
    { value: "root", label: t("filesScreen.allLocations"), icon: "i-layers" },
  ];
  const onLocation = (value: string) => {
    if (value === "root") return toRoot();
    const v = vols().find((x) => `v:${x.id}` === value);
    if (v) open(nodeId(), v.path);
  };

  // ---------------------------------------------------------------- a file
  // The reader's pane is the Deliverable Surface (DELIVERABLES_UNIFIED_SPEC 11.3): it reads the file itself, by its
  // stream address or over the line, so this only says which file is shown.
  const [shown, setShownSignal] = createSignal<Shown | null>(null);
  // What was last asked to be shown, held beside the signal: under Solid 2.0 a set is not read back until it settles.
  let current: Shown | null = null;
  const setShown = (s: Shown | null) => {
    current = s;
    setShownSignal(s);
  };
  onSettled(() => () => {
    current = null;
  });
  const same = (s: Shown) => current?.path === s.path && current?.node === s.node;
  /** Shows the file the address names: in the reader beside the list, or as the phone's full screen. */
  const view = async (node: string, path: string) => {
    const name = baseName(path);
    const listed = (listingNow?.node === node && listingNow.path === parentOf(path) ? listingNow.entries : keptFolder(node, parentOf(path) ?? "")?.entries)?.find((e) => e.name === name);
    setShown({ node, path, name, size: Number(listed?.size ?? 0), modified: listed?.modified ?? null, loading: false });
  };
  // The file the address names: shown when it changes (another file, another machine), let go at a folder.
  createEffect(
    () => `${nodeId()}\u0000${fileAt() ?? ""}\u0000${up() ? 1 : 0}`,
    (key) => {
      const [node, path, on] = key.split("\u0000") as [string, string, string];
      if (!path || !node) return void setShown(null);
      if (current && current.node === node && current.path === path) return;
      if (on !== "1") return;
      void view(node, path);
    },
  );
  const checkFile = async () => {
    const s = current;
    await volumes.check().catch(() => null);
    if (s) await view(s.node, s.path);
    return !current?.trouble;
  };
  // Downloads on their way, by machine and path: a second click never reads the same file twice at once.
  const keyOf = (s: Pick<Shown, "node" | "path">) => `${s.node}\n${s.path}`;
  const busy = new Set<string>();
  /** Those read here, by the same key: a second press brings back the toast put away. */
  const transfers = new Map<string, Transfer>();
  const [downloading, setDownloading] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  const mark = (key: string, on: boolean) => {
    if (on) busy.add(key);
    else busy.delete(key);
    setDownloading(new Set(busy));
  };
  // Any size: saved by the browser straight from the hub's address where the screen reaches it directly, none of it held
  // here; else read a piece at a time into a Blob (`readWholeBlob`), never one copy of it all in the page. `wanted`
  // says whether it is still wanted (the file still shown; Files still open, for a row's).
  const saveFile = async (s: Pick<Shown, "node" | "path" | "name">, wanted: () => boolean) => {
    const key = keyOf(s);
    if (busy.has(key)) return transfers.get(key)?.raise();
    mark(key, true);
    let via: ReturnType<typeof transfer> | null = null;
    try {
      if (await streamDownload({ kind: "node", node: s.node, path: s.path }, s.name)) return;
      if (!wanted()) return;
      // Read here, a piece at a time: its toast says how far it has got, with Cancel.
      via = transfer(s.name);
      const mine = via;
      transfers.set(key, via);
      // The apps take at most 2 GiB in pieces (`FILE_SAVE_MOST`): a larger file is refused at its first piece, never read.
      const { blob } = await readWholeBlob(null, s.path, { node: s.node, stopped: () => mine.stopped() || !wanted(), signal: mine.signal, onProgress: mine.onProgress, ...(savesNatively() ? { most: FILE_SAVE_MOST } : {}) });
      mine.done();
      if (wanted() && !mine.stopped()) save(s.name, blob);
    } catch (err) {
      if (err instanceof ReadStopped || via?.stopped() || !wanted()) return;
      const why = String((err as Error)?.message ?? err);
      // Past what an app saves in pieces (or an older hub gives whole): said as every save that did not land is.
      toast({ text: tooLargeHere(why) ? t("filesScreen.save.couldntSaveName", { name: s.name }) : t("filesScreen.whyNotDownloaded", { why: readError(why, nameOfNode(s.node)) }), tone: "fault" });
    } finally {
      via?.done();
      transfers.delete(key);
      mark(key, false);
    }
  };
  const download = (s: Shown) => saveFile(s, () => same(s));
  /** A row's Download: the file saved straight from its row, never opened first. */
  const downloadRow = (e: Entry) => saveFile({ node: nodeId(), path: joinPath(here(), e.name), name: e.name }, () => !closed);
  const rowBusy = (e: Entry) => downloading().has(`${nodeId()}\n${joinPath(here(), e.name)}`);
  /**
   * Start thread on a file: a new thread's composer carrying a brief about it ("Not sent": the file, its machine when
   * there are several, the part picked), the words typed in its draft. Nothing is made or sent until the member presses
   * Start there. The move waits a microtask, so the reader's close steps (a phone's Full screen and what it made inert)
   * finish first.
   */
  const startThread = async (s: Shown, text: string, about: DeliverableSelector | null) => {
    try {
      // The reader's close steps first (unsaved edits asked about): a no seeds no draft and opens nothing.
      if (!(await readerLeaves())) return;
      const b = fileBrief({ project: null, name: s.name, path: s.path, node: s.node, machine: many() ? nameOfNode(s.node) || null : null, selection: about });
      if (text.trim()) seedNewDraft(null, text);
      queueMicrotask(() => discussBrief(b));
    } catch (e) {
      // Its caller never waits on it (`onStartThread` answers at once): said here, never an unhandled rejection.
      toast({ text: e instanceof Error ? e.message : t("filesScreen.threadNotStarted"), tone: "fault" });
    }
  };
  const copyPath = async (path: string) => {
    if (await copyText(path)) toast(t("filesScreen.copied"));
    else toast({ text: t("filesScreen.copyFailed"), tone: "fault" });
  };
  /** The reader's close steps (Office saves first, R-5), from its surface as it mounts. */
  let readerCheck: (() => Promise<boolean>) | null = null;
  /** The reader's save state (`saveCheck`): null once nothing is left unsaved. */
  let readerSave: DeliverableSaveCheck | null = null;
  const readerLeaves = async () => !readerCheck || (await readerCheck().catch(() => false));
  // Leaving Files with unsaved edits in the reader (a link, the sidebar, Back, Start thread) asks first: its close steps
  // run, and a no keeps the screen. Clean, or the same file shown another way (Expanded, Compare, a note), goes at once.
  onSettled(() =>
    beforeLeave((next) => {
      const f = untrack(fileAt);
      if (!f || !readerSave || readerSave() === null) return true;
      if (next.screen.kind === "files" && next.screen.node === untrack(nodeId) && plainPath(next.screen.path ?? "") === f) return true;
      return readerLeaves();
    }),
  );
  /** Closes the file from outside its surface (Escape on the list): once its close steps said go on. Expanded, it only
   *  goes back beside the list, as its own Back does: nothing is closed. */
  const leaveFile = async () => {
    if (fileView() === "expanded" && !phone()) return showFileAs(null);
    if (!(await readerLeaves())) return;
    if (phone() && !fileView()) closePhoneFile();
    else closeFile();
  };
  /**
   * Puts the focus on what `find` gives once it is drawn, a frame at a time for up to `ms`: once `ready()` (the move
   * that shows it is up: a step Back's place changes at once, its history landing later, on its popstate), and only while
   * the focus is lost (on the page itself, on something no longer drawn, as the row a narrow pane hides under the reader,
   * or inside what is `leaving` in Files: a Side Panel's own reader keeps its focus), so a person who moved on is never
   * pulled back. One wait at a time: a later one (another file, the file closed) or Files leaving the screen ends the one
   * before at once.
   */
  let focusSeq = 0;
  let focusFrame = 0;
  onSettled(() => () => {
    focusSeq++;
    cancelAnimationFrame(focusFrame);
  });
  const focusOnceDrawn = (find: () => HTMLElement | null | undefined, o: { ready: () => boolean; ms?: number; scroll?: boolean; leaving?: string }) => {
    const seq = ++focusSeq;
    cancelAnimationFrame(focusFrame);
    const until = performance.now() + (o.ms ?? 10_000);
    const next = () => void (focusFrame = requestAnimationFrame(step));
    const step = () => {
      if (seq !== focusSeq || performance.now() > until) return;
      if (!o.ready()) return next();
      const now = document.activeElement as HTMLElement | null;
      const leaving = !!o.leaving && !!now && !!rootEl?.contains(now) && !!now.closest(o.leaving);
      const held = !!now && now !== document.body && now.isConnected && now.getClientRects().length > 0 && !leaving;
      if (held) return;
      const el = find();
      if (el?.isConnected && el.getClientRects().length) return el.focus({ preventScroll: !o.scroll });
      next();
    };
    next();
  };
  /**
   * A file opened where the list gives way to the reader (a pane under 680px, a phone): the focus goes into the reader,
   * its title once the file is read (or what went wrong, when it could not be), so Escape still reaches Files and a
   * screen reader is told where it is. Beside the list the row keeps it.
   */
  const focusReader = (path: string) =>
    // Never the name in the bar that stands in while the file opens: it goes as the file's own comes.
    focusOnceDrawn(() => [...(rootEl?.querySelectorAll<HTMLElement>(".dlv .dlv-title, [data-reader-trouble] button, .dlv-state-shell:has([data-reader-trouble]) .dlv-title") ?? [])].find((e) => e.getClientRects().length), {
      ready: () => fileAt() === path,
    });
  /**
   * The focus back on the row a file was opened from, once its folder is drawn again: under 680px the list is still
   * hidden the moment the file closes, so a focus then would be lost too. The reader's own title (where Escape was
   * pressed) is leaving with it, so it never counts as the focus held.
   */
  const focusRow = (path: string) =>
    focusOnceDrawn(() => (lastRow?.isConnected ? lastRow : listEl?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"] .fx-n`)), {
      ready: () => !fileAt(),
      ms: 3_000,
      scroll: true,
      leaving: ".dlv",
    });
  /** Closes the phone's file: Back to its folder, and the focus back on its row. */
  const closePhoneFile = () => {
    const path = fileAt();
    if (!path) return;
    back();
    focusRow(path);
  };
  /** Closes the file on the desktop: the folder it is in, and the focus back on its row. */
  const closeFile = () => {
    const path = fileAt();
    if (!path) return;
    const dir = parentOf(path);
    const back = previousPlace();
    // Opened from its folder: Back is the way there, so the folder is never in the history twice.
    if (back?.screen.kind === "files" && back.screen.node === nodeId() && plainPath(back.screen.path ?? "") === plainPath(dir ?? "")) goBack(back);
    else open(nodeId(), dir, { replace: true });
    focusRow(path);
  };
  const showInFolder = (path: string) => {
    open(nodeId(), parentOf(path));
  };

  // A row: a folder or a link opens as an address (a link to a file answers so, and opens in the reader); a file opens in the reader.
  const pick = async (e: Entry, el: HTMLElement) => {
    lastRow = el;
    const path = joinPath(here(), e.name);
    // The file in the reader runs its close steps first (an Office save, R-5) before another takes its place.
    if (fileAt() && fileAt() !== path && !(await readerLeaves())) return;
    if (e.kind === "folder") return open(nodeId(), path);
    // A link opens as an address; one to a file is a file once it answers so, and the reader takes the focus then (one
    // to a folder never is, and its wait ends with the next).
    if (e.kind === "link") {
      open(nodeId(), path);
      return focusReader(path);
    }
    // A file opened from the list on the desktop takes the reader's place, not a step of history.
    open(nodeId(), path, { file: true, replace: !phone() && !!fileAt() });
    focusReader(path);
  };
  const picked = (e: Entry) => fileAt() === joinPath(here(), e.name);

  // ---------------------------------------------------------------- along the folder's files
  /** The files in the list as it stands (its sort, its filter, hidden or not): never a folder, a link or a device. */
  const walk = createMemo(() => rows().filter((e) => e.kind === "file").map((e) => ({ name: e.name, path: joinPath(here(), e.name) })));
  const fileStep = stepHold();
  // Let go of with the file it was for: that file closed while it still opened (by Back too), or another put in its place.
  createEffect(fileAt, (path) => {
    if (!path || !fileStep.heldFor(path)(false)) fileStep.drop();
  });
  /** The next file in the reader's place, shown as this one is (from Compare, Expanded). Its close steps have run. */
  const stepFile = async (dir: StepDir, by: StepBy) => {
    const from = untrack(fileAt);
    const beyond = () => {
      const all = untrack(walk);
      const at = all.findIndex((f) => f.path === from);
      return at < 0 ? undefined : all[at + dir];
    };
    let next = beyond();
    // Past the last file read, the folder's next page first, until one of them is a file the list shows.
    while (!next && dir === 1 && listingNow?.after) {
      const had = listingNow.after;
      await readMore();
      flush();
      if (closed || untrack(fileAt) !== from) return;
      if (listingNow?.after === had) return void (untrack(moreError) && toast({ text: untrack(moreError), tone: "fault" }));
      next = beyond();
    }
    if (!next) return;
    const { path } = next;
    fileStep.put(dir, by, path);
    lastRow = null;
    markFile(nodeId(), path);
    // In the entry it stands on, so Back still goes to the folder.
    replacePlace({ project: null, screen: { kind: "files", node: nodeId(), path, ...(fileView() ? { view: "expanded" as const } : {}) } });
    requestAnimationFrame(() => listEl?.querySelector(`[data-path="${CSS.escape(path)}"]`)?.scrollIntoView({ block: "nearest" }));
  };
  /** The files the one in the reader stands among: none until its folder is read, or while the filter leaves it out. */
  const siblings = createMemo((): FileSiblings | null => {
    const path = fileAt();
    const all = walk();
    const at = path ? all.findIndex((f) => f.path === path) : -1;
    if (at < 0) return null;
    // A folder with more to read: how many there are is not known, and Next reads on.
    const more = !!listing()?.after;
    return {
      at,
      total: all.length + (more ? 1 : 0),
      counted: !more,
      name: all[at]!.name,
      before: all[at - 1]?.name,
      after: all[at + 1]?.name,
      onStep: (dir, by) => void stepFile(dir, by),
    };
  });
  /**
   * The same, for the reader of `s`: it takes the step to its own file alone. The address moves on first, and the reader
   * of the file left, still drawn for a moment, would take the next one's.
   */
  const siblingsOf = (s: Shown): FileSiblings | null => {
    const among = siblings();
    return among && { ...among, heldStep: fileStep.heldFor(s.path) };
  };

  /**
   * A step that had the focus while the file was looked up: put back in the file's own bar. Never once the reader is
   * closed or on another file, nor over a pointer's step to this one.
   */
  const stepLeft = (path: string, step: HeldStep) => {
    if (untrack(fileAt) === path && fileStep.heldFor(path)(false)?.by !== "pointer") fileStep.put(step.dir, step.by, path);
  };

  // ---------------------------------------------------------------- a row's own actions (Files Wave 3b)
  // A file's Download and Show in Finder / Explorer / Files, a folder's Show in…, each from its row without opening it.
  // The desktop's sit at the row's end, in view on hover, on focus within the row, and always under a finger; the
  // phone's are one "More" button per row. A press never reaches the row: the file is not opened first.
  // A regular file only: a link's kind is not known here, and a pipe, socket or device (`other`) is refused by the node.
  const savable = (e: Entry) => e.kind === "file";
  const showable = (e: Entry) => reveal.can(joinPath(here(), e.name));
  const revealRow = (e: Entry) => void reveal.run(joinPath(here(), e.name));
  /** "Show report.pdf in Finder": the row's name in the words, so a list of them reads apart. */
  const revealRowLabel = (e: Entry) => rowRevealLabel(reveal.label(), e.name);
  // Open in default app (Wave N4): a regular file on this computer, in the desktop app alone; never a folder, a link,
  // a file on another machine or a file the hub keeps.
  const nativeFiles = desktopFilesAvailable();
  const openable = (e: Entry) => nativeFiles && e.kind === "file" && thisComputer();
  const openDefaultRow = async (e: Entry) => {
    const why = await openDefaultLocalFile(joinPath(here(), e.name));
    if (why) toast({ text: t("filesScreen.notOpened", { why, name: e.name }), tone: "fault" });
  };
  // A regular file's row drags out into Finder, Mail or the desktop (the desktop app, a mouse): from where it is on this
  // computer, else staged from the machine's copy first.
  const rowDrag = useNativeFileDrag();
  const rowDragOut = (e: Entry): DragOut | null => {
    if (!rowDrag.available || e.kind !== "file") return null;
    const path = joinPath(here(), e.name);
    if (thisComputer()) return { kind: "local", path, name: e.name };
    // A file on another machine: staged from the hub's stream, or read over the line capped; on no other line.
    if (!stagesForDrag()) return null;
    const node = nodeId();
    return {
      kind: "stage",
      key: `node:${node}:${path}`,
      name: e.name,
      from: mintedStage((r) => nodeFileAddress(node, path, null, { most: r.most, stopped: r.stopped, noProbe: true }, "attachment")),
    };
  };
  const rowStaging = (e: Entry) => rowDrag.staging() === `node:${nodeId()}:${joinPath(here(), e.name)}`;
  const rowActs = (e: Entry) => (
    <span class="fx-ras">
      <Show when={savable(e)}>
        <button
          type="button"
          class="u-ib fx-ra"
          aria-label={t("filesScreen.downloadName", { name: e.name })}
          title={t("files.save.download")}
          aria-busy={rowBusy(e) ? "true" : undefined}
          onClick={(ev) => {
            ev.stopPropagation();
            void downloadRow(e);
          }}
        >
          <Ic i="i-dl" class="u-ic" />
        </button>
      </Show>
      <Show when={openable(e)}>
        <button
          type="button"
          class="u-ib fx-ra"
          aria-label={t("filesScreen.openNameInDefaultApp", { name: e.name })}
          title={t("filesScreen.openInDefaultApp")}
          onClick={(ev) => {
            ev.stopPropagation();
            void openDefaultRow(e);
          }}
        >
          <Ic i="i-open-app" class="u-ic" />
        </button>
      </Show>
      <Show when={showable(e)}>
        <button
          type="button"
          class="u-ib fx-ra"
          aria-label={revealRowLabel(e)}
          title={reveal.label()}
          aria-busy={reveal.busy(joinPath(here(), e.name)) ? "true" : undefined}
          onClick={(ev) => {
            ev.stopPropagation();
            revealRow(e);
          }}
        >
          <Ic i="i-open" class="u-ic" />
        </button>
      </Show>
    </span>
  );
  // Pin to sidebar (Sidebar Pages S4): a file, never a folder, on Home's sidebar (files belong to no project).
  const views = useViews();
  const pinnedFile = (path: string) => !!filePin(views(), nodeId(), path, null);
  const pinItem = (path: string): MenuLine => ({ value: "pin", label: pinnedFile(path) ? t("filesScreen.unpinFromSidebar") : t("filesScreen.pinToSidebar"), icon: "i-pin" });
  const togglePin = (path: string, name: string) => void toggleFilePin(views, { node: nodeId(), path, name }, null, !pinnedFile(path));
  const rowItems = (e: Entry): MenuLine[] => [
    ...(savable(e) ? [{ value: "dl", label: t("files.save.download"), icon: "i-dl" }] : []),
    ...(openable(e) ? [{ value: "open-default", label: t("filesScreen.openInDefaultApp"), icon: "i-open-app" }] : []),
    ...(showable(e) ? [{ value: "reveal", label: reveal.label(), icon: "i-open" }] : []),
    ...(e.kind === "file" ? [pinItem(joinPath(here(), e.name))] : []),
  ];
  const onRowItem = (e: Entry, v: string) => {
    if (v === "dl") return void downloadRow(e);
    if (v === "open-default" && openable(e)) return void openDefaultRow(e);
    if (v === "reveal") return revealRow(e);
    if (v === "pin" && e.kind === "file") return togglePin(joinPath(here(), e.name), e.name);
  };
  /** The folder on screen can be shown: read, on a machine that shows files. */
  const showsFolder = () => !!listing() && !listing()!.error && !listing()!.loading && reveal.can(here());

  // ---------------------------------------------------------------- the phone's two sheets and its bars
  const [where, setWhere] = createSignal(false);
  /** "Where this folder is": the folder, then each folder above it up to its location. */
  const chain = createMemo(() => {
    const out: Array<{ path: string; name: string; icon: string }> = [];
    const loc = location();
    for (let p: string | null = here(); p; p = parentOf(p)) {
      const v = vols().find((x) => plainPath(x.path).replace(/[\\/]+$/, "") === plainPath(p!).replace(/[\\/]+$/, ""));
      out.push({ path: p, name: v ? v.name : baseName(p), icon: v ? placeIcon(v.kind) : "i-folder" });
      if (v && loc && v.id === loc.id) break;
    }
    return out;
  });
  const sortItems = (): MenuLine[] => {
    const way = (k: SortKey) => (sort().key !== k ? "" : k === "name" ? t(sort().dir === "asc" ? "filesScreen.aToZ" : "filesScreen.zToA") : k === "size" ? (sort().dir === "asc" ? t("filesScreen.smallestFirst") : t("filesScreen.largestFirst")) : sort().dir === "asc" ? t("filesScreen.oldestFirst") : t("filesScreen.newestFirst"));
    const item = (k: SortKey, label: string): MenuLine => ({ value: `sort:${k}`, label: way(k) ? `${label}${t("files.list.facts")}${way(k)}` : label, checked: sort().key === k });
    return [
      item("name", t("filesScreen.name")),
      item("size", t("filesScreen.size")),
      item("modified", t("filesScreen.modified")),
      "-",
      { value: "hidden", label: t("filesScreen.hiddenFiles"), checked: hidden() },
      { value: "copy", label: t("filesScreen.copyPath"), icon: "i-copy" },
      ...(showsFolder() ? [{ value: "reveal", label: reveal.label(), icon: "i-open" }] : []),
    ];
  };
  const onSortItem = (v: string) => {
    if (v.startsWith("sort:")) return sortBy(v.slice(5) as SortKey);
    if (v === "hidden") return showHidden(!hidden());
    if (v === "copy") return void copyPath(here());
    if (v === "reveal") return void reveal.run(here());
  };
  const fileItems = (): MenuLine[] => [
    { value: "dl", label: t("files.save.download"), icon: "i-dl", disabled: !shown() || !!shown()?.error || !!shown()?.trouble },
    { value: "copy", label: t("filesScreen.copyPath"), icon: "i-copy" },
    { value: "show", label: t("filesScreen.showInFolder"), icon: "i-folder" },
  ];
  const onFileItem = (v: string) => {
    const s = shown();
    const path = fileAt();
    if (!path) return;
    if (v === "dl" && s) return void download(s);
    if (v === "copy") return void copyPath(path);
    if (v === "show") return showInFolder(path);
  };
  /** The folder above what is shown, for a Back with no screen behind it in this session: a file's folder, a folder's. */
  const upPlace = (): Place => {
    const f = fileAt();
    const dir = folder();
    if (f) return { project: null, screen: { kind: "files", node: nodeId(), ...(parentOf(f) ? { path: parentOf(f)! } : {}) } };
    const parent = dir ? parentOf(dir) : null;
    const loc = location();
    // A location's own folder steps back to the root, not to the folder its drive is mounted in.
    const toLoc = !dir || (loc && plainPath(loc.path).replace(/[\\/]+$/, "") === plainPath(dir).replace(/[\\/]+$/, ""));
    return { project: null, screen: { kind: "files", node: nodeId(), ...(!toLoc && parent ? { path: parent } : {}) } };
  };
  /** The app's one Back: to the screen this one was opened from (a thread's file link, Search), else up a folder. */
  const back = () => void goBack(upPlace());
  // The folders above, by the names their drives have, up to the location's own and never to the folder it is mounted in,
  // then the machine's own page: its trail, and every Back with nothing behind it (a swipe, Android's, the keys).
  const steps = createMemo(
    () => {
      const at = shownPlace();
      if (at.screen.kind !== "files" || !folder()) return null;
      const folders = (fileAt() ? chain() : chain().slice(1)).map((c): Above => ({ to: folderAt(c.path), label: c.name, icon: { kind: "sprite", i: c.icon } }));
      return { at, steps: [...folders, { to: folderAt(null) }] };
    },
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  createEffect(steps, (s) => (s ? sayAbove(s.at, s.steps) : undefined));
  /** A crumb pressed. The folder a file is open beside gives its row the keyboard again. */
  const goUp = (c: Crumb) => {
    const file = fileAt();
    const own = isCrumbOf(c, folderAt(here()));
    climb(c, { focus: !(own && file) });
    if (own && file) focusRow(file);
  };
  const folderName = () => {
    const loc = location();
    const p = here();
    return loc && plainPath(loc.path).replace(/[\\/]+$/, "") === plainPath(p).replace(/[\\/]+$/, "") ? loc.name : baseName(p);
  };
  const folderSub = () => {
    const l = listing();
    const loc = location();
    const name = loc ? (folderName() === loc.name ? "" : loc.name) : mountName(here()) !== folderName() ? mountName(here()) : "";
    // What shows: hidden files count only while they show.
    return folderLine(name, l && !l.error && !l.loading ? visibleEntries(l.entries, { hidden: hidden() }).length : null, !!l?.after);
  };

  const goToButton = () => (
    <button type="button" class="u-btn fx-goto-b" onClick={() => openGoTo({ node: nodeId() })} title={t("filesScreen.goToKeys", { key: modKey() })}>
      <Ic i="i-search" class="u-ic" />
      <span>{t("filesScreen.goToFile")}</span>
      <Kbd keys={[modKey(), "P"]} />
    </button>
  );

  // ---------------------------------------------------------------- the folder's list
  const folderList = () => (
    <section class="fx-list" aria-labelledby="fx-h" ref={(el) => (listEl = el)}>
      <h2 class="sr" id="fx-h">
        {folderName()}
      </h2>
      <Show when={!phone()}>
        <div class="fx-path" data-trail-host>
          <Menu
            label={t("filesScreen.locationIs", { name: location()?.name ?? (mountName(here()) || t("filesScreen.locations")) })}
            triggerClass="u-btn fx-loc-b"
            trigger={
              <>
                <Ic i={location() ? placeIcon(location()!.kind) : "i-plug"} class="u-ic" />
                <span class="one">{location()?.name ?? (mountName(here()) || t("filesScreen.locations"))}</span>
                <Ic i="i-down" class="u-ic s" />
              </>
            }
            items={locationItems()}
            onSelect={onLocation}
          />
          <Show when={path().length > 0}>
            <Ic i="i-chev" class="u-ic fx-loc-c" />
          </Show>
          <Crumbs trail={pathAbove()} leaf={path().at(-1)?.name} label={t("filesScreen.path")} shape="stacked" onGo={(c) => goUp(c)} />
          <Show when={showsFolder()}>
            <button
              type="button"
              class="u-btn quiet fx-reveal-b"
              aria-label={reveal.label()}
              title={reveal.label()}
              aria-busy={reveal.busy(here()) ? "true" : undefined}
              onClick={() => void reveal.run(here())}
            >
              <Ic i="i-open" class="u-ic" />
              <span class="fx-reveal-w">{reveal.label()}</span>
            </button>
          </Show>
        </div>
      </Show>
      <p class="sr" role="status" aria-live="polite">
        {slow() && listing()?.loading && !listing()?.entries.length ? t("filesScreen.readingFolder", { folder: folderName() }) : ""}
      </p>
      <Switch>
        <Match when={goneTrouble()}>{(t) => <TroubleBlock trouble={t()} phone={phone()} onLocations={toRoot} />}</Match>
        <Match when={listing()?.loading && !listing()?.entries.length}>
          <Show when={slow()}>
            <Skeleton lines={6} />
          </Show>
        </Match>
        <Match when={failure()?.trouble}>{(t) => <TroubleBlock trouble={t()} path={listing()?.path} phone={phone()} onCheck={readAgain} onLocations={toRoot} />}</Match>
        <Match when={listing()?.error}>
          <Fail text={asSentence(failure()?.text ?? readError(listing()!.error, machine()))} onRetry={() => void readAgain()} />
        </Match>
        <Match when={true}>
          <Show when={!phone() || showsFilter(listing()?.entries.length ?? 0, query())}>
            <div class="fx-tools">
              <Show when={showsFilter(listing()?.entries.length ?? 0, query())}>
                <Search class="fx-find" label={t("filesScreen.filterThisFolder")} placeholder={t("filesScreen.filter")} value={query()} onInput={setQuery} />
              </Show>
              <Show when={!phone()}>
                <Toggle class="fx-pill fx-dot" pressed={hidden()} onPressedChange={(v: boolean) => showHidden(v)}>
                  {t("filesScreen.hiddenFiles")}
                </Toggle>
              </Show>
            </div>
          </Show>
          <Show when={rows().length > 0} fallback={<p class="fx-quiet">{emptyWords(query(), hiddenCount(), hidden())}</p>}>
            <Show
              when={!phone()}
              fallback={
                <ul class="u-list fx-rows" aria-label={t("filesScreen.filesAndFolders")} aria-busy={listing()?.loading ? "true" : undefined}>
                  <For each={rows()} keyed={(e: Entry) => e.name}>
                    {(e) => (
                      <li data-path={joinPath(here(), e().name)} class={{ dim: isDot(e()), "fx-li": true }}>
                        <Row
                          class="fx-n"
                          icon={iconOf(e())}
                          name={<span class="one">{e().name}</span>}
                          second={factsLine(e()) || undefined}
                          chevron={e().kind === "folder" || e().kind === "link"}
                          current={picked(e()) ? "true" : undefined}
                          onClick={(ev) => pick(e(), ev.currentTarget as HTMLElement)}
                        />
                        <Show when={rowItems(e()).length > 0}>
                          <Menu label={t("filesScreen.moreFor", { name: e().name })} triggerClass="u-ib fx-rm" trigger={<Ic i="i-more" class="u-ic" />} items={rowItems(e())} onSelect={(v) => onRowItem(e(), v)} align="end" />
                        </Show>
                      </li>
                    )}
                  </For>
                </ul>
              }
            >
              <table class="fx-t num" aria-busy={listing()?.loading ? "true" : undefined}>
                <thead>
                  <tr>
                    <th scope="col" aria-sort={ariaSort("name")}>
                      <button type="button" onClick={() => sortBy("name")}>
                        {t("filesScreen.name")}
                        <Show when={sort().key === "name"}>
                          <Ic i="i-down" class={sort().dir === "asc" ? "ic s fx-dir" : "ic s fx-dir up"} />
                        </Show>
                      </button>
                    </th>
                    <th scope="col" class="fx-sz" aria-sort={ariaSort("size")}>
                      <button type="button" onClick={() => sortBy("size")}>
                        {t("filesScreen.size")}
                        <Show when={sort().key === "size"}>
                          <Ic i="i-down" class={sort().dir === "asc" ? "ic s fx-dir" : "ic s fx-dir up"} />
                        </Show>
                      </button>
                    </th>
                    <th scope="col" class="fx-md" aria-sort={ariaSort("modified")}>
                      <button type="button" onClick={() => sortBy("modified")}>
                        {t("filesScreen.modified")}
                        <Show when={sort().key === "modified"}>
                          <Ic i="i-down" class={sort().dir === "asc" ? "ic s fx-dir" : "ic s fx-dir up"} />
                        </Show>
                      </button>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  <For each={rows()} keyed={(e: Entry) => e.name}>
                    {(e) => (
                      <tr data-selected={picked(e()) ? "" : undefined} data-path={joinPath(here(), e().name)} class={{ dim: isDot(e()) }}>
                        <th scope="row">
                          <div class="fx-nc">
                            <button
                              type="button"
                              class="fx-n"
                              aria-current={picked(e()) ? "true" : undefined}
                              title={rowStaging(e()) ? t("filesScreen.preparingFile") : e().name}
                              data-drag-out={rowDrag.available && e().kind === "file" ? "" : undefined}
                              aria-busy={rowStaging(e()) ? "true" : undefined}
                              onPointerDown={(ev) => rowDrag.down(ev, rowDragOut(e()))}
                              onClick={(ev) => void pick(e(), ev.currentTarget)}
                            >
                              <Ic i={iconOf(e())} class="ic s" />
                              <span class="one">{e().name}</span>
                            </button>
                            {rowActs(e())}
                          </div>
                        </th>
                        <td class="fx-sz">{e().kind === "folder" || e().kind === "link" ? "" : bytes(Number(e().size ?? 0))}</td>
                        <td class="fx-md">{changed(e().modified, true)}</td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </Show>
          </Show>
          {/* Past the rows, whatever the filter or the hidden files leave of this page: the folder's next page. */}
          <Show when={listing()?.after && !listing()?.loading}>
            <div class="fx-morew">
              <Btn class="fx-more" disabled={more()} aria-busy={more() ? "true" : undefined} onClick={() => void readMore()}>
                {more() ? t("filesScreen.reading") : t("filesScreen.showMore")}
              </Btn>
              <Show when={moreError()}>
                <span class="fx-moree" role="status">
                  {moreError()}
                </span>
              </Show>
            </div>
          </Show>
          <Show when={listing()?.stale}>
            <p class="fx-quiet">{t("filesScreen.readBefore", { machine: machine() })}</p>
          </Show>
        </Match>
      </Switch>
    </section>
  );

  /** Where the file is shown from Files (`?view=`): the reader beside the list, Expanded, or Compare. */
  const fileView = () => {
    const sc = shownScreen();
    return sc.kind === "files" ? (sc.view ?? null) : null;
  };
  const setFileView = (v: "expanded" | "compare" | null) => {
    const sc = place().screen;
    if (sc.kind !== "files") return;
    replacePlace({ project: null, screen: { ...sc, ...(v ? { view: v } : { view: undefined }) } });
  };
  /** Expanded or in Compare the file takes the window, as it does from beside its thread: the sidebar folds meanwhile. */
  const focus = useExpandedFocus(() => !!fileAt() && !!fileView());
  /**
   * The file in the reader shown another way: Expand's own button, or Back's, goes with the bar it stood in, so the
   * focus it held goes to the file's title: Escape still reaches Files.
   */
  const showFileAs = (v: "expanded" | "compare" | null) => {
    setFileView(v);
    const path = fileAt();
    if (path && !phone()) focusReader(path);
  };
  /** The desktop's file has the whole pane: Expanded or in Compare. */
  const whole = () => !phone() && !!fileAt() && !!fileView();
  /**
   * The reader's mount. Expand and Back keep it. A move that ran the surface's close steps (into Compare from beside the
   * list, and Back from it) takes the next one: edits dropped there leave nothing of themselves behind, as in every other
   * host (`placementCloses`, `#14990` P2-N1).
   */
  const [readerMount, setReaderMount] = createSignal(0);
  /** The bar's Close, its close steps run: the file closed however it is shown, its folder there, the focus on its row. */
  const closeReader = () => (phone() ? closePhoneFile() : closeFile());
  /** The pane's width: beside the list, a file needs the split's (files-explorer.css). */
  const [paneWidth, setPaneWidth] = createSignal(0, { ownedWrite: true });
  onSettled(() => {
    if (!rootEl || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => rootEl && setPaneWidth(rootEl.clientWidth));
    ro.observe(rootEl);
    return () => ro.disconnect();
  });
  /**
   * The deliverable the file in the reader is (11.3), by its machine and path, when there is one not archived: the
   * reader opens it as that deliverable, with its thread (Send, Open thread), never as a file no thread knows. Asked
   * once per file; a slow or failed ask opens it as the file it is (`FILE_DELIVERABLE_WAIT_MS`).
   */
  const [fileDeliverable, setFileDeliverable] = createSignal<{ key: string; match: DeliverableRecord | null } | null>(null, { ownedWrite: true });
  /**
   * The revision switched to in the reader (`Rev N ▾`), by the file it was picked on: another file (or the same file
   * read as another deliverable) shows its own head again, never a revision picked on the one before.
   */
  const [readerRev, setReaderRev] = createSignal<{ key: string; rev: string } | null>(null, { ownedWrite: true });
  const fileKey = (s: Pick<Shown, "node" | "path">) => `${s.node}\n${s.path}`;
  createEffect(
    () => {
      const s = shown();
      return s ? fileKey(s) : null;
    },
    (key) => {
      if (!key) return;
      const [node, path] = [key.slice(0, key.indexOf("\n")), key.slice(key.indexOf("\n") + 1)];
      let settled = false;
      // Another file shown since (a quick switch): this answer is for none in view and never lays over its own.
      const settle = (match: DeliverableRecord | null) => {
        if (settled) return;
        settled = true;
        // `current`, not the signal: what was last asked to be shown, read back at once.
        if (!current || fileKey(current) !== key) return;
        setFileDeliverable({ key, match });
      };
      const wait = setTimeout(() => settle(null), FILE_DELIVERABLE_WAIT_MS);
      void findNodeDeliverable(node, path).then(
        (m) => (clearTimeout(wait), settle(m)),
        () => (clearTimeout(wait), settle(null)),
      );
      return () => {
        settled = true;
        clearTimeout(wait);
      };
    },
  );
  /** What the reader opens a file as: its deliverable, the file alone, or null while that is not known yet. */
  const readerAs = (s: Shown): { key: string; match: DeliverableRecord | null } | null => {
    const f = fileDeliverable();
    return f && f.key === fileKey(s) ? { key: f.match ? `d:${f.match.id}:${f.match.thread ?? ""}` : "n", match: f.match } : null;
  };
  /** The reader's pane: the Deliverable Surface on the file as it is now, with "Close file" and "Copy path" (11.3). */
  const reader = (s: Shown, onPhone: boolean) => (
    <Show
      when={readerAs(s) ? `${readerAs(s)!.key}#${readerMount()}` : null}
      keyed
      fallback={
        <DeliverableStateShell placement={placementIn(onPhone)} name={s.name} appSidebar={focus.appSidebar()} onClose={closeReader} closeLabel={t("filesScreen.closeFile")} siblings={siblingsOf(s)} onStepLeft={(step) => stepLeft(s.path, step)}>
          <Skeleton lines={5} />
        </DeliverableStateShell>
      }
    >
      {(_as) => readerOf(s, onPhone, readerAs(s)?.match ?? null)}
    </Show>
  );
  const placementIn = (onPhone: boolean): DeliverablePlacement => (onPhone ? "mobile" : fileView() === "compare" ? "compare" : fileView() === "expanded" ? "fullpage" : "panel");
  const readerOf = (s: Shown, onPhone: boolean, match: DeliverableRecord | null) => (
    <DeliverableView
      target={match ? { kind: "deliverable", id: match.id } : { kind: "node", node: s.node, path: s.path }}
      // Version history in Files too: the reader shows the revision picked, the head again for its own row.
      rev={match && readerRev()?.key === `${fileKey(s)}|${match.id}` ? readerRev()!.rev : null}
      onPickRevision={match ? (r, opts) => setReaderRev(opts?.latest ? null : { key: `${fileKey(s)}|${match.id}`, rev: r.id }) : undefined}
      thread={match?.thread ?? undefined}
      onOpenThread={match?.thread ? () => go({ project: match.project ?? null, screen: { kind: "thread", id: match.thread! } }) : undefined}
      placement={placementIn(onPhone)}
      onPlacementChange={(p) => {
        const from = placementIn(onPhone);
        showFileAs(p === "fullpage" ? "expanded" : p === "compare" ? "compare" : null);
        if (placementCloses(from, p)) setReaderMount((n) => n + 1);
      }}
      onPhase={focus.onPhase}
      appSidebar={focus.appSidebar()}
      context="files"
      closeLabel={t("filesScreen.closeFile")}
      onClose={closeReader}
      canShowBeside={!!fileView() && !onPhone && paneWidth() - sidebarReturns() >= SPLIT_LEAST}
      besideLabel={t("deliverables.place.besideList")}
      siblings={siblingsOf(s)}
      nameHint={s.name}
      onCopyPath={() => void copyPath(s.path)}
      sidebarPin={{ pinned: !!filePin(views(), s.node, s.path, null) }}
      onToggleSidebarPin={(pinned) => void toggleFilePin(views, { node: s.node, path: s.path, name: s.name }, null, pinned)}
      note={(shownScreen() as { note?: string }).note ?? null}
      // Notes open only for a note asked for (as DeliverablePage): Expanded never opens an empty Notes sheet over the file.
      notesOpen={!!(shownScreen() as { note?: string }).note}
      standalone={!match?.thread}
      // A new thread's composer about the file, with the words typed in its draft: nothing is made or sent until Start.
      onStartThread={(text, about) => (startThread(s, text, about), Promise.resolve(null))}
      onSaid={(w) => toast(w)}
      // What went wrong, in its own words: a file that is gone, a machine away, a read refused, a line that dropped (13).
      fallback={(why, retry, file) => <ReaderTrouble why={why} machine={nameOfNode(s.node)} file={file} onRetry={retry} />}
      closeCheck={(c) => (readerCheck = c)}
      saveCheck={(c) => (readerSave = c)}
    />
  );

  /** What every screen of Files shows before a machine can be browsed: machines loading, none paired, none online. */
  const noMachine = () => (
    <Show when={nodesLoaded()} fallback={<Skeleton lines={5} />}>
      <Empty icon="i-laptop" title={t("filesScreen.noMachineIsPairedYet")} text={t("filesScreen.pairOne")} />
    </Show>
  );

  /**
   * A key meant for what is being typed: words still being composed, or a field (its Escape is its own, never the file's).
   * An empty search field outside the reader (the folder's filter) is the exception: its first Escape empties it and
   * stops there (`kit/Search`), so one that reaches Files was pressed on nothing typed and closes the file.
   */
  const typing = (e: KeyboardEvent) => {
    if (e.isComposing) return true;
    const t = e.target;
    if (t instanceof HTMLInputElement && t.matches(".u-search-in") && !t.value && !t.closest(".dlv")) return false;
    return (
      t instanceof Element &&
      (!!t.closest("input, textarea, select, [contenteditable=''], [contenteditable='true'], [contenteditable='plaintext-only']") || (t instanceof HTMLElement && t.isContentEditable))
    );
  };

  return (
    <div
      class="main fx"
      ref={(el) => (rootEl = el)}
      onKeyDown={(e) => e.key === "Escape" && fileAt() && !e.defaultPrevented && !typing(e) && (e.preventDefault(), void leaveFile())}
    >
      <Switch>
        {/* The root: Locations, Recent, From threads, Projects. */}
        <Match when={!folder()}>
          <section class="u-page fx-page" data-layout="wide">
            <header class="u-bar">
              <ScreenTrail />
              <div class="u-bar-who">
                <h1 class="u-bar-t" tabindex={-1}>
                  {t("filesScreen.title")}
                </h1>
              </div>
              <div class="u-bar-tools">
                <SyncChromeStatus />
                <Show when={!phone() && nodes().length > 0}>{goToButton()}</Show>
              </div>
            </header>
            <SyncOfflineBar />
            <div class="u-body">
              <div class="u-col">
                <Show when={nodes().length > 0} fallback={noMachine()}>
                  <FilesRoot
                    node={nodeId()}
                    machine={machine()}
                    macos={macos()}
                    machines={nodes().map((n) => ({ id: str(n.id), name: str(n.name), online: online(n) }))}
                    online={up()}
                    phone={phone()}
                    volumes={volumes}
                    projects={projectFolders()}
                    onMachine={choose}
                    onOpen={(path, file) => open(nodeId(), path, { file })}
                    onGoTo={() => openGoTo({ node: nodeId() })}
                  />
                </Show>
              </div>
            </div>
          </section>
        </Match>
        {/* The phone's file: its Full screen, its folder the screen above it (11.3). */}
        <Match when={phone() && fileAt()}>
          <Show when={shown()} keyed>
            {(s) => reader(s, true)}
          </Show>
        </Match>
        {/* A folder: the list, and on the desktop the reader beside it once the pane is wide enough. A file Expanded or
            compared from here (`?view=`) is that same reader, the pane its own: the bar and the list step out, and the
            reader is never mounted again (`#59658`). */}
        <Match when={true}>
          {/* Whole, not a `.u-page`: its `auto minmax(0,1fr)` rows put the file in the bar's row, 0px tall. One row, the file. */}
          <section class={whole() ? "fx-page dlv-page" : "u-page fx-page"} data-layout="full">
            <Show when={!whole()}>
              <header class="u-bar">
                <Show
                  when={phone()}
                  fallback={
                    <div class="u-bar-who">
                      <h1 class="u-bar-t" tabindex={-1}>
                        {t("filesScreen.title")}
                      </h1>
                    </div>
                  }
                >
                  <ScreenTrail onGo={(c) => goUp(c)} onMore={() => setWhere(true)} />
                  <div class="u-bar-who fx-who">
                    <h1 class="u-bar-t">
                      <button type="button" class="fx-where-b" aria-haspopup="dialog" onClick={() => setWhere(true)}>
                        <span class="one">{folderName()}</span>
                        <span class="sr">{t("filesScreen.whereThisFolderIs")}</span>
                      </button>
                    </h1>
                    <p class="u-bar-sub">{folderSub()}</p>
                  </div>
                </Show>
                <div class="u-bar-tools">
                  <SyncChromeStatus />
                  {/* A shell on this machine, in this folder (the standalone Terminal). */}
                  <Show when={up() && terminalOffered()}>
                    <button type="button" class="u-ib fx-term" aria-label={t("filesScreen.openInTerminal")} title={t("filesScreen.openInTerminal")} onClick={openTerminalHere}>
                      <Ic i="i-term" class="u-ic" />
                    </button>
                  </Show>
                  <Show when={phone()} fallback={goToButton()}>
                    <button type="button" class="u-ib" aria-label={t("filesScreen.goToFile")} title={t("filesScreen.goToFile")} onClick={() => openGoTo({ node: nodeId() })}>
                      <Ic i="i-search" class="u-ic" />
                    </button>
                    <Menu label={t("filesScreen.sortAndMore")} trigger={<Ic i="i-more" class="u-ic" />} items={sortItems()} onSelect={onSortItem} align="end" />
                  </Show>
                </div>
              </header>
              <SyncOfflineBar />
            </Show>
            <div class="u-body fx-body">
              <Show when={whole() || nodes().length > 0} fallback={<div class="u-col">{noMachine()}</div>}>
                <Show
                  when={whole() || up() || listing()?.entries.length}
                  fallback={
                    <div class="u-col">
                      <Empty icon="i-laptop" title={t("files.read.machineOffline", { who: machine() })} text={t("files.offline.root")} />
                      <Show when={nodes().some((n) => n.id !== at()?.id && online(n))}>
                        <div class="fx-acts">
                          <For each={nodes().filter((n) => n.id !== at()?.id && online(n))}>
                            {(n) => <Btn onClick={() => choose(str(n.id))}>{t("filesScreen.openMachine", { name: str(n.name) })}</Btn>}
                          </For>
                        </div>
                      </Show>
                    </div>
                  }
                >
                  <div class={{ "fx-split": true, on: !phone() && !!fileAt() }}>
                    <Show when={!whole()}>{folderList()}</Show>
                    <Show when={!phone() && fileAt() && shown()}>
                      <div class="fx-read">
                        <Show when={shown()} keyed>
                          {(s) => reader(s, false)}
                        </Show>
                      </div>
                    </Show>
                  </div>
                </Show>
              </Show>
            </div>
          </section>
        </Match>
      </Switch>
      <Sheet open={where()} title={t("filesScreen.whereTitle")} onClose={() => setWhere(false)} class="fx-where-sheet">
        <MidPath path={here()} class="fx-mono fx-full" />
        <List label={t("filesScreen.foldersAboveThisOne")}>
          <For each={chain()}>
            {(c, i) => (
              <li>
                <Row
                  icon={c.icon}
                  name={c.name}
                  trail={i() === 0 ? <Ic i="i-check" class="u-ic" /> : undefined}
                  current={i() === 0 ? "true" : undefined}
                  onClick={() => {
                    setWhere(false);
                    if (i()) open(nodeId(), c.path);
                  }}
                />
              </li>
            )}
          </For>
        </List>
        <List label={t("filesScreen.more")}>
          <li>
            <Row
              icon="i-layers"
              name={t("filesScreen.allLocations")}
              onClick={() => {
                setWhere(false);
                toRoot();
              }}
            />
          </li>
          <li>
            <Row
              icon="i-copy"
              name={t("filesScreen.copyPath")}
              onClick={() => {
                setWhere(false);
                void copyPath(here());
              }}
            />
          </li>
        </List>
      </Sheet>
    </div>
  );
}
