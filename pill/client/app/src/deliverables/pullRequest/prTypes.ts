// A pull request deliverable (NI-W2, `application/vnd.pill.pull-request+json`): the snapshot the hub keeps of one pull
// request on GitHub, one merge request on GitLab, or one pull request on Forgejo, one revision per refresh that changed
// something. Read here, fail-closed: a payload that breaks the shape anywhere (a key missing, a word this file does not
// know, a list past its bound, a link that is not `https://` on the forge's own host) draws no card at all, never a part
// of one. The words the card says (its state, its checks' rollup, its reviewers' verdicts, what moved in Compare) are made
// here too, so the tests read them as they are. Pure: no page, no Solid.

/** The media type the hub keeps a pull request snapshot under. */
export const PR_MEDIA_TYPE = "application/vnd.pill.pull-request+json";

/** Whether a media type (parameters and case aside) is a pull request snapshot's. */
export function isPullRequestMediaType(mime: string | null | undefined): boolean {
  return (mime ?? "").split(";")[0]!.trim().toLowerCase() === PR_MEDIA_TYPE;
}

/** Whether a deliverable (or a pin of one) is a pull request: its media type says so. */
export function isPullRequestDeliverable(d: { media_type?: string | null } | null | undefined): boolean {
  return !!d && isPullRequestMediaType(d.media_type);
}

/** What a deliverable's own row says of what it is: its media type and its source, as the hub keeps them. */
export interface PrRowFacts {
  media_type?: string | null;
  source?: { kind?: string; provider?: string } | null;
}

/**
 * Whether a deliverable's own row is a forge's pull request card: the pull request media type (parameters aside) and a
 * GitHub, GitLab or Forgejo provider's source. A file kept under that media type (an Artifact, a machine's) is not one,
 * whatever a pin of it declares: nothing is acted on at a forge from it.
 */
export function isForgePullRequestRow(r: PrRowFacts | null | undefined): boolean {
  if (!r || !isPullRequestMediaType(r.media_type)) return false;
  const src = r.source;
  return !!src && src.kind === "provider" && FORGES.some((f) => f === src.provider);
}

export type Forge = "github" | "gitlab" | "forgejo";
export type PrState = "open" | "draft" | "merged" | "closed";
export type PrFileStatus = "added" | "modified" | "removed" | "renamed";
export type PrCheckState = "passed" | "failed" | "running" | "queued" | "skipped" | "cancelled";
export type PrVerdict = "approved" | "changes_requested" | "commented";
export type PrMergeLabel = "Clean" | "Conflicts" | "Blocked" | "Behind";
export type PrAction = "approve" | "request_changes" | "merge";
export type MergeMethod = "squash" | "merge" | "rebase";

export interface PrFileSnapshot {
  path: string;
  status: PrFileStatus;
  additions: number;
  deletions: number;
}

export interface PrCheckSnapshot {
  name: string;
  state: PrCheckState;
  /** An `https://` address, or null. */
  url: string | null;
  summary: string | null;
}

export interface PrReviewSnapshot {
  author: string;
  verdict: PrVerdict;
  /** Milliseconds since the epoch, or null. */
  at: number | null;
}

/** One pull request (or GitLab merge request), as the hub snapshots it. */
export interface PullRequestSnapshotV1 {
  schema: 1;
  kind: "pull_request";
  forge: Forge;
  forge_name: "GitHub" | "GitLab" | "Forgejo";
  host: string;
  /** `owner/repo`; GitLab may nest groups (`group/sub/repo`). */
  repo: string;
  /** The pull request's number (GitLab: the merge request's iid). */
  number: number;
  title: string;
  /** Always `https://` on `host`. */
  url: string;
  state: PrState;
  author: string;
  head_branch: string;
  head_sha: string | null;
  base_branch: string;
  is_fork: boolean;
  mergeable: boolean | null;
  mergeable_label: PrMergeLabel | null;
  additions: number;
  deletions: number;
  changed_files: number;
  commits: number | null;
  files: PrFileSnapshot[];
  files_truncated: boolean;
  checks: PrCheckSnapshot[];
  reviews: PrReviewSnapshot[];
  profile_id: string | null;
  profile_name: string | null;
  /** The snapshot's counter, 1-based: the revision it was committed as. */
  revision: number;
  fetched_at: number;
}

export const FORGES: readonly Forge[] = ["github", "gitlab", "forgejo"];
export const FORGE_NAMES: Readonly<Record<Forge, PullRequestSnapshotV1["forge_name"]>> = { github: "GitHub", gitlab: "GitLab", forgejo: "Forgejo" };
const STATES: readonly PrState[] = ["open", "draft", "merged", "closed"];
const FILE_STATUSES: readonly PrFileStatus[] = ["added", "modified", "removed", "renamed"];
const CHECK_STATES: readonly PrCheckState[] = ["passed", "failed", "running", "queued", "skipped", "cancelled"];
const VERDICTS: readonly PrVerdict[] = ["approved", "changes_requested", "commented"];
const MERGE_LABELS: readonly PrMergeLabel[] = ["Clean", "Conflicts", "Blocked", "Behind"];

/** The bounds the hub holds a snapshot to, read again here. */
export const PR_BOUNDS = { files: 100, checks: 60, reviews: 30, title: 240 } as const;
const TEXT_MOST = 300;
const PATH_MOST = 1024;
const SUMMARY_MOST = 500;
const URL_MOST = 2048;
/** A host as the hub writes it: lower case, its labels and dots, a port at most. */
const HOST_RE = /^(?=.{1,253}(?::\d{1,5})?$)[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)*(?::\d{1,5})?$/;
/** `owner/repo`, or a GitLab group's nested path (`group/sub/repo`): each part a forge's own path characters. */
const REPO_RE = /^[A-Za-z0-9_.-]+(?:\/[A-Za-z0-9_.-]+){1,19}$/;
/** The longest repository path the hub keeps (`REPO_MOST`); at most twenty parts (`repo_ok`). */
export const REPO_MOST = 512;
const SHA_RE = /^[0-9a-f]{7,64}$/i;

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const has = (v: Record<string, unknown>, k: string) => Object.prototype.hasOwnProperty.call(v, k);
const count = (s: string) => [...s].length;
/** A whole number from 0 to the largest one JSON keeps exactly. */
const isUint = (v: unknown): v is number => typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= Number.MAX_SAFE_INTEGER;
/** Text as it is drawn: control characters made spaces, runs of space one, trimmed. */
function drawn(s: string): string {
  // eslint-disable-next-line no-control-regex
  return s.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g, " ").replace(/\s+/g, " ").trim();
}
/** A string at most `most` characters long that is something once drawn; null when it is not. */
function text(v: unknown, most: number): string | null {
  if (typeof v !== "string" || count(v) > most) return null;
  const t = drawn(v);
  return t ? t : null;
}
/** A string, null, or (anything else) a violation: `undefined`. */
function textOrNull(v: unknown, most: number): string | null | undefined {
  if (v === null) return null;
  if (typeof v !== "string" || count(v) > most) return undefined;
  return drawn(v) || null;
}

/** An `https://` address with no credentials, at most 2048 characters; null when it is not one. */
export function httpsUrl(v: unknown): URL | null {
  if (typeof v !== "string" || !v || v.length > URL_MOST || /\s/.test(v)) return null;
  let u: URL;
  try {
    u = new URL(v);
  } catch {
    return null;
  }
  if (u.protocol !== "https:" || u.username || u.password || !u.hostname) return null;
  return u;
}

function readFile(v: unknown): PrFileSnapshot | null {
  if (!isObj(v)) return null;
  const path = text(v.path, PATH_MOST);
  const status = FILE_STATUSES.find((s) => s === v.status);
  if (!path || !status || !isUint(v.additions) || !isUint(v.deletions)) return null;
  return { path, status, additions: v.additions, deletions: v.deletions };
}

function readCheck(v: unknown): PrCheckSnapshot | null {
  if (!isObj(v) || !has(v, "url") || !has(v, "summary")) return null;
  const name = text(v.name, TEXT_MOST);
  const state = CHECK_STATES.find((s) => s === v.state);
  if (!name || !state) return null;
  let url: string | null = null;
  if (v.url !== null) {
    const u = httpsUrl(v.url);
    if (!u) return null;
    url = u.href;
  }
  const summary = textOrNull(v.summary, SUMMARY_MOST);
  if (summary === undefined) return null;
  return { name, state, url, summary };
}

function readReview(v: unknown): PrReviewSnapshot | null {
  if (!isObj(v) || !has(v, "at")) return null;
  const author = text(v.author, TEXT_MOST);
  const verdict = VERDICTS.find((s) => s === v.verdict);
  if (!author || !verdict) return null;
  if (v.at !== null && !isUint(v.at)) return null;
  return { author, verdict, at: v.at as number | null };
}

/** Every item of a list read, or null when it is not a list, is longer than `most`, or holds one item that is not one. */
function readList<T>(v: unknown, most: number, one: (x: unknown) => T | null): T[] | null {
  if (!Array.isArray(v) || v.length > most) return null;
  const out: T[] = [];
  for (const x of v) {
    const r = one(x);
    if (!r) return null;
    out.push(r);
  }
  return out;
}

/** The keys a snapshot always carries, null or not. */
const KEYS = [
  "schema",
  "kind",
  "forge",
  "forge_name",
  "host",
  "repo",
  "number",
  "title",
  "url",
  "state",
  "author",
  "head_branch",
  "head_sha",
  "base_branch",
  "is_fork",
  "mergeable",
  "mergeable_label",
  "additions",
  "deletions",
  "changed_files",
  "commits",
  "files",
  "files_truncated",
  "checks",
  "reviews",
  "profile_id",
  "profile_name",
  "revision",
  "fetched_at",
] as const;

/**
 * The pull request a snapshot holds, or null when it is not one this file trusts whole: its JSON (text, bytes or
 * parsed), schema 1, every key there, each word one it knows, each list within its bound, the number above 0, the
 * address `https://` on the snapshot's own host. Anything else draws no card (fail-closed).
 */
export function parsePullRequestSnapshot(raw: unknown): PullRequestSnapshotV1 | null {
  let v: unknown = raw;
  if (typeof raw === "string") {
    try {
      v = JSON.parse(raw);
    } catch {
      return null;
    }
  } else if (raw instanceof Uint8Array) {
    try {
      v = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(raw));
    } catch {
      return null;
    }
  }
  if (!isObj(v)) return null;
  for (const k of KEYS) if (!has(v, k)) return null;
  if (v.schema !== 1 || v.kind !== "pull_request") return null;
  const forge = FORGES.find((f) => f === v.forge);
  if (!forge || v.forge_name !== FORGE_NAMES[forge]) return null;
  if (typeof v.host !== "string" || !HOST_RE.test(v.host)) return null;
  const host = v.host;
  if (typeof v.repo !== "string" || v.repo.length > REPO_MOST || !REPO_RE.test(v.repo) || v.repo.split("/").some((p) => p === "." || p === "..")) return null;
  if (!isUint(v.number) || v.number < 1) return null;
  const title = text(v.title, PR_BOUNDS.title);
  if (!title) return null;
  const url = httpsUrl(v.url);
  if (!url || url.host !== host) return null;
  const state = STATES.find((s) => s === v.state);
  if (!state) return null;
  if (typeof v.author !== "string" || count(v.author) > TEXT_MOST) return null;
  const head = text(v.head_branch, TEXT_MOST);
  const base = text(v.base_branch, TEXT_MOST);
  if (!head || !base) return null;
  if (v.head_sha !== null && (typeof v.head_sha !== "string" || !SHA_RE.test(v.head_sha))) return null;
  if (typeof v.is_fork !== "boolean") return null;
  if (v.mergeable !== null && typeof v.mergeable !== "boolean") return null;
  const mergeLabel = v.mergeable_label === null ? null : MERGE_LABELS.find((l) => l === v.mergeable_label);
  if (mergeLabel === undefined) return null;
  if (!isUint(v.additions) || !isUint(v.deletions) || !isUint(v.changed_files)) return null;
  if (v.commits !== null && !isUint(v.commits)) return null;
  const files = readList(v.files, PR_BOUNDS.files, readFile);
  const checks = readList(v.checks, PR_BOUNDS.checks, readCheck);
  const reviews = readList(v.reviews, PR_BOUNDS.reviews, readReview);
  if (!files || !checks || !reviews || typeof v.files_truncated !== "boolean") return null;
  const profileId = textOrNull(v.profile_id, 64);
  const profileName = textOrNull(v.profile_name, 120);
  if (profileId === undefined || profileName === undefined) return null;
  if (!isUint(v.revision) || v.revision < 1 || !isUint(v.fetched_at)) return null;
  return {
    schema: 1,
    kind: "pull_request",
    forge,
    forge_name: FORGE_NAMES[forge],
    host,
    repo: v.repo,
    number: v.number,
    title,
    url: url.href,
    state,
    author: drawn(v.author),
    head_branch: head,
    head_sha: (v.head_sha as string | null)?.toLowerCase() ?? null,
    base_branch: base,
    is_fork: v.is_fork,
    mergeable: v.mergeable as boolean | null,
    mergeable_label: mergeLabel,
    additions: v.additions,
    deletions: v.deletions,
    changed_files: v.changed_files,
    commits: v.commits as number | null,
    files,
    files_truncated: v.files_truncated,
    checks,
    reviews,
    profile_id: profileId,
    profile_name: profileName,
    revision: v.revision,
    fetched_at: v.fetched_at,
  };
}

// ------------------------------------------------------------------------------------------------------- words

/** `#4182` on GitHub and Forgejo; `!57` on GitLab, as a merge request is named there. */
export function prRef(s: Pick<PullRequestSnapshotV1, "forge" | "number">): string {
  return `${s.forge === "gitlab" ? "!" : "#"}${s.number}`;
}

/** What a card's head says the deliverable is: a GitLab merge request, else a pull request. */
export function prCardWord(d: { name?: string | null; source?: { kind?: string; provider?: string } | null } | null | undefined): string {
  const src = d?.source;
  if (src?.kind === "provider" && src.provider === "gitlab") return "Merge request";
  return /^\S+![0-9]+(?:\s|$)/.test(d?.name ?? "") ? "Merge request" : "Pull request";
}

export function prStateLabel(s: PrState): string {
  return s === "open" ? "Open" : s === "draft" ? "Draft" : s === "merged" ? "Merged" : "Closed";
}

export function checkStateLabel(s: PrCheckState): string {
  return s === "passed" ? "Passed" : s === "failed" ? "Failed" : s === "running" ? "Running" : s === "queued" ? "Queued" : s === "skipped" ? "Skipped" : "Cancelled";
}

export function verdictLabel(v: PrVerdict): string {
  return v === "approved" ? "Approved" : v === "changes_requested" ? "Changes requested" : "Commented";
}

/** A file's change as its badge says it, one letter: Added, Modified, Removed, Renamed. */
export function fileStatusBadge(s: PrFileStatus): string {
  return s === "added" ? "A" : s === "modified" ? "M" : s === "removed" ? "D" : "R";
}

export function fileStatusLabel(s: PrFileStatus): string {
  return s === "added" ? "Added" : s === "modified" ? "Modified" : s === "removed" ? "Removed" : "Renamed";
}

/** A commit's short form: its first 7 characters. */
export function shortSha(sha: string | null | undefined): string {
  return sha ? sha.slice(0, 7) : "";
}

/** A figure with its thousands grouped (`1,204`). */
export function figure(n: number): string {
  return String(Math.trunc(n)).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

type DiffFigures = Pick<PullRequestSnapshotV1, "additions" | "deletions" | "changed_files"> & Partial<Pick<PullRequestSnapshotV1, "files" | "files_truncated">>;

/**
 * Whether none of the diff could be read (a GitLab that answers no diff): the snapshot says it is short, lists no file
 * and counts no line. Its zeros are then what was not read, never what the pull request changes.
 */
export function diffUnread(s: DiffFigures): boolean {
  return s.files_truncated === true && !s.files?.length && s.additions === 0 && s.deletions === 0;
}

/** Lines added, as a token (`+120`); "" for none: a side with no line says nothing, never `+0`. */
export function addedToken(n: number): string {
  return n > 0 ? `+${figure(n)}` : "";
}

/** Lines removed, as a token with a true minus (`−14`); "" for none, never `−0`. */
export function removedToken(n: number): string {
  return n > 0 ? `\u2212${figure(n)}` : "";
}

/** How many files it changes (`6 files`); of a diff not read that names none, that it is short. */
export function filesToken(s: DiffFigures): string {
  if (diffUnread(s) && s.changed_files === 0) return "Diff truncated";
  return `${figure(s.changed_files)} ${s.changed_files === 1 ? "file" : "files"}`;
}

/** The diff's tokens: `+120`, `−14`, `6 files`, a side with no line left out; of a diff not read, its files alone. */
export function diffTokens(s: DiffFigures): string[] {
  return [addedToken(s.additions), removedToken(s.deletions), filesToken(s)].filter(Boolean);
}

/** A commit count as its token says it (`3 commits`); "" when the forge said none. */
export function commitsToken(n: number | null): string {
  return n === null ? "" : `${figure(n)} ${n === 1 ? "commit" : "commits"}`;
}

/** Mergeability as one token: the forge's own label, else whether it merges, else Unknown. */
export function mergeableToken(s: Pick<PullRequestSnapshotV1, "mergeable" | "mergeable_label">): string {
  if (s.mergeable_label) return s.mergeable_label;
  return s.mergeable === true ? "Mergeable" : s.mergeable === false ? "Not mergeable" : "Unknown";
}

/** Whether the forge said how it stands while it may still merge: never `Unknown`, nor once it is merged or closed. */
export function mergeableSaid(s: Pick<PullRequestSnapshotV1, "state" | "mergeable" | "mergeable_label">): boolean {
  return prActionsOpen(s) && (s.mergeable_label !== null || s.mergeable !== null);
}

/** Whether how it merges is worth a line of the card: only what stands in its way (Blocked, Conflicts, Behind), never that nothing does. */
export function mergeableNotable(s: Pick<PullRequestSnapshotV1, "state" | "mergeable" | "mergeable_label">): boolean {
  return mergeableSaid(s) && (mergeableFault(s) || s.mergeable_label === "Behind");
}

/** Whether mergeability is a fault worth the fault tone: conflicts, blocked, or not mergeable at all. */
export function mergeableFault(s: Pick<PullRequestSnapshotV1, "mergeable" | "mergeable_label">): boolean {
  return s.mergeable_label === "Conflicts" || s.mergeable_label === "Blocked" || (s.mergeable_label === null && s.mergeable === false);
}

/** The order check states are counted in: what needs looking at first. */
const ROLLUP_ORDER: readonly PrCheckState[] = ["failed", "running", "queued", "passed", "cancelled", "skipped"];

export interface CheckRollup {
  /** `fault` with a failure, `wait` while any runs or waits, `ok` when every check passed or was skipped, `none` with no check. */
  tone: "fault" | "wait" | "ok" | "none";
  /** The rollup's one word: Failing, Running, Passing, No checks. */
  word: string;
  /** Each state with checks in it, as a token (`1 failed`, `5 passed`), failures first. */
  tokens: string[];
  counts: Record<PrCheckState, number>;
}

export function checkRollup(checks: readonly Pick<PrCheckSnapshot, "state">[]): CheckRollup {
  const counts: Record<PrCheckState, number> = { passed: 0, failed: 0, running: 0, queued: 0, skipped: 0, cancelled: 0 };
  for (const c of checks) counts[c.state]++;
  const tokens = ROLLUP_ORDER.filter((s) => counts[s] > 0).map((s) => `${counts[s]} ${s}`);
  if (!checks.length) return { tone: "none", word: "No checks", tokens, counts };
  if (counts.failed > 0) return { tone: "fault", word: "Failing", tokens, counts };
  if (counts.running > 0 || counts.queued > 0) return { tone: "wait", word: "Running", tokens, counts };
  if (counts.cancelled > 0) return { tone: "wait", word: "Cancelled", tokens, counts };
  return { tone: "ok", word: "Passing", tokens, counts };
}

/** Reviews as tokens, approvals first (`2 approved`, `1 changes requested`); none for no review. */
export function reviewTokens(reviews: readonly Pick<PrReviewSnapshot, "verdict">[]): string[] {
  const n = (v: PrVerdict) => reviews.filter((r) => r.verdict === v).length;
  const out: string[] = [];
  if (n("approved")) out.push(`${n("approved")} approved`);
  if (n("changes_requested")) out.push(`${n("changes_requested")} changes requested`);
  if (n("commented")) out.push(`${n("commented")} commented`);
  return out;
}

// ---------------------------------------------------------------------------------------------------- actions

/** Whether a member may act on it here at all (Approve, Request changes, Merge): never once merged or closed. */
export function prActionsOpen(s: Pick<PullRequestSnapshotV1, "state">): boolean {
  return s.state === "open" || s.state === "draft";
}

/** Whether Merge may be pressed: an open one alone (a draft is not ready, a merged or closed one is done). */
export function prMergeable(s: Pick<PullRequestSnapshotV1, "state">): boolean {
  return s.state === "open";
}

/** What a bar's controls are read from. */
type PrStanding = Pick<PullRequestSnapshotV1, "state" | "mergeable" | "mergeable_label"> & { checks: readonly Pick<PrCheckSnapshot, "state">[] };

/** Whether a check has yet to say: one runs, or waits to. */
export function checksOut(checks: readonly Pick<PrCheckSnapshot, "state">[]): boolean {
  return checks.some((c) => c.state === "running" || c.state === "queued");
}

/**
 * Whether nothing known stands in its way: open, the forge says it merges (never where it says not, whatever its label),
 * and no check failed (one the forge does not require still did). Checks may still be out.
 */
export function prClear(s: PrStanding): boolean {
  return prMergeable(s) && s.mergeable !== false && mergeableSaid(s) && !mergeableNotable(s) && checkRollup(s.checks).counts.failed === 0;
}

/**
 * Whether it is ready to merge: nothing stands in its way and every check there is has passed (or was skipped); one that
 * runs, waits or was cancelled has not. What its own card then puts first; until then it leads with Approve.
 */
export function prReady(s: PrStanding): boolean {
  return prClear(s) && ["ok", "none"].includes(checkRollup(s.checks).tone);
}

/** What an ask recommends of a pull request: merging it, approving it as a review, or `"unknown"`: it says neither. */
export type PrIntent = "merge" | "approve" | "unknown";
/** A control of the action bar. */
export type PrControl = "approve" | "changes" | "merge" | "decline";

/**
 * The action bar's controls, the one put first in the solid button. An ask offers what it recommends, never the other
 * beside it: a merge ask no Approve (which would only leave a review), a review ask no Merge. One that says neither
 * offers both and leads with Approve, however ready the pull request is. The pull request's own card (no intent) leads
 * with Merge once it is ready (`prReady`), else with Approve: a review can be given while the checks run, blocked or
 * not; a draft is offered no Merge at all.
 */
export function prControls(s: PrStanding, intent: PrIntent | null, declines: boolean): PrControl[] {
  const last: PrControl[] = declines ? ["decline"] : [];
  if (intent === "merge") return ["merge", "changes", ...last];
  if (intent === "approve") return ["approve", "changes", ...last];
  if (intent === null && prReady(s)) return ["merge", "approve", "changes", ...last];
  return prMergeable(s) ? ["approve", "changes", "merge", ...last] : ["approve", "changes", ...last];
}

/** The merge methods a forge offers: GitLab merges with squash or merge, never rebase. */
export function mergeMethods(forge: Forge): MergeMethod[] {
  return forge === "gitlab" ? ["squash", "merge"] : ["squash", "merge", "rebase"];
}

/** A merge method as its picker names it. */
export function mergeMethodLabel(m: MergeMethod): string {
  return m === "squash" ? "Squash" : m === "merge" ? "Merge commit" : "Rebase";
}

/** What pressing Merge does with a method, as its button says it. */
export function mergeActionLabel(m: MergeMethod): string {
  return m === "squash" ? "Squash & merge" : m === "merge" ? "Merge commit" : "Rebase & merge";
}

/** The second press, where Merge is confirmed in place: `Confirm squash & merge`. */
export function mergeConfirmLabel(m: MergeMethod): string {
  const a = mergeActionLabel(m);
  return `Confirm ${a[0]!.toLowerCase()}${a.slice(1)}`;
}

/** What a first press of Merge was made on: any change to it (a method, a commit, a refresh) takes the press back. */
export function mergeArmKey(s: Pick<PullRequestSnapshotV1, "state" | "head_sha" | "revision" | "fetched_at">, m: MergeMethod): string {
  return [s.state, s.head_sha ?? "", s.revision, s.fetched_at, m].join("|");
}

/** The keys that move the merge method's choice: the arrows (Left and Right as the line reads), Home and End. */
export type RadioKey = "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Home" | "End";

/**
 * The merge method a key moves the choice to among those offered (`methods`, GitLab's without Rebase), from `at`: Right
 * and Down the next, Left and Up the one before (Left and Right swapped right to left), round at either end; Home the
 * first, End the last. Null for any other key.
 */
export function nextMergeMethod(methods: readonly MergeMethod[], at: MergeMethod, key: string, rtl = false): MergeMethod | null {
  const n = methods.length;
  if (!n) return null;
  const i = Math.max(0, methods.indexOf(at));
  const step = key === "ArrowDown" || key === (rtl ? "ArrowLeft" : "ArrowRight") ? 1 : key === "ArrowUp" || key === (rtl ? "ArrowRight" : "ArrowLeft") ? -1 : 0;
  if (step) return methods[(i + step + n) % n]!;
  if (key === "Home") return methods[0]!;
  if (key === "End") return methods[n - 1]!;
  return null;
}

/** The words an action leaves once the hub took it. */
export const PR_DONE: Readonly<Record<PrAction, string>> = { approve: "Approved", request_changes: "Changes requested", merge: "Merged" };

/**
 * What an action taken from an ask leaves: its word once the ask is settled with it; where the forge took it but the
 * ask was not settled (`settled: false`), what was done where, and that the ask is still open.
 */
export function prDoneWord(action: PrAction, forgeName: string, settled: boolean | null | undefined): string {
  return settled === false ? `${PR_DONE[action]} on ${forgeName} \u2014 ask still open` : PR_DONE[action];
}

/** The outbound link's words: `Open on GitHub`. */
export function openOnLabel(s: Pick<PullRequestSnapshotV1, "forge_name">): string {
  return `Open on ${s.forge_name}`;
}

/** What the hub's refusal says, verbatim; a call that never reached it says Not sent. */
export function refusalWords(reason: string | null | undefined): string {
  const t = drawn(reason ?? "");
  return t ? [...t].slice(0, 300).join("") : "Not sent";
}

// ---------------------------------------------------------------------------------------------------- Compare

/** One field of Compare: what a field was, what it is (each as tokens), and whether it moved. */
export interface PrDelta {
  key: "state" | "head" | "diff" | "checks" | "reviews" | "mergeable";
  label: string;
  before: string[];
  after: string[];
  changed: boolean;
}

/** The fields Compare sets side by side, the earlier snapshot first: State, Commit, Changes, Checks, Reviews, Merge, named as the card names them. */
export function prDeltas(before: PullRequestSnapshotV1, after: PullRequestSnapshotV1): PrDelta[] {
  const checks = (s: PullRequestSnapshotV1) => {
    const r = checkRollup(s.checks);
    return r.tokens.length ? r.tokens : ["None"];
  };
  const reviews = (s: PullRequestSnapshotV1) => {
    const t = reviewTokens(s.reviews);
    return t.length ? t : ["None"];
  };
  // A word where the forge said how it stands and it may still merge, else a dash, never Unknown.
  const merges = (s: PullRequestSnapshotV1) => [mergeableSaid(s) ? mergeableToken(s) : "\u2014"];
  const rows: PrDelta[] = [
    { key: "state", label: "State", before: [prStateLabel(before.state)], after: [prStateLabel(after.state)], changed: false },
    { key: "head", label: "Commit", before: [shortSha(before.head_sha) || "Unknown"], after: [shortSha(after.head_sha) || "Unknown"], changed: false },
    { key: "diff", label: "Changes", before: diffTokens(before), after: diffTokens(after), changed: false },
    { key: "checks", label: "Checks", before: checks(before), after: checks(after), changed: false },
    { key: "reviews", label: "Reviews", before: reviews(before), after: reviews(after), changed: false },
    { key: "mergeable", label: "Merge", before: merges(before), after: merges(after), changed: false },
  ];
  for (const r of rows) r.changed = r.key === "head" ? before.head_sha !== after.head_sha : r.before.join("\n") !== r.after.join("\n");
  return rows;
}
