// The Files screen's pure parts, read with no page: paths and their crumbs, a folder's rows sorted and filtered, which
// node to browse, and whether a node is online. `Files.tsx` draws them; the unit tests read them here.

import { placeSays } from "../kit/permission";
import "../i18n/catalogs/en/files";
import { localeNow } from "../i18n/current";
import { dayWords, timeWords } from "../i18n/timeWords";
import { t as tr } from "../i18n/t";
import { HOME, parentOf, plainPath } from "./paths";

export { HOME, isKnownFile, markFile, parentOf, plainPath } from "./paths";

export { nodeOnline } from "./online";

/** One row of a folder as the node read it (`FolderEntry`). */
export interface Entry {
  name: string;
  kind: string;
  size?: number | null;
  modified?: number | null;
  hidden?: boolean | null;
}

export type SortKey = "name" | "size" | "modified";
export interface Sort {
  key: SortKey;
  dir: "asc" | "desc";
}

const SEP = /[\\/]/;
const isWindows = (path: string) => /^[A-Za-z]:([\\/]|$)/.test(path);

/** A path's last name; the root is itself. */
export function baseName(path: string): string {
  const p = plainPath(path).replace(/[\\/]+$/, "");
  if (!p) return "/";
  if (/^[A-Za-z]:$/.test(p)) return `${p}\\`;
  return p.split(SEP).pop() || p;
}

/** A name in a folder. */
export function joinPath(folder: string, name: string): string {
  folder = plainPath(folder);
  if (folder === "/" || /^[A-Za-z]:[\\/]?$/.test(folder)) return `${folder.replace(/[\\/]?$/, isWindows(folder) ? "\\" : "/")}${name}`;
  const sep = isWindows(folder) ? "\\" : "/";
  return `${folder.replace(/[\\/]+$/, "")}${sep}${name}`;
}

/** The crumbs of a path, root first: each a name and the path it opens. */
export function crumbs(path: string): Array<{ name: string; path: string }> {
  const p = plainPath(path.trim());
  if (!p) return [];
  const out: Array<{ name: string; path: string }> = [];
  let rest: string[];
  let at: string;
  if (p === HOME || p.startsWith("~/")) {
    out.push({ name: HOME, path: HOME });
    at = HOME;
    rest = p.slice(1).split("/").filter(Boolean);
  } else if (isWindows(p)) {
    at = `${p.slice(0, 2)}\\`;
    out.push({ name: at, path: at });
    rest = p.slice(2).split(SEP).filter(Boolean);
  } else if (p.startsWith("/")) {
    at = "/";
    out.push({ name: "/", path: "/" });
    rest = p.split("/").filter(Boolean);
  } else {
    at = "";
    rest = p.split(SEP).filter(Boolean);
  }
  for (const name of rest) {
    at = at ? joinPath(at, name) : name;
    out.push({ name, path: at });
  }
  return out;
}

/** Words typed in the path bar that name a place on the node rather than filter the folder. */
export function isPath(text: string): boolean {
  return /^([~/\\]|[A-Za-z]:([\\/]|$))/.test(text.trim());
}

/** A dotfile, or one the node marked hidden. */
export function isHidden(e: Entry): boolean {
  return e.hidden === true || e.name.startsWith(".");
}

const isFolder = (e: Entry) => e.kind === "folder";
const collator = new Intl.Collator("en", { numeric: true, sensitivity: "base" });

/** Folders first, then files, each by the sort asked for; ties by name. */
export function sortEntries<T extends Entry>(entries: readonly T[], sort: Sort): T[] {
  const sign = sort.dir === "asc" ? 1 : -1;
  const byName = (a: T, b: T) => collator.compare(a.name, b.name);
  return [...entries].sort((a, b) => {
    if (isFolder(a) !== isFolder(b)) return isFolder(a) ? -1 : 1;
    let d = 0;
    if (sort.key === "size") d = (Number(a.size) || 0) - (Number(b.size) || 0);
    else if (sort.key === "modified") d = (Number(a.modified) || 0) - (Number(b.modified) || 0);
    else d = byName(a, b);
    return d !== 0 ? d * sign : byName(a, b);
  });
}

/** What the folder shows: hidden entries only when asked, and only names holding the filter's words. */
export function visibleEntries<T extends Entry>(entries: readonly T[], opts: { query?: string; hidden?: boolean }): T[] {
  const q = (opts.query ?? "").trim().toLowerCase();
  return entries.filter((e) => (opts.hidden || !isHidden(e)) && (!q || e.name.toLowerCase().includes(q)));
}

/** A header's next sort: the same column turns around; another starts ascending (by name) or newest and largest first. */
export function nextSort(now: Sort, key: SortKey): Sort {
  if (now.key === key) return { key, dir: now.dir === "asc" ? "desc" : "asc" };
  return { key, dir: key === "name" ? "asc" : "desc" };
}

/**
 * Whether a folder is read, given what the screen holds (`was`) and the machine and folder asked for now: `read` it
 * afresh (another machine or folder, or nothing yet), `refresh` it with its rows kept on screen (they were listed
 * before the machine went away for a moment), or `keep` what is there (already listed, already being read, or the
 * address caught up with where the node resolved it: `~` to its home). A health beat that redraws the machine's row
 * asks for the same machine and folder, so it never reads them again.
 */
export function folderRead(
  was: { node: string; asked: string; path: string; loading: boolean; stale?: boolean; error?: string } | null | undefined,
  node: string,
  path: string,
): "read" | "refresh" | "keep" {
  if (!was || was.node !== node || (was.asked !== path && was.path !== path)) return "read";
  if (was.stale) return "refresh";
  // A read that failed for a moment (the line down, the machine away or slow to answer) is asked again; one the folder
  // itself refused (no permission, not there, not a folder) is kept.
  if (!was.loading && was.error && transientError(was.error)) return "read";
  return "keep";
}

/** A reason a read failed that says nothing of the folder: this device's line, or the machine, was away for a moment. */
export function transientError(reason: string): boolean {
  const r = reason.trim();
  return (
    /^offline$|^the line dropped$|^no machine is connected$/i.test(r) ||
    / is (away|offline)$/i.test(r) ||
    /^the machine (went away|did not answer)$/i.test(r) ||
    // Looked for on every machine, one of which did not answer in time: it may be there once that one answers.
    / is on none of the connected machines \([^()]*(?:did not answer|timed out)[^()]*\)$/i.test(r) ||
    timedOut(reasonTail(r))
  );
}

/**
 * Whether a reason's tail (`reasonTail`) says the read timed out or went unanswered (`#24949` R1): the words end it
 * ("Operation timed out (os error 60)", "the reader's files.read timed out after 30s", "Studio: did not answer"), and no
 * path is in it. A path that holds the words, with a reason after it, says nothing of time: "/Users/me/timeouts/.env
 * holds secrets, which are never read" (the hub's refusal, its prefix cut) or "/Users/me/did not answer.docx is no longer
 * kept" (no colon at all) is never read again every `REREAD_MS`.
 */
function timedOut(tail: string): boolean {
  if (/(?:^|\s)(?:\/|~\/|[a-z]:[\\/]|\\\\)/i.test(tail)) return false;
  return /(?:^|\s)(?:timed out|timeout|did not answer)(?: (?:after|within) \d+(?:\.\d+)? ?(?:ms|s|secs?|seconds?))?(?: \(os error \d+\))?\.?$/i.test(tail);
}

/**
 * What a listing becomes when its machine goes away: rows listed (or still on screen while they are read again) stay,
 * marked to be read again once the machine is back; nothing else is kept.
 */
export function offlineListing<T extends { node: string; loading: boolean; error?: string; entries: readonly unknown[]; stale?: boolean }>(was: T | null | undefined, node: string): T | null {
  if (!was || !node || was.node !== node || was.error) return null;
  if (was.loading && was.entries.length === 0) return null;
  return { ...was, loading: false, stale: true };
}

/** The node to browse: the one asked for, else the last chosen while it is online, else the first online, else the first. */
export function pickNode<T extends { id?: unknown }>(nodes: readonly T[], online: (n: T) => boolean, asked?: string | null, last?: string | null): T | undefined {
  const by = (id: string | null | undefined) => (id ? nodes.find((n) => n.id === id) : undefined);
  return by(asked) ?? (by(last) && online(by(last)!) ? by(last) : undefined) ?? nodes.find(online) ?? nodes[0];
}

/** A file's icon in the sprite, by its kind and name. */
export function iconOf(e: Entry): string {
  if (isFolder(e)) return "i-folder";
  const x = e.name.includes(".") ? e.name.split(".").pop()!.toLowerCase() : "";
  if (["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "heic", "heif", "tif", "tiff", "bmp", "ico"].includes(x)) return "i-image";
  if (["mp4", "m4v", "webm", "mov", "mkv", "avi", "mp3", "wav", "m4a", "flac", "ogg"].includes(x)) return "i-play";
  if (["csv", "tsv", "xls", "xlsx", "numbers", "parquet"].includes(x)) return "i-tbl";
  if (["zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar", "dmg", "iso", "pkg"].includes(x)) return "i-box";
  if (["sh", "zsh", "bash", "fish", "command"].includes(x)) return "i-term";
  if (
    ["ts", "tsx", "js", "jsx", "mjs", "cjs", "rs", "go", "py", "rb", "java", "kt", "swift", "c", "h", "cc", "cpp", "hpp", "cs", "php", "lua", "sql", "css", "scss", "html", "htm", "vue", "svelte", "json", "yaml", "yml", "toml", "xml", "lock"].includes(x)
  )
    return "i-code";
  return "i-doc";
}

/**
 * What a reason says after the path it names: a node's own failure is `"{path}: {why}"` (or `"{path} is not a …"`), so the
 * member's path ("offline-docs", "take-away", "binary-tree") is never read as the reason.
 */
function reasonTail(reason: string): string {
  const not = reason.search(/ is not an? /);
  if (not >= 0) return reason.slice(not + 1);
  const colon = reason.lastIndexOf(": ");
  return colon >= 0 ? reason.slice(colon + 2) : reason;
}

/** Why a read failed, as the app tells one from another: what is said of it (`readError`) is never compared. */
export type ReadFault = "offline" | "dropped" | "nowhere" | "unpaired" | "away" | "elsewhere" | "large" | "gone" | "unshown" | "refused" | "notFolder" | "notFile" | "unknown";

/**
 * A node's or the hub's reason a read failed, by kind. The hub's whole sentences are matched whole; a node's by what
 * follows its path. `large`: the file's size alone (an older hub's most, the most an app saves in pieces). The app itself
 * shows a file of any size, so this is never said of one it could read.
 */
export function readFault(reason: string): ReadFault {
  const r = reason.trim();
  // This device's own line to the hub (`engine.ts`), not the machine's.
  if (/^offline$/i.test(r)) return "offline";
  if (/^the line dropped$/i.test(r)) return "dropped";
  // Looked for on every connected machine and found on none (one of them may not have answered): not one machine's.
  if (/ is on none of the connected machines( \(.*\))?$/i.test(r)) return "nowhere";
  if (/^that machine isn't paired any more$|^no machine is paired as /i.test(r)) return "unpaired";
  if (/ is (away|offline)$/i.test(r) || /^the machine (went away|did not answer)$/i.test(r) || /^no machine is connected$/i.test(r)) return "away";
  // A file the hub keeps (`attachment.file`): its own sentences.
  if (/that file is kept on another machine$/i.test(r)) return "elsewhere";
  // Past a most of the hub's or a machine's: an older hub reads a kept file only whole. The hub's own sentence goes on
  // after a colon ("that file is over 25 MiB: read it in pieces, with `offset` and `length`"), so it is matched first.
  if (/^that file is over \d+(?:\.\d+)? ?[kmg]i?b(?=:|$)/i.test(r)) return "large";
  if (/\bis over \d+(?:\.\d+)? ?[kmg]i?b\b/i.test(reasonTail(r))) return "large";
  if (/no file is kept under that id$/i.test(r)) return "gone";
  const said = reasonTail(r).toLowerCase();
  if (/too large/.test(said)) return "large";
  if (/^can't show|^no preview/.test(said)) return "unshown";
  if (/no such file|not found|does not exist|enoent/.test(said)) return "gone";
  if (/permission denied|operation not permitted|not allowed|eacces|eperm/.test(said)) return "refused";
  if (/^is not a (folder|directory)|not a directory|enotdir/.test(said)) return "notFolder";
  if (/^is not a file|is a directory|eisdir/.test(said)) return "notFile";
  return "unknown";
}

const FAULT_WORDS = {
  offline: "files.read.offline",
  dropped: "files.read.dropped",
  nowhere: "files.read.nowhere",
  unpaired: "files.read.unpaired",
  elsewhere: "files.read.elsewhere",
  large: "files.read.large",
  gone: "files.read.gone",
  unshown: "files.read.unshown",
  refused: "files.read.refused",
  notFolder: "files.read.notFolder",
  notFile: "files.read.notFile",
  unknown: "files.read.unknown",
} as const;

/** The machine a sentence names, or "The machine" where its name is not known. */
const machineSaid = (name: string | null | undefined): string => (name ?? "").trim() || tr("files.read.theMachine");

/** Why a read failed in the app's words: never the backend's own sentence on screen. `node`: the machine's name, when known. */
export function readError(reason: string, node?: string | null): string {
  const fault = readFault(reason);
  return fault === "away" ? tr("files.read.machineOffline", { who: machineSaid(node) }) : tr(FAULT_WORDS[fault]);
}

/**
 * Why a reader shows no file (DELIVERABLES_UNIFIED_SPEC 13), in the app's words: a file that is gone is "File not
 * found"; a machine away, this device offline, a line that dropped, a read refused or any other failure each says so,
 * and can be tried again. `machine`: the file's machine's name, when known. `file`: what it is, which is all there is to
 * say of one its hub refuses for its size alone.
 */
export function readerTrouble(reason: string, machine?: string | null, file?: { name?: string | null; kind?: string | null } | null): { title: string; text: string; gone: boolean } {
  const fault = readFault(reason);
  const title = readError(reason, machine);
  if (fault === "gone") return { title: tr("files.read.fileGone"), text: tr("files.read.fileGoneText"), gone: true };
  if (fault === "offline" || fault === "dropped") return { title, text: tr("files.read.checkConnection"), gone: false };
  if (fault === "away") return { title, text: tr("files.read.machineOfflineText"), gone: false };
  if (fault === "refused") return { title, text: tr("files.read.refusedText", { machine: machineSaid(machine) }), gone: false };
  // Nothing is wrong with the file: its name, with its kind, its size and Download under it (`ReaderTrouble`).
  if (fault === "large") return { title: file?.name || file?.kind || tr("files.read.file"), text: "", gone: false };
  if (fault === "unknown") return { title: tr("files.read.notLoaded"), text: tr("files.read.checkConnection"), gone: false };
  return { title, text: "", gone: false };
}

/**
 * Whether a reason is a file's size alone (`readFault`'s `large`): read again it is as large, so its trouble offers
 * Download and never Try again. The one rule for it (`hubBridge.ts` `loadReason` too).
 */
export const tooLargeHere = (reason: string): boolean => readFault(reason) === "large";

/** A reason that says the path is no folder: a link that names a file is then opened as one. */
export function notAFolder(reason: string): boolean {
  return /is not a (folder|directory)|not a directory|enotdir/i.test(reasonTail(reason.trim()));
}

// ------------------------------------------------------------------ the Files contract (8.1): volumes, find, recent

/** How a volume, or a path on one, can be read (`VolumeStatus`). A value from a newer node is kept as it came. */
export type VolumeStatus = "ready" | "needs_permission" | "unreadable" | "unmounted" | (string & {});
export type VolumeKind = "home" | "internal" | "network" | "removable" | "external" | (string & {});
export type PermissionKind = "macos_removable_volumes" | "macos_full_disk_access" | "macos_files_and_folders" | "os_denied" | "tccd_interrupted" | (string & {});
export type VolumeIndex = "off" | "building" | "partial" | "ready" | (string & {});

/** One location on a machine: Home, the startup disk, a mounted drive (`Volume`). */
export interface Volume {
  id: string;
  name: string;
  path: string;
  kind: VolumeKind;
  status: VolumeStatus;
  permission_kind?: PermissionKind | null;
  permission_subject?: string | null;
  hint?: string | null;
  total_bytes?: number | null;
  available_bytes?: number | null;
  index?: VolumeIndex | null;
  denied?: Array<{ path: string; permission_kind: PermissionKind }> | null;
}

/** `files.volumes`. `fallback`: made by the client from a folder read of `~`, on a hub or machine without the read. */
export interface VolumesAnswer {
  node: string;
  os: string;
  home: string;
  volumes: Volume[];
  volumes_rev: number;
  refreshed_at?: number | null;
  can_reveal?: boolean;
  fallback?: boolean;
}

export type HitKind = "file" | "folder" | (string & {});
export type JumpStatus = "found" | "not_found" | "unmounted" | "needs_permission" | "unreadable" | (string & {});

/** The path a query names, and whether it is there (`PathJump`). */
export interface PathJump {
  path: string;
  status: JumpStatus;
  kind?: HitKind | null;
  permission_kind?: PermissionKind | null;
  permission_subject?: string | null;
  hint?: string | null;
}

/** One Go to file result (`FindHit`). */
export interface FindHit {
  path: string;
  name: string;
  parent: string;
  kind: HitKind;
  volume_id: string | null;
  thread_id: string | null;
  size: number;
  modified: number | null;
  score: number;
  name_matches: number[];
  path_matches: number[];
  via: "index" | "path" | (string & {});
}

/** `files.find`. `fallback`: the typed path tried with a folder read, then a file read, on a hub without the read. */
export interface FindAnswer {
  query: string;
  hits: FindHit[];
  total_matched: number;
  path_jump: PathJump | null;
  volumes_indexed: string[];
  fallback?: boolean;
}

export interface RecentFile {
  path: string;
  name: string;
  parent: string;
  kind: HitKind;
  volume_id: string | null;
  thread_id: string | null;
  size: number;
  modified: number | null;
}
export interface RecentEntry {
  name: string;
  path: string;
  kind: HitKind;
  size: number;
  modified: number | null;
  hidden: boolean;
}
export interface RecentThread {
  thread_id: string;
  thread_title: string | null;
  thread_role: string | null;
  project_id: string | null;
  project_name: string | null;
  folder: string;
  last_at: number | null;
  newest_at: number | null;
  total_entries: number;
  has_more: boolean;
  entries: RecentEntry[];
}
export interface RecentAnswer {
  node: string;
  threads: RecentThread[];
  files: RecentFile[];
}

/** Why a folder or file read failed, as the node says it, flattened beside `error` (`ReadFailure`). */
export interface ReadFailure {
  status?: VolumeStatus | null;
  permission_kind?: PermissionKind | null;
  permission_subject?: string | null;
  volume_id?: string | null;
  hint?: string | null;
}

/** How often Files and Go to file ask for the volumes, how long "Checking" waits, and Go to file's pause after a key. */
export const VOLUMES_POLL_MS = 3_000;
export const CHECK_AGAIN_MS = 15_000;
export const FIND_DEBOUNCE_MS = 120;
/** The longest query the field takes, and what Go to file and the root show. */
export const FIND_QUERY_MOST = 512;
export const FIND_LIMIT = 50;
export const RECENT_LIMIT = 30;
export const ROOT_RECENT = 6;
export const GOTO_RECENT = 12;

const winPath = (p: string) => /^[A-Za-z]:[\\/]/.test(p) || /^\\\\/.test(p);

/**
 * Whether Go to file's query is a path, as the node reads one: it starts with `/`, is `~`, starts with `~/` or `~\`,
 * or starts with a drive letter, a colon and a separator. Anything else is a name to look for.
 */
export function isJumpQuery(query: string): boolean {
  const q = query.trim();
  return q.startsWith("/") || q === "~" || q.startsWith("~/") || q.startsWith("~\\") || /^[A-Za-z]:[\\/]/.test(q);
}

/** A path with a leading `~` made the home folder, as the node makes `PathJump.path`. */
export function expandHome(path: string, home: string): string {
  const p = path.trim();
  if (!home || !(p === "~" || p.startsWith("~/") || p.startsWith("~\\"))) return p;
  if (p === "~") return home;
  const sep = winPath(home) ? "\\" : "/";
  return `${home.replace(/[\\/]+$/, "")}${sep}${p.slice(2)}`;
}

/** Whether `path` is `mount` or under it; Windows paths compare without case and with either separator. */
export function isUnder(path: string, mount: string): boolean {
  if (!mount || !path) return false;
  const win = winPath(mount) || winPath(path);
  const norm = (s: string) => {
    let t = plainPath(s.trim());
    if (win) t = t.replace(/\//g, "\\").toLowerCase();
    return t.replace(/[\\/]+$/, "");
  };
  const p = norm(path);
  const m = norm(mount);
  // The root (`/`) is empty once its separator is cut: every absolute path is under it.
  if (!m) return !win && (p === "" || p.startsWith("/"));
  return p === m || p.startsWith(`${m}${win ? "\\" : "/"}`);
}

/** The location a path is on: the volume whose mount path is the longest start of the path, or none. */
export function volumeAt<T extends { path: string }>(path: string, volumes: readonly T[] | null | undefined): T | undefined {
  let best: T | undefined;
  for (const v of volumes ?? []) if (isUnder(path, v.path) && (!best || plainPath(v.path).length > plainPath(best.path).length)) best = v;
  return best;
}

/** A drive's name from its mount path alone, when no list names it: the last part, or the drive letter. */
export function mountName(path: string): string {
  const p = plainPath(path).replace(/[\\/]+$/, "");
  if (/^[A-Za-z]:$/.test(p)) return p.toUpperCase();
  return p.split(SEP).filter(Boolean).pop() || tr("files.place.thisDrive");
}

/**
 * A volume's name when a read names it only by id and path (a drive that is gone): the kept list's name by id, else
 * by its mount path, else the name the mount path gives.
 */
export function volumeName(kept: readonly Volume[] | null | undefined, id: string | null | undefined, path?: string | null): string {
  const list = kept ?? [];
  const byId = id ? list.find((v) => v.id === id) : undefined;
  if (byId) return byId.name;
  if (path) {
    const at = volumeAt(path, list);
    if (at && at.kind !== "home" && at.kind !== "internal") return at.name;
  }
  return path ? mountName(volumeMountOf(path)) : tr("files.place.thisDrive");
}

/** The mount folder a path names on the common layouts (`/Volumes/X`, `/media/u/X`, `/run/media/u/X`, `/mnt/X`, `D:\`). */
function volumeMountOf(path: string): string {
  const p = plainPath(path);
  const m = /^(\/Volumes\/[^/]+|\/run\/media\/[^/]+\/[^/]+|\/media\/[^/]+\/[^/]+|\/mnt\/[^/]+|[A-Za-z]:)/.exec(p);
  return m ? m[1]! : p;
}

/**
 * What changed between two volume lists, matched by `id` and then by `path`: a new entry connected, a missing one
 * disconnected, and a path that stays under another id is neither. Called when `volumes_rev` differs from the last
 * one (not only when it is larger: it starts again at 1 when the node restarts).
 */
export function diffVolumes(before: readonly Volume[] | null | undefined, after: readonly Volume[]): { connected: Volume[]; disconnected: Volume[] } {
  const was = before ?? [];
  const same = (a: Volume, b: Volume) => a.id === b.id || plainPath(a.path) === plainPath(b.path);
  return {
    connected: after.filter((v) => !was.some((w) => same(v, w))),
    disconnected: was.filter((w) => !after.some((v) => same(v, w))),
  };
}

/** Whether a volumes answer starts the diff: its `volumes_rev` is another one than the last (a smaller one too). */
export const volumesMoved = (last: number | null | undefined, now: number) => last == null || last !== now;

/** A size in words for a location's second line: 1 KB is 1000 bytes, as the systems' own disk tools say. */
export function bytesWords(n: number): string {
  const units = ["bytes", "KB", "MB", "GB", "TB", "PB"];
  let v = Math.max(0, n);
  let u = 0;
  while (v >= 1000 && u < units.length - 1) {
    v /= 1000;
    u++;
  }
  if (u === 0) return v === 1 ? tr("files.size.byte") : tr("files.size.bytes", { n: String(Math.round(v)) });
  let shown = v >= 100 ? Math.round(v) : Number(v.toFixed(1));
  // 999,999 bytes rounds to 1000 KB: said as the next unit up.
  if (shown >= 1000 && u < units.length - 1) {
    u++;
    shown = Number((v / 1000).toFixed(1));
  }
  return `${shown} ${units[u]}`;
}

/** A location's kind in words (its row's second line), by the machine's system. */
export function kindWords(kind: VolumeKind, os: string): string {
  if (kind === "internal") return os === "windows" ? tr("files.place.systemDrive") : os === "linux" ? tr("files.place.systemDisk") : tr("files.place.macDisk");
  if (kind === "removable") return tr("files.place.usb");
  if (kind === "network") return tr("files.place.network");
  if (kind === "home") return tr("files.place.home");
  return tr("files.place.external");
}

/** A location row's second line: Home's path, else `{kind}, {free} free of {total}`, the sizes left out when not sent. */
export function locationLine(v: Volume, os: string): string {
  if (v.kind === "home") return plainPath(v.path);
  const kind = kindWords(v.kind, os);
  const free = v.available_bytes;
  const total = v.total_bytes;
  return typeof free === "number" && typeof total === "number" ? tr("files.place.free", { kind, free: bytesWords(free), total: bytesWords(total) }) : kind;
}

/** What the app shows of a location or a path that is not ready. `fault`: the state word in the fault colour. */
export interface Trouble {
  status: "needs_permission" | "unreadable" | "unmounted";
  /** The state word: "Needs access", "Can't be read", "Not connected". */
  word: string;
  /** The block's title. */
  title: string;
  sentence: string;
  /** The steps under "How to allow it": empty where there are none. */
  steps: string[];
  fault: boolean;
  icon: "i-lock" | "i-plug" | "i-warn";
}

/** Names as a sentence lists them: "Desktop, Documents and Downloads". */
export function andList(names: readonly string[]): string {
  return names.length < 2 ? (names[0] ?? "") : tr("files.list.and", { names: names.slice(0, -1).join(tr("files.list.comma")), last: names[names.length - 1]! });
}

/**
 * What a location, or a path on one, that is not ready says, in the app's own words: chosen by its status, its
 * permission kind and the machine's system, never the node's `hint`, which is the fallback for a status this client
 * does not know. `null` for one that is ready. `folders`: the guarded folders of a Home that reads (`denied`).
 */
export function troubleOf(
  t: { status?: VolumeStatus | null; permission_kind?: PermissionKind | null; permission_subject?: string | null; hint?: string | null; kind?: VolumeKind | null },
  ctx: { name: string; machine: string; os: string; macos?: string; path?: string; folders?: readonly string[] },
): Trouble | null {
  const status = t.status ?? "ready";
  const { name, machine, os, macos } = ctx;
  if (status === "ready" || !status) return null;
  // The sentence and the steps are the shared permission row's (`kit/permission.ts`, ruling 17), so a drive reads the
  // same in its Locations row, in its folder's block, in Go to file and under Settings' File access.
  const place = {
    name,
    status,
    kind: t.kind ?? undefined,
    path: ctx.path ? plainPath(ctx.path) : undefined,
    permission_kind: t.permission_kind ?? null,
    permission_subject: t.permission_subject ?? null,
    hint: t.hint ?? null,
    denied: ctx.folders?.length ? ctx.folders.map((p) => ({ path: p })) : null,
  };
  const says = withHint(placeSays(place, { name: machine, os, macos }), t);
  if (status === "unmounted") return { status: "unmounted", word: tr("files.place.unmounted"), title: tr("files.place.unmountedTitle", { name }), sentence: says.text, steps: [], fault: false, icon: "i-plug" };
  if (status === "unreadable") return { status: "unreadable", word: tr("files.place.unreadable"), title: tr("files.place.unreadableTitle", { name }), sentence: says.text, steps: [], fault: true, icon: "i-warn" };
  if (status === "needs_permission") {
    const some = (ctx.folders?.length ?? 0) > 0 && t.kind === "home";
    return { status: "needs_permission", word: tr("files.place.locked"), title: some ? tr("files.place.someLocked", { name }) : tr("files.place.lockedTitle", { name }), sentence: says.text, steps: says.steps, fault: false, icon: "i-lock" };
  }
  // A status from a newer node: its hint, cleaned, else a plain sentence.
  return { status: "unreadable", word: tr("files.place.unreadable"), title: tr("files.place.unreadableTitle", { name }), sentence: cleanHint(t.hint) || tr("files.place.unreadableText", { name }), steps: [], fault: true, icon: "i-warn" };
}

/** The permission kinds this client has words for (8.1, `PermissionKind`). */
const KNOWN_KINDS = new Set(["macos_removable_volumes", "macos_full_disk_access", "macos_files_and_folders", "os_denied", "tccd_interrupted"]);

/**
 * The shared row's words, with the node's `hint` as the sentence for a permission kind this client does not know yet
 * (8.1: the hint is "the fallback sentence only"). One rule for every Files surface: the Locations row (`driveSays`),
 * a folder's block and Go to file's trouble row (`troubleOf`).
 */
function withHint<T extends { text: string; steps: string[] }>(says: T, t: { status?: string | null; permission_kind?: string | null; hint?: string | null }): T {
  const hint = cleanHint(t.hint);
  if (t.status === "needs_permission" && t.permission_kind && !KNOWN_KINDS.has(t.permission_kind) && hint) return { ...says, text: hint, steps: [] };
  return says;
}

/** What a drive's row in Locations says: the shared permission row's words for it, as `troubleOf` says them. */
export function driveSays(v: Volume, machine: { name: string; os: string; macos?: string }, busy = false) {
  return withHint(placeSays(placeOfVolume(v, busy), machine), v);
}

/**
 * The folder macOS guards that a path lies in (`macos_files_and_folders`): one of Home's `denied` folders that holds it,
 * else the first folder under Home on its way, else none. Its name is what the member turns on, never "Home" (which
 * opens) nor the file's own name.
 */
export function guardedFolder(path: string, volumes: readonly Volume[] | null | undefined): string | null {
  const home = (volumes ?? []).find((v) => v.kind === "home");
  if (!home) return null;
  const denied = (home.denied ?? []).find((d) => isUnder(path, d.path));
  if (denied) return plainPath(denied.path);
  const root = plainPath(home.path).replace(/[\\/]+$/, "");
  const p = plainPath(path);
  if (!isUnder(p, root) || p.replace(/[\\/]+$/, "") === root) return null;
  const first = p.slice(root.length).split(/[\\/]/).filter(Boolean)[0];
  return first ? joinPath(root, first) : null;
}

/** The node's hint, only as a fallback: its arrows and "retry" in the app's words, one sentence ending in a full stop. */
export function cleanHint(hint: string | null | undefined): string {
  const h = (hint ?? "").replace(/\s*(?:→|->|>)\s*/g, ", then ").replace(/\bretry\b/gi, "check again").replace(/\s*[\u2014\u2013\u00b7]\s*/g, ", ").replace(/\s+/g, " ").trim();
  if (!h) return "";
  const first = h[0]!.toUpperCase() + h.slice(1);
  return /[.!?]$/.test(first) ? first : `${first}.`;
}

/**
 * What a folder or file read that failed shows. The node's `status` is read first (`ReadFailure`); a drive that is
 * gone is named from the last volumes list kept for the machine (`kept`), and says "was disconnected" when it was in
 * that list a moment ago (`wasListed`). Without a status (an older node, or a file that is simply not there) the
 * shipped words of `readError` stand.
 */
export function failureOf(
  failure: ReadFailure | null | undefined,
  error: string,
  ctx: { machine: string; os: string; macos?: string; path: string; kept?: readonly Volume[] | null; wasListed?: boolean },
): { trouble: Trouble | null; text: string } {
  const status = failure?.status;
  if (status && status !== "ready") {
    const kept = ctx.kept ?? [];
    const vol = (failure?.volume_id ? kept.find((v) => v.id === failure.volume_id) : undefined) ?? volumeAt(ctx.path, kept);
    const name = status === "unmounted" ? volumeName(kept, failure?.volume_id, ctx.path) : (vol?.name ?? baseName(ctx.path));
    if (status === "unmounted" && ctx.wasListed) {
      const gone: Trouble = { status: "unmounted", word: tr("files.place.unmounted"), title: tr("files.place.gone", { name }), sentence: tr("files.place.plugIn", { machine: ctx.machine }), steps: [], fault: false, icon: "i-plug" };
      return { trouble: gone, text: gone.title };
    }
    // A folder macOS guards inside Home: named as itself, the one the member turns on.
    const guarded = status === "needs_permission" && failure?.permission_kind === "macos_files_and_folders" ? guardedFolder(ctx.path, kept) : null;
    const trouble = guarded
      ? troubleOf({ ...failure, kind: null }, { name: baseName(guarded), machine: ctx.machine, os: ctx.os, macos: ctx.macos, path: guarded })
      : troubleOf({ ...failure, kind: vol?.kind ?? null }, { name, machine: ctx.machine, os: ctx.os, macos: ctx.macos, path: ctx.path });
    if (trouble) return { trouble, text: trouble.title };
  }
  return { trouble: null, text: readError(error, ctx.machine) };
}

/** Where a failed read of the three is shown: Files' root and Locations, Go to file, or the root's "Recent". */
export type FilesSurface = "root" | "goto" | "recent";

/**
 * A refusal of `files.volumes`, `files.find` or `files.recent`, in the app's words. Never the hub's or the node's
 * text on screen.
 * - `offline`: the machine, or this device, is away. What was read stays readable.
 * - `older_hub`: a hub without the reads. Files shows Home alone, no "Recent", and Go to file opens a typed path.
 * - `older_machine`: a machine from before the reads, as the hub's gate says: the same fallback, said once, and never
 *   asked again on a timer. A machine that only did not answer in time is not one: it gets the failure line.
 * - `failed`: the failure line with "Try again", and a console line (`log`): every refusal answered so is logged.
 */
export interface FilesTrouble {
  kind: "offline" | "older_hub" | "older_machine" | "failed";
  /** The title or the one line: "Mac mini is offline". Empty for an older hub, which falls back without a word. */
  title: string;
  /** The second sentence, where there is one. */
  sentence: string;
  /** Whether the screen offers "Try again". */
  retry: boolean;
  /** Whether the screen falls back to Home alone and a typed path. */
  fallback: boolean;
  log: boolean;
}

/** The failure line of each surface (ruling 30), with "Try again". */
const FAILED: Record<FilesSurface, string> = {
  get root() { return tr("files.failed.root"); },
  get goto() { return tr("files.failed.goTo"); },
  get recent() { return tr("files.failed.recent"); },
};

/** A machine from before the three reads: the same fallback, said once, and not asked again on a timer. */
export function olderMachineTrouble(machine: string | null | undefined, where: FilesSurface): FilesTrouble {
  const who = machineSaid(machine);
  return {
    kind: "older_machine",
    title: tr("files.older.title", { who }),
    sentence: where === "goto" ? tr("files.older.goTo", { who }) : tr("files.older.root", { who }),
    retry: false,
    fallback: true,
    log: false,
  };
}

export function filesTrouble(reason: string, machine: string | null | undefined, where: FilesSurface): FilesTrouble {
  const r = String(reason ?? "").trim();
  const who = machineSaid(machine);
  // Every refusal answered with the failure line is logged (8, the rules for all three contracts).
  const failed = (): FilesTrouble => ({ kind: "failed", title: FAILED[where], sentence: "", retry: true, fallback: false, log: true });
  // A hub without the contract answers that the read is not one of its reads.
  if (/^`files\.(volumes|find|recent)` is not one of the reads$/i.test(r)) return { kind: "older_hub", title: "", sentence: "", retry: false, fallback: true, log: false };
  // A machine from before the reads: the hub's gate refuses it at once, and nothing is sent to it. Only that text
  // means an older machine: "the machine did not answer" is an up-to-date machine that was slow, and gets the failure
  // line with Try again below, with nothing remembered.
  if (/ runs a pill\.dev from before its volumes, Quick Go-To and recent files/i.test(r)) return olderMachineTrouble(machine, where);
  // This device's own line to the hub (`engine.ts`), not the machine's.
  if (/^offline$/i.test(r) || /^the line dropped$/i.test(r))
    return { kind: "offline", title: readError(r), sentence: tr("files.offline.device"), retry: false, fallback: false, log: false };
  if (/ is away$/i.test(r) || /^no machine is connected$/i.test(r) || /^the machine went away$/i.test(r) || / is offline$/i.test(r))
    return {
      kind: "offline",
      title: tr("files.read.machineOffline", { who }),
      sentence: where === "goto" ? tr("files.offline.goTo") : tr("files.offline.root"),
      retry: false,
      fallback: false,
      log: false,
    };
  // Everything else the three reads can say: a machine that did not answer in the hub's 20 seconds, a client bug (the
  // hub could not read what was sent), the machine unpaired since it was picked, a query past 512 characters, the
  // node's own failures (`the volumes could not be looked at: …`, `the search stopped: …`, `the look stopped: …`), an
  // answer of another shape, and the refusals Files never causes (a place, a root, the hub's own machine, who reads).
  return failed();
}

/** A request counter for a read with no cancel: every answer but the one to the latest request is dropped. */
export function latestOnly(): { next(): number; isLatest(n: number): boolean } {
  let n = 0;
  return { next: () => ++n, isLatest: (k: number) => k === n };
}

/**
 * The words for showing a file in its machine's file manager (Files Wave 3b): Finder on a Mac, Explorer on Windows,
 * the desktop's Files on Linux and anything not said. A Mac is matched first: "darwin" holds "win".
 */
export function revealLabel(os: string | null | undefined): string {
  const o = (os ?? "").trim().toLowerCase();
  return tr("files.reveal.show", { where: tr(/^(darwin|mac)/.test(o) ? FINDER : /^win/.test(o) ? EXPLORER : MANAGER) });
}
const FINDER = "files.reveal.finder";
const EXPLORER = "files.reveal.explorer";
const MANAGER = "files.reveal.manager";

/** The file manager a label of `revealLabel`'s names. */
export const revealWhere = (label: string): string => [FINDER, EXPLORER, MANAGER].map((key) => tr(key as typeof FINDER)).find((where) => label === tr("files.reveal.show", { where })) ?? label.replace(/^Show in /, "");

/**
 * Whether a file's machine is one of the workspace's paired machines (`nodes`: their rows; `loaded`: the list has come):
 * a thread's cloud sandbox's link (come and gone with its job, as the hub names the machine a piece was read on) is
 * none, so what works only on a paired machine (Open in Files, Expanded at its Files address, Pin to sidebar) is not
 * offered for a file there. Before the list has come every machine named is taken for one, so nothing flickers away.
 */
export function pairedMachine(node: string | null | undefined, nodes: ReadonlyArray<{ id?: unknown } | null | undefined>, loaded: boolean): boolean {
  if (!node) return false;
  return !loaded || nodes.some((n) => n?.id === node);
}

/**
 * Whether a file or folder can be shown in its machine's file manager (`files.reveal`): only on a machine that is
 * online and says `can_reveal` in `files.volumes` (one with a desktop; never a headless server or a cloud sandbox),
 * and only for a path on it, never a file the hub keeps (`att_…`), which lives in the hub's uploads, not a folder of
 * the member's.
 */
export function canReveal(o: { node: string | null | undefined; online: boolean; can_reveal?: boolean | null; path?: string | null }): boolean {
  if (!o.node || !o.online || o.can_reveal !== true) return false;
  const p = (o.path ?? "").trim();
  return !!p && !/^(kept:|att_[0-9A-HJKMNP-TV-Z]{26}(?:$|[/?#]))/.test(p);
}

/**
 * A row's own Show in… words, with its name in them ("Show report.pdf in Finder"), so a list of them reads apart.
 */
export function rowRevealLabel(label: string, name: string): string {
  return tr("files.reveal.showName", { name, where: revealWhere(label) });
}

/**
 * What a reveal says once it has answered: where it was shown, or why it was not, in the app's words (never the hub's
 * or the node's sentence). `label` is `revealLabel`'s; `reason` the refusal, or `null` once it was shown.
 */
export function revealSaid(label: string, machine: string | null | undefined, reason: string | null): string {
  const where = revealWhere(label);
  if (reason === null) return machine ? tr("files.reveal.shownOn", { where, machine }) : tr("files.reveal.shown", { where });
  return readFault(reason) === "unknown" ? tr("files.reveal.tryAgain", { where }) : tr("files.reveal.not", { why: readError(reason, machine), where });
}

/** The machine's system from a path, for a fallback list that the node did not describe. */
export function osOfPath(path: string): string {
  if (winPath(path)) return "windows";
  if (/^\/Users\//.test(path)) return "macos";
  return /^\/(home|root)\b/.test(path) ? "linux" : "";
}

/**
 * The locations on a hub or machine without `files.volumes`: Home alone, from a folder read of `~` (its resolved
 * path; `~` itself until the node says where it is). Never indexed, never polled for changes.
 */
export function homeOnly(node: string, home: string): VolumesAnswer {
  const path = plainPath(home || HOME);
  return {
    node,
    os: osOfPath(path),
    home: path,
    volumes: [{ id: "vol:home", name: tr("files.place.home"), path, kind: "home", status: "ready", index: "off" }],
    volumes_rev: 0,
    fallback: true,
  };
}

/**
 * Go to file on a hub without `files.find`: a typed path only, tried with a folder read and then a file read. The
 * answer has the shape of a path query with no index hits: the path itself as its one hit when it is there.
 */
export function typedJump(query: string, home: string, got: { folder?: { path?: string; error?: string | null; failure?: ReadFailure | null } | null; file?: { path?: string; size?: number; error?: string | null; failure?: ReadFailure | null } | null }): FindAnswer {
  const q = query.trim();
  const empty: FindAnswer = { query: q, hits: [], total_matched: 0, path_jump: null, volumes_indexed: [], fallback: true };
  if (!isJumpQuery(q)) return empty;
  const asked = expandHome(q, home);
  const hit = (path: string, kind: HitKind, size = 0): FindHit => ({ path, name: baseName(path), parent: parentOf(path) ?? "", kind, volume_id: null, thread_id: null, size, modified: null, score: 10_000, name_matches: [], path_matches: [], via: "path" });
  const folder = got.folder;
  if (folder && !folder.error) {
    const path = plainPath(folder.path || asked);
    return { ...empty, hits: [hit(path, "folder")], total_matched: 1, path_jump: { path, status: "found", kind: "folder" } };
  }
  const file = got.file;
  if (file && !file.error) {
    const path = plainPath(file.path || asked);
    return { ...empty, hits: [hit(path, "file", Number(file.size) || 0)], total_matched: 1, path_jump: { path, status: "found", kind: "file" } };
  }
  // Neither read: the node's status, where it gave one, else nothing at that path.
  const failure = file?.failure?.status ? file.failure : folder?.failure;
  const status = failure?.status && failure.status !== "ready" ? (failure.status as JumpStatus) : "not_found";
  return { ...empty, path_jump: { path: asked, status, ...(failure?.permission_kind ? { permission_kind: failure.permission_kind } : {}), ...(failure?.permission_subject ? { permission_subject: failure.permission_subject } : {}), ...(failure?.hint ? { hint: failure.hint } : {}) } };
}

/**
 * The folder a path query names, and its name, for the "In {folder}" heading: taken from `path_jump.path`, since a
 * query that ends in a separator answers a wrong first hit (8.1, the fault read from the code).
 */
export function jumpFolder(jump: PathJump | null | undefined): { path: string; name: string } | null {
  if (!jump?.path) return null;
  const trimmed = jump.path.length > 1 ? jump.path.replace(/[\\/]+$/, "") || jump.path : jump.path;
  const folder = /[\\/]$/.test(jump.path) || jump.kind === "folder" ? trimmed : (parentOf(trimmed) ?? trimmed);
  return { path: folder, name: baseName(folder) };
}

/** The root's "Recent": the six newest files. */
export function rootRecent(answer: RecentAnswer | null | undefined, most = ROOT_RECENT): RecentFile[] {
  return newestFirst((answer?.files ?? []).filter((f) => f.kind === "file")).slice(0, most);
}

/** A file in Go to file's empty field: from a location, or from a thread's own folder (its title stands as the place). */
export interface RecentRow {
  path: string;
  name: string;
  parent: string;
  size: number;
  modified: number | null;
  volume_id: string | null;
  thread: { id: string; title: string } | null;
}

/** Go to file's empty field: the twelve newest files of the locations and the threads' folders together, an undated one last. */
export function gotoRecent(answer: RecentAnswer | null | undefined, most = GOTO_RECENT): RecentRow[] {
  const rows: RecentRow[] = [];
  for (const f of answer?.files ?? []) if (f.kind === "file") rows.push({ path: f.path, name: f.name, parent: f.parent, size: f.size, modified: f.modified ?? null, volume_id: f.volume_id ?? null, thread: null });
  for (const t of answer?.threads ?? [])
    for (const e of t.entries ?? [])
      if (e.kind === "file") rows.push({ path: e.path, name: e.name, parent: parentOf(e.path) ?? t.folder, size: e.size, modified: e.modified ?? null, volume_id: null, thread: { id: t.thread_id, title: (t.thread_title ?? "").trim() || tr("files.recent.thread") } });
  return newestFirst(rows).slice(0, most);
}

function newestFirst<T extends { modified?: number | null; path: string }>(rows: T[]): T[] {
  return [...rows].sort((a, b) => {
    const am = a.modified ?? null;
    const bm = b.modified ?? null;
    if (am === null || bm === null) return am === bm ? collator.compare(a.path, b.path) : am === null ? 1 : -1;
    return bm - am || collator.compare(a.path, b.path);
  });
}

/** A thread card's second line: `{project}, {n} items`, `1 item`, and `{n}+` only from 2,000 up. */
export function threadCardLine(t: Pick<RecentThread, "project_name" | "total_entries">): string {
  const n = Math.max(0, Number(t.total_entries) || 0);
  const count = itemsWords(n, n >= 2000);
  const project = (t.project_name ?? "").trim();
  return project ? joinFacts([project, count]) : count;
}

/** How many a folder holds: `1 item`, `3 items`, `2000+ items`. */
const itemsWords = (n: number, more = false): string => (n === 1 && !more ? tr("files.folder.item") : tr("files.folder.items", { n: `${n}${more ? "+" : ""}` }));

/** Facts on one line, as a list of the language's: `SSD, 12 items`. */
const joinFacts = (facts: readonly string[]): string => facts.filter(Boolean).join(tr("files.list.facts"));

/**
 * Go to file's notes under the results, read from the last volumes list (never from `indexing` or `volumes_indexed`):
 * the searched locations still indexing, cut short, needing access or not readable. `scope`: the "Search in" choice,
 * a volume id or all of them. Home is searched while it needs access, so it never gets the access note.
 */
export function gotoNotes(volumes: readonly Volume[] | null | undefined, scope?: string | null): string[] {
  const searched = (volumes ?? []).filter((v) => !scope || v.id === scope);
  const names = (pick: (v: Volume) => boolean) => searched.filter(pick).map((v) => v.name);
  const notes: string[] = [];
  const building = names((v) => v.status === "ready" && v.index === "building");
  if (building.length) notes.push(tr("files.goTo.building", { names: andList(building) }));
  const partial = names((v) => v.status === "ready" && v.index === "partial");
  if (partial.length) notes.push(tr("files.goTo.partial", { names: andList(partial) }));
  const locked = names((v) => v.status === "needs_permission" && v.kind !== "home" && v.kind !== "internal" && v.kind !== "network");
  if (locked.length) notes.push(tr(locked.length > 1 ? "files.goTo.lockedMany" : "files.goTo.lockedOne", { names: andList(locked) }));
  const broken = names((v) => v.status === "unreadable" && v.kind !== "internal" && v.kind !== "network");
  if (broken.length) notes.push(tr(broken.length > 1 ? "files.goTo.brokenMany" : "files.goTo.brokenOne", { names: andList(broken) }));
  return notes;
}

/** The "Search in" choices: every location the index covers, never one whose index is `off`. */
export function searchIn(volumes: readonly Volume[] | null | undefined): Volume[] {
  return (volumes ?? []).filter((v) => (v.index ?? "off") !== "off");
}

/** The cut line, on a query that is not a path, when more matched than were sent. */
export function cutLine(answer: Pick<FindAnswer, "query" | "hits" | "total_matched">): string {
  if (isJumpQuery(answer.query) || answer.total_matched <= answer.hits.length) return "";
  return tr("files.goTo.cut", { shown: String(answer.hits.length), total: String(answer.total_matched) });
}

// ------------------------------------------------------------------ Stage 3, F2 to F8: the root, the folder, Go to file

/** The machine last browsed and whether hidden files show: kept on the device, shared by Files and Go to file. */
export const KEPT_NODE = "pill:files:node";
export const KEPT_HIDDEN = "pill:files:hidden";
export function keptValue(k: string): string | null {
  try {
    return globalThis.localStorage?.getItem(k) ?? null;
  } catch {
    return null;
  }
}
export function keepValue(k: string, v: string | null): void {
  try {
    if (v === null) globalThis.localStorage?.removeItem(k);
    else globalThis.localStorage?.setItem(k, v);
  } catch {
    /* a private window keeps nothing */
  }
}

/** "Show in folder": the row to bring into view and focus once its folder is drawn, taken once. */
let reveal: { node: string; path: string } | null = null;
export function setReveal(node: string, path: string): void {
  reveal = { node, path: plainPath(path) };
}
export function takeReveal(node: string, folder: string): string | null {
  if (!reveal || reveal.node !== node || parentOf(reveal.path) !== plainPath(folder)) return null;
  const path = reveal.path;
  reveal = null;
  return path;
}

/**
 * A path cut in the middle so its last part stays (`MidPath`): the head, which takes the ellipsis, and the tail, the
 * separator and the last name, which never shrinks. A root or a single name is all tail.
 */
export function midParts(path: string): { head: string; tail: string } {
  const p = plainPath(path);
  const at = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
  if (at <= 0 || at === p.length - 1) return { head: "", tail: p };
  return { head: p.slice(0, at), tail: p.slice(at) };
}

/**
 * The folders below a location's mount, as the path bar's crumbs after the location button: each a name and the path
 * it opens. A path on no listed location starts from the root.
 */
export function crumbsUnder(path: string, mount: string | null | undefined): Array<{ name: string; path: string }> {
  const all = crumbs(path);
  if (!mount) return all;
  const m = plainPath(mount).replace(/[\\/]+$/, "") || "/";
  const at = all.findIndex((c) => plainPath(c.path).replace(/[\\/]+$/, "") === m || (m === "/" && c.path === "/"));
  return at < 0 ? all : all.slice(at + 1);
}

/** A folder's line under its name on the phone: `{location}, {n} items` (`{n}+` while there are more to read). */
export function folderLine(location: string, count: number | null, more = false): string {
  return joinFacts([location, count === null ? "" : itemsWords(count, more)]);
}

/** The filter shows from twelve entries, or while it holds words. */
export const FILTER_FROM = 12;
export const showsFilter = (entries: number, query: string) => entries >= FILTER_FROM || query.trim().length > 0;

/** A folder's rows say nothing in words: the empty, only-hidden and no-match sentences of the folder. */
export function emptyWords(query: string, hiddenCount: number, showHidden: boolean): string {
  const q = query.trim();
  if (q) return tr("files.folder.noMatch", { q });
  if (hiddenCount > 0 && !showHidden) return tr(hiddenCount === 1 ? "files.folder.hiddenOne" : "files.folder.hiddenMany");
  return tr("files.folder.empty");
}

/** The announcement of what a volumes answer changed: "{name} connected", "{name} disconnected". */
export function volumeNews(diff: { connected: readonly Volume[]; disconnected: readonly Volume[] }): string[] {
  return [...diff.connected.map((v) => tr("files.place.connected", { name: v.name })), ...diff.disconnected.map((v) => tr("files.place.disconnected", { name: v.name }))];
}

/**
 * The volumes poll (8.1, the client rules): every `every` ms while Files or Go to file is open, one request at a time,
 * none while the page is hidden or the machine is offline (`paused`). The next poll is set when the last one ends, so
 * a slow machine never has two out. `check` is "Check again": the same read, fresh, sent once any poll out has ended;
 * `poke` asks now (the page shown again, the machine back) unless one is out.
 */
export function volumesPoller(o: {
  read: (fresh: boolean) => Promise<unknown>;
  paused: () => boolean;
  every?: number;
  timers?: { set: (fn: () => void, ms: number) => unknown; clear: (t: unknown) => void };
}) {
  const every = o.every ?? VOLUMES_POLL_MS;
  const timers: { set: (fn: () => void, ms: number) => unknown; clear: (t: unknown) => void } = o.timers ?? {
    set: (fn: () => void, ms: number) => setTimeout(fn, ms),
    clear: (t: unknown) => clearTimeout(t as ReturnType<typeof setTimeout>),
  };
  let out: Promise<unknown> | null = null;
  let timer: unknown = null;
  let stopped = true;
  // Each chain of polls owns a generation: a start, a poke or a check begins a new one and drops the timer of the
  // last, so there is only ever one timer pending, however often the page is shown again or the machine comes back.
  let gen = 0;
  const cancel = () => {
    if (timer !== null) timers.clear(timer);
    timer = null;
  };
  const schedule = (g: number) => {
    if (stopped || g !== gen) return;
    cancel();
    timer = timers.set(() => void run(g), every);
  };
  const send = (fresh: boolean): Promise<unknown> => {
    const p = o.read(fresh).catch(() => undefined);
    out = p;
    return p.finally(() => {
      if (out === p) out = null;
    });
  };
  async function run(g: number) {
    if (g === gen) timer = null;
    if (stopped || g !== gen) return;
    if (!out && !o.paused()) await send(false);
    schedule(g);
  }
  const restart = () => {
    cancel();
    void run(++gen);
  };
  return {
    start() {
      if (!stopped) return;
      stopped = false;
      restart();
    },
    stop() {
      stopped = true;
      gen++;
      cancel();
    },
    /** Ask now, unless a read is out or the poll is paused; the next beat is counted from this one. */
    poke() {
      if (stopped || out || o.paused()) return;
      restart();
    },
    async check(): Promise<unknown> {
      while (out) await out;
      const g = ++gen;
      cancel();
      const got = await send(true);
      schedule(g);
      return got;
    },
    /** Timers pending: one while it runs, none once stopped. */
    pending: () => (timer === null ? 0 : 1),
    busy: () => out !== null,
  };
}

/**
 * Tab in Go to file: the path to complete to, one part at a time. The row the arrows are on when it is a path hit
 * other than the path itself, else the first such hit (8.1: "Tab takes the first `via: path` hit that is not the path
 * itself"), else a found folder typed without its separator. A query typed from `~` stays under `~`. "" for none.
 */
export function tabTarget(answer: Pick<FindAnswer, "hits" | "path_jump"> | null | undefined, query: string, home: string, active?: FindHit | null): string {
  const q = query.trim();
  if (!answer || !isJumpQuery(q)) return "";
  const jump = answer.path_jump;
  const self = (h: FindHit) => !!jump && jump.status === "found" && plainPath(h.path).replace(/[\\/]+$/, "") === plainPath(jump.path).replace(/[\\/]+$/, "");
  const pick = active && active.via === "path" && !self(active) ? active : answer.hits.find((h) => h.via === "path" && !self(h));
  const sep = winPath(q) || winPath(home) ? "\\" : "/";
  let text = "";
  if (pick) text = plainPath(pick.path) + (pick.kind === "folder" ? sep : "");
  else if (jump && jump.status === "found" && jump.kind === "folder" && !/[\\/]$/.test(q)) text = plainPath(jump.path) + sep;
  if (!text) return "";
  const h = plainPath(home).replace(/[\\/]+$/, "");
  if (q.startsWith("~") && h && isUnder(text, h)) text = `~${text.slice(h.length)}`;
  return text;
}

/**
 * Calls `fn` `ms` after the last call (Go to file's 120ms pause after a key); `now` sends at once, `cancel` drops the
 * one waiting. Paired with `latestOnly`, only the answer to the newest request is drawn.
 */
export function debounced(fn: () => void, ms = FIND_DEBOUNCE_MS, timers: { set: (fn: () => void, ms: number) => unknown; clear: (t: unknown) => void } = { set: (f, m) => setTimeout(f, m), clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>) }) {
  let t: unknown = null;
  return {
    call() {
      if (t !== null) timers.clear(t);
      t = timers.set(() => {
        t = null;
        fn();
      }, ms);
    },
    now() {
      if (t !== null) timers.clear(t);
      t = null;
      fn();
    },
    cancel() {
      if (t !== null) timers.clear(t);
      t = null;
    },
  };
}

/** The reader's first lines (ruling 16): this many are drawn at once, and the rest on "Show all". */
export const READER_LINES = 5_000;

/** A text cut to the reader's line limit, and the limit in words while it is cut. */
export function lineLimit(text: string, most = READER_LINES): { text: string; total: number; cut: boolean; words: string } {
  const lines = text.split(/\r\n?|\n/);
  if (lines.length > 1 && lines[lines.length - 1] === "") lines.pop();
  const total = lines.length;
  if (total <= most) return { text, total, cut: false, words: "" };
  const n = (v: number) => v.toLocaleString("en");
  return { text: `${lines.slice(0, most).join("\n")}\n`, total, cut: true, words: tr("files.lines.cut", { shown: n(most), total: n(total) }) };
}

/** "Show all {n} lines". */
export const allLinesWords = (total: number) => tr("files.lines.all", { total: total.toLocaleString("en") });

/** A volume as the shared permission row takes it (`kit/permission.ts`, `Place`): the same words in Files and Settings. */
export function placeOfVolume(v: Volume, busy = false) {
  return {
    name: v.name,
    status: v.status,
    kind: v.kind,
    path: plainPath(v.path),
    permission_kind: v.permission_kind ?? null,
    permission_subject: v.permission_subject ?? null,
    hint: v.hint ?? null,
    denied: v.denied ?? null,
    busy,
  };
}

/** A Home that reads but holds folders the system guards: it opens, and says some of its folders need access. */
export const guardedHome = (v: Volume) => v.kind === "home" && v.status === "needs_permission" && (v.denied?.length ?? 0) > 0;

/** The state word of a location that is not ready, for the phone's one line and the location menu. */
export function stateWord(v: Pick<Volume, "status">): string {
  if (v.status === "needs_permission") return tr("files.place.locked");
  if (v.status === "unreadable") return tr("files.place.unreadable");
  if (v.status === "unmounted") return tr("files.place.unmounted");
  return "";
}

/**
 * A file's size, as a row says it (1 KB is 1024 bytes, as shipped). A size that would round to 1024 of a unit is said
 * in the next one ("1 MB", never "1024 KB"). The Deliverable Surface's readers say sizes the same way
 * (`files/progress.ts` `sizeWords`).
 */
export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let u = 0;
  while (v >= 1023.5 && u < units.length - 1) (v /= 1024), u++;
  return `${v < 10 ? Math.round(v * 10) / 10 : Math.round(v)} ${units[u]}`;
}

/** When it changed: the time today, the weekday this week, else the date. */
export function changed(at: number | null | undefined, time = false): string {
  if (!at) return "";
  const d = new Date(at);
  const now = new Date();
  const say = timeWords(localeNow());
  const hm = d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  if (d.toDateString() === now.toDateString()) return hm;
  const days = (now.getTime() - d.getTime()) / 86_400_000;
  const day = say ? (days < 6 ? say("weekdays").split(" ")[d.getDay()]! : dayWords(say, d, days > 300)) : days < 6 ? d.toLocaleDateString("en-GB", { weekday: "short" }) : d.toLocaleDateString("en-GB", { day: "numeric", month: "short", ...(days > 300 ? { year: "numeric" } : {}) });
  return time ? `${day} ${hm}` : day;
}

/** A file row's second line on the phone: its size and when it changed; none for a folder with no date. */
export const factsLine = (e: Entry) => [e.kind === "folder" || e.kind === "link" ? "" : bytes(Number(e.size ?? 0)), changed(e.modified, true)].filter(Boolean).join(tr("files.list.facts"));

/** A name in runs, the letters a query matched (`name_matches`, UTF-16 code-unit indices) drawn heavier. */
export function markedRuns(name: string, positions: readonly number[] | null | undefined): Array<{ text: string; on: boolean }> {
  const on = new Set(positions ?? []);
  const out: Array<{ text: string; on: boolean }> = [];
  for (let i = 0; i < name.length; i++) {
    const hit = on.has(i);
    const last = out[out.length - 1];
    if (last && last.on === hit) last.text += name[i];
    else out.push({ text: name[i]!, on: hit });
  }
  return out;
}

/** A hit's place: a thread's title, else the location it is on, else none. */
export function hitPlace(hit: Pick<FindHit, "path" | "volume_id">, volumes: readonly Volume[] | null | undefined, thread?: string | null): string {
  if (thread) return thread;
  const list = volumes ?? [];
  return (hit.volume_id ? list.find((v) => v.id === hit.volume_id) : undefined)?.name ?? volumeAt(hit.path, list)?.name ?? "";
}

/** What a Go to file query that is not a path found nothing for: the title and the sentence under it. */
export function nothingWords(query: string, answer: Pick<FindAnswer, "path_jump" | "volumes_indexed">, volumes: readonly Volume[] | null | undefined): { title: string; text: string } {
  if (answer.path_jump) return { title: tr("files.goTo.noPath"), text: tr("files.goTo.spelling") };
  const looked = (volumes ?? []).filter((v) => answer.volumes_indexed.includes(v.id)).map((v) => v.name);
  return {
    title: tr("files.goTo.nothing", { query: query.trim() }),
    text: looked.length ? tr("files.goTo.looked", { names: andList(looked) }) : tr("files.goTo.noIndex"),
  };
}

/**
 * Go to file's "Go up one folder" after "Nothing at that path": the folder above the typed path, written as typed (a
 * leading `~` kept) and ending in its separator so that folder's own files are listed. None for a name (not a path) or
 * at a root, `~` or a drive, where there is no folder above.
 */
export function upOneFolder(query: string): string | null {
  const q = plainPath(query.trim());
  if (!isJumpQuery(q)) return null;
  const up = parentOf(q);
  if (up === null) return null;
  // The separator the query uses: its last one before any it ends with; a bare Windows path's is `\`.
  const bare = q.replace(/[\\/]+$/, "");
  const cut = Math.max(bare.lastIndexOf("/"), bare.lastIndexOf("\\"));
  const sep = cut >= 0 ? bare[cut] : winPath(q) ? "\\" : "/";
  if (/^[A-Za-z]:[\\/]$/.test(up)) return `${up.slice(0, 2)}${sep}`;
  if (/[\\/]$/.test(up)) return up;
  return `${up}${sep}`;
}

/**
 * Go to file's requests (F5): the "Search in" choice held where a request reads it at once (under Solid 2 a signal's
 * write is not read back until it settles, so a choice just made would go out as the one before it), and a sequence of
 * its own, so an answer is drawn only while it answers the newest request. Emptying the field drops every answer still
 * out, and Tab completes only from an answer to what the field holds now.
 */
export function gotoAsks<A>(find: (ask: { query: string; volume: string | null; fresh: boolean }) => Promise<A | null>) {
  let seq = 0;
  let scope = "";
  let last: { query: string; answer: A } | null = null;
  return {
    setScope(v: string) {
      scope = v;
    },
    scope: () => scope,
    /** The field emptied: every answer still out is dropped, and Tab has nothing to complete from. */
    clear() {
      seq++;
      last = null;
    },
    /** Asks for `query` in the current scope; the answer, or null when a newer request (or a clear) came first. */
    async ask(query: string, fresh = false): Promise<{ query: string; answer: A } | null> {
      const q = query.trim();
      const mine = ++seq;
      if (!q) {
        last = null;
        return null;
      }
      const answer = await find({ query: q, volume: scope || null, fresh });
      if (mine !== seq || answer === null) return null;
      last = { query: q, answer };
      return last;
    },
    /** Whether a request is newer than the last answer drawn (a key not yet answered). */
    waiting: (query: string) => !!query.trim() && (!last || last.query !== query.trim()),
    /** The last answer, only while it answers what the field holds. */
    last: (query: string): A | null => (last && last.query === query.trim() ? last.answer : null),
  };
}
