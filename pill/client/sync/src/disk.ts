// The copy kept on the device, in the browser's own database (IndexedDB).
//
// What is saved: every row the copy holds, the revision of each collection,
// the runs of the threads held (each within a screenful), the last piece of
// each run, and the commands not yet answered.
//
// How rows are kept: for each kind, one JSON text of all its rows (its
// base; a large one in several texts, below), and beside it one record for each row changed since (a delta:
// the row, or `null` for a row gone). A running workspace changes a few
// hundred rows again and again, so saves write deltas, a few hundred small
// records at most; when a kind's deltas pass an eighth of its rows (256 at
// least), or a kind was sent whole, the save writes its base afresh and
// drops its deltas. Reading a base is one record and one `JSON.parse`,
// which is many times quicker than a record for each row.
//
// A base is written and read a chunk at a time (`CHUNK_CHARS`), so neither
// ever holds more than about one chunk's text, whatever a kind has grown to:
// a phone's web view given the text of every kind at once (hundreds of
// megabytes) is ended by the OS before the save is in, and starts again with
// nothing, for good. One that fits a chunk is one record under its kind, as
// it always was; a larger one is records under `kind`, `SEP` and a number
// (`chunkKey`). A client from before chunks would find such a kind missing
// and its revisions covering it, so while any base is in chunks the
// revisions are kept under a name of their own (`CHUNKED_HAVE`): that client
// finds none, and takes everything afresh. It also takes every chunk off the
// device at its first save, as a kind it does not know, which may say no
// revisions (nothing heard from a hub yet): so the revisions say how many
// chunks each kind is in, and with one missing none of them is trusted
// (`vouched`).
//
// Starting from the device is two reads, and neither reads a record twice.
// The first takes what a first screen draws (`FIRST`: projects, the thread
// index, `seen` and asks: their bases and only their own deltas, by key
// range) with the revisions, the commands waiting, the last piece of each run
// held and the way to the hub that last answered; the screen can draw then.
// The second takes the other kinds: their bases (never a `FIRST` base again)
// and the deltas outside the `FIRST` ranges. Runs are not read at the start
// at all: each is read when its thread is opened (`loadRuns`), or before a
// save would write over it.
//
// Rows, revisions, runs and their last pieces are saved together in one
// transaction, at most once a second while they change, and at once when
// the page is hidden. A transaction is all or nothing: a save cut short by
// a closed page or a crash leaves the save before it, whose revisions
// describe its rows truthfully (the copy keeps the rules of `sync.md` for a
// catch-up cut short). Commands are saved the moment they are made.
//
// The browser may close the database under the page (iOS Safari does when a
// page or home-screen app is put in the background): the connection is opened
// again when next needed, and a read or save that met the closed one is tried
// once more on the new one, so saves never stop and the copy's revisions on
// the device keep up. A database found made afresh on such a reopen (deleted
// or evicted under the page) holds nothing: the next save refuses once, so the
// engine writes the copy whole rather than a delta whose revisions would claim
// rows the device does not hold.

import { COLLECTIONS, KINDS, keyOf } from "./frames.js";
import type { Collection, Have, Json, Row } from "./frames.js";
import { SEP, splitPlace } from "./copy.js";
import type { Place } from "./copy.js";
import { isLastRoute } from "./routes.js";
import type { LastRoute } from "./routes.js";
import type { Run } from "./threads.js";

/** The kinds read first from the device: what a first screen draws. */
export const FIRST: readonly string[] = ["workspace", "member", "project", "thread", "seen", "ask"];

/**
 * The names of arguments whose value is a secret (as the record's own list, `SECRET_FIELDS`). A command carrying one
 * is sent from memory and never kept on the device: a tab closed before it was answered loses it, and the member
 * pastes it again. Six are not in the record's list: the Vault password's `settings_token`, `recovery_key`,
 * `current_password` and `new_password`, `verify_token` (`integration.owner_step`: a token checked against its vault)
 * and `host_proof` (`integration.extension_pair`: the token of the machine this app is on).
 */
export const SECRET_ARGS: readonly string[] = ["secret", "password", "passphrase", "pasted", "caught", "token", "api_key", "refresh_token", "client_secret", "access_token", "id_token", "settings_token", "recovery_key", "current_password", "new_password", "verify_token", "host_proof"];

/** Commands whose `key` argument is a pasted key (other commands' `key` is a plain name). */
const KEYED: readonly string[] = ["account.add", "api_provider.add", "api_provider.update", "dictation.set_transcription", "tts.set_config", "sandbox_provider.add", "sandbox_provider.update", "plugin.attach", "pill_router.connect", "pill_router.update"];

/**
 * Commands that mean what they say only as they are pressed: an update of the hub and its machines started; the desktop
 * app that runs the hub updated, restarted into its update, or its restart called off, by its owner on another screen.
 * One is sent on the line there is, or one that comes within a moment (`ONLY_NOW_FOR`), and never again: not on a later
 * line, nor after a reload. Come hours late an Update or a Restart would stop whatever runs by then with nobody
 * watching, and a Cancel would be of no use. It is answered as a read is: `offline` when it never went, `the line
 * dropped` when it went and its answer was lost, so the screen that pressed it can say so.
 */
const ONLY_NOW: readonly string[] = ["fleet.update_start", "fleet.desktop_update", "fleet.desktop_restart", "fleet.desktop_cancel_restart"];
export const onlyNow = (name: string): boolean => ONLY_NOW.includes(name);

/**
 * Commands that carry a file's bytes, and an integration's own sign-in step on its machine (`integration.owner_step`,
 * and a live sign-in's start, polls, input and cancel, §15.3): each is answered once, by the hub, with what the step printed
 * (a one-time code, a QR) or a session that lives only as long as the sheet waiting on it. None is ever kept in the
 * device's outbox or sent again after a reload: a poll replayed later would read a session long gone, and a start
 * replayed would sign in again with nobody watching. An `owner_step` that finishes a sign-in, and an
 * `owner_step_input`, carry the one-time code its page showed. A hosted MCP server's sign-in run by the hub
 * (`integration.remote_mcp_oauth_*`) likewise: its start carries the member's own OAuth client secret, its finish the
 * address the vendor sent back (a one-time code), and the sign-in lives only as long as the sheet waiting on it.
 */
const KEPT_OFF: readonly string[] = [
  ...ONLY_NOW,
  "attachment.upload",
  "wiki.asset_upload",
  "picture.upload",
  "integration.owner_step",
  "integration.owner_step_start",
  "integration.owner_step_poll",
  "integration.owner_step_cancel",
  // What a live sign-in asked for (a phone number, a code, a password), or the code its page showed: it carries that,
  // and means nothing replayed.
  "integration.owner_step_input",
  // A wallet's payment method renamed or made default, and a spend request checked (Stripe Link): answered once, by
  // the hub, from the account's machine. Replayed after a reload they would act on what the member no longer sees.
  "integration.wallet_update",
  "integration.spend_check",
  "integration.remote_mcp_oauth_start",
  "integration.remote_mcp_oauth_poll",
  "integration.remote_mcp_oauth_finish",
  "integration.remote_mcp_oauth_cancel",
  // A secret lease's vault unlocked or locked, and a lease revoked (NI-P3): each acts on a vault and a lease as they
  // stand now, on the member's say-so on this device (Face ID, a passkey). Replayed after a reload, an unlock would open
  // a vault with nobody watching, and a lock or a revoke would land on a lease the member no longer sees.
  "integration.secret_lease_unlock",
  "integration.secret_lease_lock",
  "integration.secret_lease_revoke",
  // A metered session stopped or a vault locked now: replayed after a reload it would stop a session started since.
  "integration.session_stop",
  // A cloud sandbox's screen taken over or handed back: a press on what is on screen now. Replayed after a reload a
  // take over would hold an agent back with nobody at the screen.
  "integration_session.takeover",
  // The desktop a thread drives, taken over or handed back: the same, and the hub holds it for the line that asked.
  "thread.cua_takeover",
  // A metered render approved, canceled or seeded (NI-W7): answered once, by the hub. Replayed after a reload an
  // Approve would start a render (and spend) the member no longer sees waiting.
  "media_render.approve",
  "media_render.cancel",
  "media_render.upsert",
  // A View's action approved to run on its owner's machine: a yes to the action as it was shown. Replayed after a reload
  // it would answer for one the member no longer sees.
  "sidebar_page.action_approve",
  // A profile's secret read on its machine from an app signed in there (Flighty on a Mac), on the owner's one click:
  // replayed after a reload it would read the account's token again with nobody watching.
  "integration.profile_secret_import",
  // A sign-in already on a machine looked for, and used on the owner's press: replayed after a reload it would copy one
  // with nobody watching. Its cancel is of the one press it names.
  "integration.local_signin_detect",
  "integration.profile_local_signin_adopt",
  "integration.profile_local_signin_cancel",
  // A pane of Privacy & Security opened on a Mac: replayed after a reload it would open there with nobody watching.
  "integration.open_privacy_pane",
  // A profile set up from another one's sign-in, on the owner's one click: replayed after a reload it would copy the
  // secrets again, over a password the member may have typed since.
  "integration.profile_import",
  // A machine's cleanup run now, or its disk measured afresh (GC-3): each means something only as it is pressed.
  // Replayed after a reload a cleanup would delete files with nobody watching. How its cleanup is set
  // (`node.retention_configure`) is kept: it stands whenever it arrives.
  "node.gc_run",
  "node.storage_refresh",
  // A Mac's Spotlight exclusions looked at afresh: the same. Which folders are excluded (`node.spotlight_configure`) is
  // kept.
  "node.spotlight_refresh",
  // A pull request refreshed, approved, sent back or merged on its forge (NI-W2): each acts on the pull request as the
  // member sees it now (its head commit, its open ask). Replayed after a reload, a merge could land commits pushed since.
  "integration.pr_refresh",
  "integration.pr_action",
  // A web deploy's promotion asked for, or production rolled back (NI-W1): each acts on the deploy as it stands now.
  "integration.web_deploy_promote_ask",
  "integration.web_deploy_rollback",
];

/**
 * Whether a command is sent from memory only, never written to the device's outbox: one carrying a pasted secret, or a
 * file's bytes (`attachment.upload`, up to 4 MiB of base64 a piece; `wiki.asset_upload`, a wiki's picture of up to 8 MiB
 * inline; `picture.upload`, a project's icon of up to 1 MiB), which would churn the disk and could not go on after a
 * reload anyway (the upload it belongs to is gone with the page). Kept, one too large for a pill.link relay would be
 * sent again on every line after a reload.
 */
export function keptOffDevice(name: string, args: unknown): boolean {
  return KEPT_OFF.includes(name) || carriesSecret(name, args);
}

/**
 * Commands that carry a secret whatever their arguments say: a sign-in finished, an integration profile's secret set,
 * a vault secret saved (`secret.save`, VC-3: its `value` is the plain secret or a typed one's payload, a card's
 * number and CVV among them; the hub never records it, and keeps no guard against a replay), a live sign-in's prompt
 * answered (a code, or an account's own password) or the code its page showed handed over, and a password manager source added or changed (`vault.source_add`,
 * `vault.source_update`, VS-3: its `credential`, a token, a master password or a key file's passphrase, typed into the
 * wizard and sent once; kept off the device given or not). An agent's secret kept (`secret.store`, AVW-1: a thread's own
 * command, never a screen's) and what the owner does about one (`secret.restore_version`, `secret.set_owner`, each with
 * Settings' unlock while a Vault password is on) are held to the same.
 *
 * The Vault password's (VP-2): the password or the recovery key itself (`vault.password_*`, `vault.settings_unlock`,
 * `vault.unlock_for_ask`, `vault.replace_secret_for_ask` with the new login beside it), and every command that may carry Settings' unlock (`settings_token`), a password in all but
 * name while it lasts. Kept off whether it carries one or not: replayed after a reload, each would act on a vault that
 * has locked since.
 */
export const ALWAYS_SECRET: readonly string[] = [
  "account.finish_sign_in",
  "integration.profile_secret_set",
  "integration.owner_step_input",
  "secret.save",
  "secret.delete",
  "secret.set_policy",
  "secret.store",
  "secret.restore_version",
  "secret.set_owner",
  "vault.source_add",
  "vault.source_update",
  "vault.source_delete",
  "vault.source_sync",
  "vault.conflict_resolve",
  "vault.item_retake",
  "vault.lock_status",
  "vault.password_enable",
  "vault.password_change",
  "vault.password_disable",
  "vault.password_set_options",
  "vault.settings_unlock",
  "vault.settings_lock",
  "vault.unlock_for_ask",
  "vault.replace_secret_for_ask",
];

/**
 * Whether a command carries a secret: finishing a sign-in, an integration profile's secret set, an account, an API
 * provider or the workspace's pill-router (added or its key rotated), a transcription or a sandbox provider added with
 * its key, a Git account with its token, a sign-in step with the code its page showed, a hosted MCP server's sign-in
 * with the address the browser came back to, a channel with a sign-in's value (added, changed or checked), `secrets` given
 * by name (any value, an empty one too) or as a list with a pasted `value`, on any command, or any secret argument.
 */
export function carriesSecret(name: string, args: unknown): boolean {
  if (ALWAYS_SECRET.includes(name)) return true;
  if (!args || typeof args !== "object" || Array.isArray(args)) return false;
  const given = (on: Record<string, unknown>, k: string) => {
    const v = on[k];
    return v !== undefined && v !== null && v !== "";
  };
  const a = args as Record<string, unknown>;
  if (KEYED.includes(name) && given(a, "key")) return true;
  if ((name === "git_account.add" || name === "git_account.update") && given(a, "token")) return true;
  // One-time codes: the one a sign-in's page showed, and the one in the address the browser came back to.
  if (name === "integration.owner_step" && given(a, "code")) return true;
  if (name === "integration.remote_mcp_oauth_finish" && given(a, "returned_url")) return true;
  // `secrets` as values by name (`{ TOKEN: "..." }`, an integration profile's): kept off the device as soon as it names
  // one, whatever it holds.
  const secrets = a.secrets;
  if (secrets && typeof secrets === "object" && !Array.isArray(secrets) && Object.keys(secrets).length > 0) return true;
  // `secrets` as a list (a channel's added, changed or checked, and any other's): one pasted `value` among the names
  // kept is enough. `channel.check` tries pasted keys before any is kept (the channel setup wizard's Connect).
  if (Array.isArray(secrets) && secrets.some((s) => !!s && typeof s === "object" && given(s as Record<string, unknown>, "value"))) return true;
  // A `secret` part's answer (B28): the value pasted, or a saved secret named, rides in `given` on its way to the hub's
  // key store. Kept off the device either way, in a batch too (which the hub refuses).
  if (name === "ask.answer" && givesSecret(a.value)) return true;
  if (name === "ask.answer_many" && Array.isArray(a.answers) && a.answers.some((one) => !!one && typeof one === "object" && givesSecret((one as Record<string, unknown>).value))) return true;
  return SECRET_ARGS.some((k) => given(a, k));
}

/** Whether an answer's value carries a secret on its way to the hub's key store: `given` with `secret` or `saved`. */
export function givesSecret(value: unknown): boolean {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const v = value as Record<string, unknown>;
  const set = (k: string) => v[k] !== undefined && v[k] !== null && v[k] !== "";
  return v.kind === "given" && (set("secret") || set("saved"));
}

/** The keys a hub is known by, as pinned: its own (`hpk_…`), and the one it proves itself with end to end. Null: not known yet. */
export interface HubKeys {
  hub: string | null;
  e2e: string | null;
}

/** The keys as the device kept them, or none for what is not in that shape: then nothing says which hub it was. */
export function hubKeysOf(kept: unknown): HubKeys | undefined {
  if (!kept || typeof kept !== "object") return undefined;
  const { hub, e2e } = kept as Record<string, unknown>;
  const key = (k: unknown): k is string | null => k === null || typeof k === "string";
  return key(hub) && key(e2e) ? { hub, e2e } : undefined;
}

export interface Waiting {
  /** Its order of making. */
  n: number;
  id: string;
  name: string;
  args: Json;
  expect?: Array<{ row: { kind: string; id: string }; rev: number }>;
  made: number;
  /** The hub it was made for: one that carries a secret goes to no other. Left out by a version from before this was kept. */
  madeFor?: HubKeys;
}

/** What the first read gives. */
export interface First {
  member: string | null;
  have: Have;
  /** The last piece of each run held, the most lately touched first: the runs themselves are read when needed (`loadRuns`). */
  tails: Record<string, number>;
  rows: Array<[string, string, Row]>;
  outbox: Waiting[];
  /** The rows of each `FIRST` kind with a delta on the device (the other kinds' come with `loadRest`). */
  deltas: Map<string, Set<string>>;
  /** Threads whose row is held cut to what a list draws. */
  slim: string[];
  /** The way to this hub that last answered (`MultiLine`), dialled first and at once. */
  route?: LastRoute | null;
  /** The copy was kept by an engine started with `workingSet`: one started otherwise does not build on it. */
  workingSet?: boolean;
  /** What the copy holds is a working set (the hub said `working_set`), not every row: one taken from a hub without it does not build on it. */
  partial?: boolean;
  /** How many threads the last whole catch-up of a working set sent: what the copy may grow from. */
  wsSeedThreads?: number;
  /**
   * The copy's jobs are a working set's (the hub said `working_set_jobs`): true, or false when the hub last welcomed
   * from did not say so. Left out: kept by a client from before it, whose copy may hold every job and thread ever made.
   */
  wsJobsBounded?: boolean;
  /** The copy was taken from a hub whose working set holds every task stuck or on a member (`OVERVIEW2_FEATURE`). */
  wsFlagged?: boolean;
  /** How many jobs the last whole catch-up of a working set sent, and how many the copy held when last saved. */
  wsSeedJobs?: number;
  jobsKept?: number;
  /** How many open items each project had in no outcome, as the hub last said (`other_item_counts`). Left out: it did not. */
  otherItemCounts?: Record<string, number>;
}

/** What the second read gives. */
export interface Rest {
  rows: Array<[string, string, Row]>;
  /** The rows of each kind read now with a delta on the device. */
  deltas?: Map<string, Set<string>>;
  /** Runs, from a disk that reads them all at the start (`IdbDisk` reads them one by one, `loadRuns`). */
  runs?: Run[];
}

export interface Delta {
  /** Kinds whose rows are written whole, their deltas dropped: the rows themselves, turned into text a chunk at a time as they are written. */
  wholes: Array<[string, readonly Row[]]>;
  /** Kinds that hold nothing now: base and deltas dropped. */
  emptied: string[];
  /** Deltas: a row as it is now, or undefined for a row gone. */
  rows: Map<Place, Row | undefined>;
  have: Have | null;
  member?: string;
  tails?: Record<string, number>;
  /** Threads whose row is held cut, when that changed. */
  slim?: string[];
  runs: Run[];
  runsGone: string[];
  /** Kept with `have`: the mode the copy was saved in (`First.workingSet`, `First.partial`). */
  workingSet?: boolean;
  partial?: boolean;
  /** Null: no longer known (a whole catch-up began), taken off the device. */
  wsSeedThreads?: number | null;
  wsJobsBounded?: boolean;
  wsFlagged?: boolean;
  wsSeedJobs?: number | null;
  jobsKept?: number;
  /** Null: not known (a hub that does not say them), taken off the device. */
  otherItemCounts?: Record<string, number> | null;
  /**
   * With a whole save: the commands waiting, written in place of those on the device, in the same transaction. A
   * database deleted or evicted under the page (`IdbDisk` refuses the next delta, so the engine saves whole) holds
   * none of the commands written to it before; without this, a relaunch would never send them.
   */
  outbox?: Waiting[];
}

/**
 * Where the copy is kept. The browser's database, or nothing. Every tab of
 * a browser opens the same database; one writes to it at a time (the engine
 * holds a lock named after `name`).
 */
export interface Disk {
  /** The database's name: the writer's lock is named after it. None: nothing is shared. */
  readonly name?: string;
  loadFirst(): Promise<First | null>;
  /** After `loadFirst`: the rest. */
  loadRest(): Promise<Rest>;
  /** The runs of these threads, as the last save left them (a thread with none is left out). */
  loadRuns?(threads: string[]): Promise<Run[]>;
  /** Keeps the way to the hub that last answered. */
  saveRoute?(route: LastRoute): Promise<void>;
  save(delta: Delta): Promise<void>;
  putCommand(command: Waiting): Promise<void>;
  dropCommand(n: number): Promise<void>;
  /** The commands waiting on the device, as the last writer left them. */
  loadOutbox(): Promise<Waiting[]>;
  /** Writes the commands waiting, in place of those there. */
  replaceOutbox(commands: Waiting[]): Promise<void>;
  /** Forget everything: another workspace, or the device was signed out. */
  clear(): Promise<void>;
  /** Holds nothing open until it is next used, which opens it again. */
  letGo?(): void;
  /** Closes it for good: every use after fails. */
  close(): void;
}

/** A disk that keeps nothing. */
export class NoDisk implements Disk {
  async loadFirst() {
    return null;
  }
  async loadRest() {
    return { rows: [], runs: [] };
  }
  async loadRuns() {
    return [];
  }
  async saveRoute() {}
  async save() {}
  async putCommand() {}
  async dropCommand() {}
  async loadOutbox() {
    return [];
  }
  async replaceOutbox() {}
  async clear() {}
  close() {}
}

/** A kind's deltas are folded into its base past this many. */
export function deltaMost(rowsOfKind: number): number {
  return Math.max(256, Math.ceil(rowsOfKind / 8));
}

const VERSION = 2;

/**
 * The kinds each collection held when the copy was saved, kept in the `have`
 * record itself (`held`), so the revisions and what they cover are written
 * as one. A copy saved while a collection held fewer kinds never took the
 * rows of the ones added since, though its revision passed them: that
 * collection is caught up from nothing, and the rest of the copy, and the
 * commands waiting, are kept.
 */
const HELD: Record<Collection, string> = Object.fromEntries(COLLECTIONS.map((c) => [c, KINDS[c].join(",")])) as Record<Collection, string>;

/**
 * What a copy saved before `held` was kept held: the kinds of today, but for
 * `plugin` in core, the one added since. So a copy from then catches up core
 * from nothing, and keeps its open threads and its threads.
 */
const BEFORE_HELD: Record<Collection, string> = { ...HELD, core: KINDS.core.filter((k) => k !== "plugin").join(",") };

/** The `have` record as saved: the revisions, the kinds they cover, and (`CHUNKED_HAVE`) how many chunks each kind's base is in. */
export type HaveSaved = Have & { held?: Partial<Record<Collection, string>>; chunks?: Record<string, number> };

/** The revisions of a saved `have`, each collection whose kinds changed since it was saved from nothing. */
export function caughtUpFor(saved: HaveSaved): Have {
  const held = saved.held ?? BEFORE_HELD;
  const out: Have = { core: saved.core, open: saved.open, threads: saved.threads };
  for (const c of COLLECTIONS) if (held[c] !== HELD[c]) out[c] = 0;
  return out;
}

const STORES = ["base", "rows", "meta", "runs", "outbox"];

/**
 * How long opening the device's database may take. A browser can leave an open pending for good (another tab's old
 * connection that never steps aside, a database process wedged after the app was put away on iOS): past this, the open
 * fails, so the start goes on without the copy rather than wait on it ("Connecting…" for good). Time that ran out while
 * the page was frozen (`FREEZE_OVERSHOOT_MS`) is given again, once for each open.
 */
export const OPEN_TIMEOUT_MS = 5_000;
/**
 * How long the launch's read (`loadFirst`) may go without getting anywhere (opened, a record or a store read) before the
 * start goes on without the copy. One that keeps getting somewhere may take longer, to `LOAD_FIRST_MOST_MS` in all.
 */
export const LOAD_FIRST_TIMEOUT_MS = 8_000;
/**
 * The most the launch's read may take in all, however steadily it gets on: the engine is ready only after it, and
 * `Pill.start` ends a worker whose engine is not ready within `START_TIMEOUT_MS`, which this stays under.
 */
export const LOAD_FIRST_MOST_MS = 10_000;
/** The least the worker gives the launch's read, however little of the start its own load left: enough for a healthy copy. */
export const LOAD_FIRST_MIN_MS = 500;
/**
 * How long the second read (`loadRest`) may go without getting anywhere: as long as the first. Past it the engine takes
 * the copy whole from the hub, rather than say "Syncing" for good.
 */
export const LOAD_REST_TIMEOUT_MS = LOAD_FIRST_TIMEOUT_MS;
/** How long a read of threads' runs (`loadRuns`) may go without getting anywhere before they are drawn from the hub alone. */
export const LOAD_RUNS_TIMEOUT_MS = 8_000;
/**
 * The most a read after the launch's may take in all, however steadily it gets on: this many times what it may go
 * without. A slow device's copy is read to its end, not taken from the hub again at every launch.
 */
export const LOAD_MOST_STALLS = 8;
/**
 * An open's or a read's timer that runs this much later than it was set for was held up with the whole page (a tab
 * frozen in the background), not by the database: what the database answered meanwhile is still to be heard. Longer than
 * a busy worker holds a timer up.
 */
export const FREEZE_OVERSHOOT_MS = 1_000;

/** Waits bounded by this disk (`IdbDisk`): left out, the defaults above. Tests make them short. */
export interface IdbDiskOptions {
  openTimeoutMs?: number;
  loadFirstTimeoutMs?: number;
  /**
   * The most the launch's read may take in all, when less is left of the start than `LOAD_FIRST_MOST_MS`: it holds even
   * under `loadFirstTimeoutMs`, and at 0 the read fails at once.
   */
  loadFirstMostMs?: number;
  loadRestTimeoutMs?: number;
  loadRunsTimeoutMs?: number;
  /** About how many characters of JSON one record of a base holds (`CHUNK_CHARS`). */
  chunkChars?: number;
}

/**
 * The database did not answer in time (`OPEN_TIMEOUT_MS`, `LOAD_FIRST_TIMEOUT_MS`, `LOAD_REST_TIMEOUT_MS`,
 * `LOAD_RUNS_TIMEOUT_MS`): opening again at once would wait as long again.
 */
export class DiskTimeout extends Error {
  constructor(message: string) {
    super(message);
    this.name = "DiskTimeout";
  }
}

/** A bounded read (`IdbDisk.bounded`): when it last got somewhere, and what to end once it is given up. */
class Watch {
  /** Given up: it opens nothing, begins nothing and tries nothing again. */
  over = false;
  last = performance.now();
  private tx: IDBTransaction | null = null;

  readonly progress = (): void => {
    this.last = performance.now();
  };

  /** Fails a read given up while it waited. */
  check(): void {
    if (this.over) throw new Error("the read was given up");
  }

  /** The read's transaction, ended with it. */
  begin(db: IDBDatabase, stores: string | string[]): IDBTransaction {
    this.tx = db.transaction(stores, "readonly");
    this.progress();
    return this.tx;
  }

  /** What a store read of it answers. */
  async done(req: IDBRequest): Promise<unknown> {
    const got = await done(req);
    this.progress();
    return got;
  }

  /** Gives the read up. Its transaction is ended, so no save waits behind it. */
  giveUp(): void {
    this.over = true;
    try {
      this.tx?.abort();
    } catch {
      /* already over */
    }
  }
}

function done(req: IDBRequest): Promise<unknown> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

/**
 * Every read of one readonly transaction, as `Promise.all` of them: rejected the moment the transaction aborts or
 * fails, even with a read that never says so itself (a browser that aborts without failing each request).
 */
function readAll(tx: IDBTransaction, reads: Array<Promise<unknown>>): Promise<unknown[]> {
  const cut = new Promise<never>((_, reject) => {
    tx.onabort = () => reject(tx.error ?? new Error("the read was cut short"));
    tx.onerror = () => reject(tx.error ?? new Error("the read failed"));
  });
  return Promise.race([Promise.all(reads), cut]);
}

function finished(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error ?? new Error("the save was cut short"));
  });
}

/**
 * Whether an error says the connection was closed under the page: `InvalidStateError` (a transaction on a closed
 * connection), or Safari's `UnknownError` when its database process was lost.
 */
export function connectionLost(e: unknown): boolean {
  if (!e || typeof e !== "object") return false;
  const { name, message } = e as { name?: unknown; message?: unknown };
  if (name === "InvalidStateError") return true;
  return name === "UnknownError" && /connection|lost|closed/i.test(typeof message === "string" ? message : "");
}

function range(kind: string): IDBKeyRange {
  return IDBKeyRange.bound(kind + SEP, kind + SEP + "\uffff");
}

/** About how many characters of JSON one record of a base holds: a row larger than this is a record of its own. */
export const CHUNK_CHARS = 1_500_000;

/** Where the revisions are kept while any base is in chunks, in place of `have` and `wsHave`. */
const CHUNKED_HAVE = "chunkedHave";

/** The key of a base's `n`th chunk. */
export function chunkKey(kind: string, n: number): string {
  return kind + SEP + String(n).padStart(4, "0");
}

/**
 * The keys a kind's base is kept under: the kind itself, and its chunks'. Never another kind's, one whose name starts
 * with this one's (`item`, `item_thing`) either: `SEP` sorts before every character a kind's name holds.
 */
export function baseRange(kind: string): IDBKeyRange {
  return IDBKeyRange.bound(kind, kind + SEP + "\uffff");
}

/** The JSON of `rows` as arrays of about `most` characters each, made one at a time: nothing for no rows. */
export function* chunksOf(rows: Iterable<Row>, most: number): Generator<string> {
  let texts: string[] = [];
  let size = 0;
  for (const row of rows) {
    const text = JSON.stringify(row);
    if (texts.length && size + text.length > most) {
      yield `[${texts.join(",")}]`;
      texts = [];
      size = 0;
    }
    texts.push(text);
    size += text.length + 1;
  }
  if (texts.length) yield `[${texts.join(",")}]`;
}

/** The base of each kind read, one record at a time: as one record, and as chunks. */
type Bases = Map<string, { whole?: Row[]; chunks: Row[] }>;

/** Reads the bases in `keys` into `into` through a cursor: each record's text is parsed and let go before the next. */
function readBases(base: IDBObjectStore, keys: IDBKeyRange, into: Bases, progress: () => void): Promise<void> {
  return new Promise((resolve, reject) => {
    const req = base.openCursor(keys);
    req.onerror = () => reject(req.error);
    req.onsuccess = () => {
      const at = req.result;
      if (!at) return resolve();
      try {
        const key = String(at.key);
        const sep = key.indexOf(SEP);
        const kind = sep < 0 ? key : key.slice(0, sep);
        let of = into.get(kind);
        if (!of) into.set(kind, (of = { chunks: [] }));
        const rows = JSON.parse(at.value as string) as Row[];
        if (sep < 0) of.whole = rows;
        else for (const row of rows) of.chunks.push(row);
        at.continue();
        // Said once it is parsed: a large record's own parsing is not time without progress.
        progress();
      } catch (e) {
        reject(e);
      }
    };
  });
}

/**
 * A kind's base as it stands: its one record, else its chunks. Both are there, or chunks an older client (which knows
 * none) left behind (`stale`), only when that client wrote after this one: what it wrote stands.
 */
function baseOf(bases: Bases, kind: string, stale: boolean): Row[] | undefined {
  const of = bases.get(kind);
  return of?.whole ?? (stale || !of?.chunks.length ? undefined : of.chunks);
}

/** Revisions kept under `CHUNKED_HAVE` beside the older names: an older client took the copy afresh since, and wrote it over. */
function chunksStale(chunked: unknown, have: unknown, wsHave: unknown): boolean {
  return chunked !== undefined && (have !== undefined || wsHave !== undefined);
}

/** How many chunks each kind's base is in, by the keys of the bases store. */
function chunkCounts(keys: Iterable<string>): Record<string, number> {
  const out: Record<string, number> = {};
  for (const key of keys) {
    const sep = key.indexOf(SEP);
    if (sep >= 0) out[key.slice(0, sep)] = (out[key.slice(0, sep)] ?? 0) + 1;
  }
  return out;
}

/**
 * Revisions kept over bases in chunks, as far as the chunks there now (`keys`, of the bases store) bear them out. One
 * missing: an older client saved since, and said no revisions. It takes every chunk away in that save, and may have
 * written the first rows of any collection over what was there: so no collection's revision stands, not only that of
 * the kinds in chunks, and everything is taken afresh. What rows are left are drawn until then.
 */
function vouched(have: HaveSaved, keys: readonly string[]): HaveSaved {
  const there = new Set(keys);
  const whole = have.chunks !== undefined && Object.entries(have.chunks).every(([kind, count]) => Array.from({ length: count }, (_, n) => chunkKey(kind, n)).every((key) => there.has(key)));
  return whole ? have : { ...have, core: 0, open: 0, threads: 0 };
}

/** The key ranges outside the closed intervals `held` (none of which overlap). */
function outside(held: Array<readonly [string, string]>): IDBKeyRange[] {
  const sorted = [...held].sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
  if (sorted.length === 0) return [IDBKeyRange.lowerBound("")];
  const out: IDBKeyRange[] = [IDBKeyRange.upperBound(sorted[0]![0], true)];
  for (let i = 0; i + 1 < sorted.length; i++) {
    const from = sorted[i]![1];
    const to = sorted[i + 1]![0];
    if (from < to) out.push(IDBKeyRange.bound(from, to, true, true));
  }
  out.push(IDBKeyRange.lowerBound(sorted[sorted.length - 1]![1], true));
  return out;
}

/** The key ranges of the deltas store outside every `first` kind's: the deltas the second read takes. */
export function restDeltaRanges(first: readonly string[] = FIRST): IDBKeyRange[] {
  return outside(first.map((kind) => [kind + SEP, kind + SEP + "\uffff"] as const));
}

/** The key ranges of the bases store but the `first` kinds' own (their chunks' too): the bases the second read takes. */
export function restBaseRanges(first: readonly string[] = FIRST): IDBKeyRange[] {
  return outside(first.map((kind) => [kind, kind + SEP + "\uffff"] as const));
}

/** Deltas read as keys and values, by kind. */
function deltasOf(keys: string[], values: Array<Row | null>, into: Map<string, Map<string, Row | null>>) {
  for (let i = 0; i < keys.length; i++) {
    const [kind, key] = splitPlace(keys[i]!);
    let of = into.get(kind);
    if (!of) into.set(kind, (of = new Map()));
    of.set(key, values[i] ?? null);
  }
}

function deltaKeys(deltas: Map<string, Map<string, Row | null>>): Map<string, Set<string>> {
  return new Map([...deltas].map(([kind, of]) => [kind, new Set(of.keys())]));
}

/** A kind's base and its deltas, as rows. */
function rowsOf(kind: string, base: Row[] | undefined, deltas: Map<string, Row | null> | undefined, out: Array<[string, string, Row]>) {
  const rows = new Map<string, Row>();
  for (const row of base ?? []) rows.set(keyOf(kind, row), row);
  for (const [key, row] of deltas ?? []) {
    if (row === null) rows.delete(key);
    else rows.set(key, row);
  }
  for (const [key, row] of rows) out.push([kind, key, row]);
}

export class IdbDisk implements Disk {
  /** The connection: opened when first needed, and again after the browser closed it (`open`). */
  private db: Promise<IDBDatabase> | null = null;
  private readonly factory: IDBFactory;
  /** A connection was open once: a database made afresh after it was deleted or evicted under the page. */
  private hadConnection = false;
  /** The database was made afresh under this disk: the next save refuses, so the engine writes whole. */
  private wiped = false;
  /** `close` was called: nothing opens again. */
  private closed = false;
  private readonly openTimeoutMs: number;
  private readonly loadFirstTimeoutMs: number;
  private readonly loadFirstMostMs: number | undefined;
  private readonly loadRestTimeoutMs: number;
  private readonly loadRunsTimeoutMs: number;
  private readonly chunkChars: number;

  readonly name: string;

  /** `name`: one database for each hub and device. */
  constructor(name: string, factory: IDBFactory = indexedDB, opts: IdbDiskOptions = {}) {
    this.name = name;
    this.factory = factory;
    this.openTimeoutMs = opts.openTimeoutMs ?? OPEN_TIMEOUT_MS;
    this.loadFirstTimeoutMs = opts.loadFirstTimeoutMs ?? LOAD_FIRST_TIMEOUT_MS;
    this.loadFirstMostMs = Number.isFinite(opts.loadFirstMostMs) ? opts.loadFirstMostMs : undefined;
    this.loadRestTimeoutMs = opts.loadRestTimeoutMs ?? LOAD_REST_TIMEOUT_MS;
    this.loadRunsTimeoutMs = opts.loadRunsTimeoutMs ?? LOAD_RUNS_TIMEOUT_MS;
    this.chunkChars = opts.chunkChars ?? CHUNK_CHARS;
    // Opened at once, as the first read follows. If this open fails, that read opens once more (`withDb`).
    this.open().catch(() => {});
  }

  /** The connection open now, or one being opened. One closed under the page, or that failed to open, is let go, so the next call opens afresh. */
  private open(): Promise<IDBDatabase> {
    if (this.closed) return Promise.reject(new Error("the device's database was closed"));
    if (this.db) return this.db;
    const pending: Promise<IDBDatabase> = new Promise((resolve, reject) => {
      // Settled once: by the open, its failure, a tab that blocks it, or the time it may take.
      let settled = false;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const fail = (e: unknown) => {
        if (settled) return;
        settled = true;
        if (timer !== undefined) clearTimeout(timer);
        reject(e);
      };
      const open = this.factory.open(`pill-sync:${this.name}`, VERSION);
      if (this.openTimeoutMs > 0 && Number.isFinite(this.openTimeoutMs)) {
        let thawed = false;
        let setFor = 0;
        const lookIn = () => {
          setFor = performance.now() + this.openTimeoutMs;
          timer = setTimeout(look, this.openTimeoutMs);
        };
        const look = () => {
          // Frozen with the page: the open may have been answered meanwhile, and is heard only after this. Its time is
          // given again, once. A read waiting on it keeps its own bound (`bounded`): the launch's never passes its most.
          if (!thawed && performance.now() - setFor >= FREEZE_OVERSHOOT_MS) {
            thawed = true;
            return lookIn();
          }
          fail(new DiskTimeout(`opening the device's database took longer than ${this.openTimeoutMs} ms`));
        };
        lookIn();
      }
      open.onupgradeneeded = (event: IDBVersionChangeEvent) => {
        // Made afresh after this disk had it open: deleted or evicted under the page.
        if (this.hadConnection && event.oldVersion === 0) this.wiped = true;
        // An older layout is not read: the copy is caught up from nothing.
        const db = open.result;
        for (const store of [...db.objectStoreNames]) db.deleteObjectStore(store);
        for (const store of STORES) db.createObjectStore(store);
      };
      open.onsuccess = () => {
        const db = open.result;
        // Opened after it was given up (timed out, blocked): closed at once, so no connection is left open unheld.
        if (settled) {
          try {
            db.close();
          } catch {
            /* already closed */
          }
          return;
        }
        settled = true;
        if (timer !== undefined) clearTimeout(timer);
        this.hadConnection = true;
        // Closed by the browser (the page put away, storage cleared): the next call opens again.
        db.onclose = () => {
          if (this.db === pending) this.db = null;
        };
        // Another tab opens a newer layout: this one steps aside rather than block it.
        db.onversionchange = () => {
          db.close();
          if (this.db === pending) this.db = null;
        };
        resolve(db);
      };
      open.onerror = () => fail(open.error ?? new Error("the device's database would not open"));
      // Another tab holds an older layout open and does not step aside: given up now, not waited on. Should it step
      // aside later, the open lands and is closed (above); the next use opens afresh.
      open.onblocked = () => fail(new Error("the device's database is held open by another tab"));
    });
    this.db = pending;
    pending.catch(() => {
      if (this.db === pending) this.db = null;
    });
    return pending;
  }

  /**
   * Runs `fn` on the connection. A connection that failed to open is opened once more. One closed under `fn` (its
   * error says so, or the connection was let go meanwhile) is opened again and `fn` tried once more: every use is one
   * transaction, all or nothing, so trying again is safe. Callers that meet the same closed connection share one new
   * one. After `close`, every call fails. A read given up (`watch`) is not begun, nor tried again: a connection that
   * opens for it later was let go with it (`letGo`).
   */
  private async withDb<T>(fn: (db: IDBDatabase) => Promise<T>, watch?: Watch): Promise<T> {
    let pending = this.open();
    let db: IDBDatabase;
    try {
      db = await pending;
    } catch (e) {
      // An open that ran out of time is not tried again at once: it would wait as long again.
      if (e instanceof DiskTimeout) throw e;
      watch?.check();
      pending = this.open();
      db = await pending;
    }
    watch?.check();
    watch?.progress();
    try {
      return await fn(db);
    } catch (e) {
      if (this.closed || watch?.over) throw e;
      if (this.db === pending && !connectionLost(e)) throw e;
      if (this.db === pending) this.db = null;
      try {
        db.close();
      } catch {
        /* already closed */
      }
      const again = await this.open();
      watch?.check();
      watch?.progress();
      return fn(again);
    }
  }

  /**
   * Bounded (`LOAD_FIRST_TIMEOUT_MS`, opening included): a database that stops answering fails the read, and
   * its connection is let go so the next use opens afresh. The engine starts without the copy then (`Engine.start`),
   * and dials: the hub's catch-up draws the screen, and the device's outbox is read again later (`tryAdopt`).
   */
  loadFirst(): Promise<First | null> {
    const ms = this.loadFirstTimeoutMs;
    const given = this.loadFirstMostMs;
    const most = given === undefined ? Math.max(ms, Math.min(ms * LOAD_MOST_STALLS, LOAD_FIRST_MOST_MS)) : Math.max(0, Math.min(ms * LOAD_MOST_STALLS, given));
    // Never past its most, a frozen page or not: the page's own wait for the start goes on.
    return this.bounded((watch) => this.readFirst(watch), ms, "reading the device's copy", { most, extend: false });
  }

  /**
   * `read`, failed once `ms` pass without its getting anywhere (`Watch.progress`), or `most` in all. It is given up
   * then: its transaction is ended, it is not tried again, and its connection is let go so the next use opens afresh.
   * Once in a read, time run out while the page was frozen (`FREEZE_OVERSHOOT_MS`) is given again: `ms` more to get
   * somewhere, past `most` too with `extend`. No bound when `ms` is not a positive number.
   */
  private async bounded<T>(read: (watch: Watch) => Promise<T>, ms: number, what: string, { most = ms * LOAD_MOST_STALLS, extend = true } = {}): Promise<T> {
    const isBounded = ms > 0 && Number.isFinite(ms);
    // Nothing is begun, and the connection is kept: no read hangs on it, and the next use needs it.
    if (isBounded && most <= 0) throw new DiskTimeout(`no time was left for ${what}`);
    const watch = new Watch();
    const reading = read(watch);
    if (!isBounded) return reading;
    let end = watch.last + most;
    let thawed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<never>((_, reject) => {
      // One timer at a time, set again for what is left when the read got somewhere since: none is made per record.
      let setFor = 0;
      const lookIn = (wait: number) => {
        setFor = performance.now() + wait;
        timer = setTimeout(look, wait);
      };
      const due = () => Math.min(watch.last + ms, end);
      const look = () => {
        const at = performance.now();
        if (at >= due() && !thawed && at - setFor >= FREEZE_OVERSHOOT_MS) {
          thawed = true;
          watch.last = at;
          if (extend) end = Math.max(end, at + ms);
        }
        if (at < due()) return lookIn(Math.ceil(due() - at));
        reject(new DiskTimeout(at >= watch.last + ms ? `${what} got nowhere for ${ms} ms` : `${what} took longer than ${most} ms`));
        watch.giveUp();
      };
      lookIn(Math.min(ms, most));
    });
    try {
      // The race hears both: a read that fails after it was given up is no rejection nobody hears.
      return await Promise.race([reading, late]);
    } catch (e) {
      if (e instanceof DiskTimeout) this.letGo();
      throw e;
    } finally {
      clearTimeout(timer);
    }
  }

  /** Lets go of the connection held now, or being opened (closed once it opens): the next use opens afresh. */
  letGo(): void {
    const db = this.db;
    if (!db) return;
    this.db = null;
    void db.then(
      (db) => {
        try {
          db.close();
        } catch {
          /* already closed */
        }
      },
      () => {},
    );
  }

  private readFirst(watch: Watch): Promise<First | null> {
    return this.withDb(async (db) => {
      const tx = watch.begin(db, STORES);
      const base = tx.objectStore("base");
      const deltaStore = tx.objectStore("rows");
      const meta = tx.objectStore("meta");
      // Only the `FIRST` kinds' deltas, by key range: the other kinds' are the second read's, and read only there.
      const bases: Bases = new Map();
      const [baseKeys, chunkedKept, fullHave, member, tails, slim, route, workingSet, partialKept, wsHave, wsSeedThreads, wsJobsBounded, wsFlagged, wsSeedJobs, jobsKept, otherItemCounts, outbox, anyDelta, ...read] = (await readAll(tx, [
        watch.done(base.getAllKeys()),
        watch.done(meta.get(CHUNKED_HAVE)),
        watch.done(meta.get("have")),
        watch.done(meta.get("member")),
        watch.done(meta.get("tails")),
        watch.done(meta.get("slim")),
        watch.done(meta.get("route")),
        watch.done(meta.get("workingSet")),
        watch.done(meta.get("partial")),
        watch.done(meta.get("wsHave")),
        watch.done(meta.get("wsSeedThreads")),
        watch.done(meta.get("wsJobsBounded")),
        watch.done(meta.get("wsFlagged")),
        watch.done(meta.get("wsSeedJobs")),
        watch.done(meta.get("jobsKept")),
        watch.done(meta.get("otherItemCounts")),
        watch.done(tx.objectStore("outbox").getAll()),
        watch.done(deltaStore.getAllKeys(null, 1)),
        ...FIRST.flatMap((kind) => [watch.done(deltaStore.getAllKeys(range(kind))), watch.done(deltaStore.getAll(range(kind)))]),
        ...FIRST.map((kind) => readBases(base, baseRange(kind), bases, watch.progress)),
      ])) as [string[], HaveSaved | undefined, HaveSaved | undefined, string | undefined, Record<string, number> | undefined, string[] | undefined, LastRoute | undefined, boolean | undefined, boolean | undefined, HaveSaved | undefined, number | undefined, boolean | undefined, boolean | undefined, number | undefined, number | undefined, Record<string, number> | undefined, Waiting[], string[], ...unknown[]];
      const chunkedHave = chunkedKept && vouched(chunkedKept, baseKeys);
      const stale = chunksStale(chunkedHave, fullHave, wsHave);
      // A working set's revisions are kept apart (`wsHave`): a client from before working sets finds none, and takes
      // everything afresh rather than build on a copy that is not every row. Both kept: such a client wrote `have`
      // after a rollback, over every row; that copy is every row again, and is built on as one. The same of one kept in
      // chunks (`CHUNKED_HAVE`).
      const partial = partialKept === true && !(fullHave !== undefined && (wsHave !== undefined || chunkedHave !== undefined));
      const have = (stale ? undefined : chunkedHave) ?? (partial ? (wsHave ?? fullHave) : fullHave);
      if (!have && anyDelta.length === 0 && outbox.length === 0 && bases.size === 0) return null;
      const deltas = new Map<string, Map<string, Row | null>>();
      FIRST.forEach((_, n) => deltasOf(read[2 * n] as string[], read[2 * n + 1] as Array<Row | null>, deltas));
      const rows: Array<[string, string, Row]> = [];
      for (const kind of FIRST) {
        rowsOf(kind, baseOf(bases, kind, stale), deltas.get(kind), rows);
        bases.delete(kind);
      }
      outbox.sort((a, b) => a.n - b.n);
      return {
        member: member ?? null,
        have: have ? caughtUpFor(have) : { core: 0, open: 0, threads: 0 },
        tails: tails ?? {},
        rows,
        outbox,
        deltas: deltaKeys(deltas),
        slim: slim ?? [],
        route: isLastRoute(route) ? route : null,
        workingSet: workingSet === true,
        partial,
        ...(typeof wsSeedThreads === "number" ? { wsSeedThreads } : {}),
        // What an older client wrote over is not what these say.
        ...(typeof wsJobsBounded === "boolean" && !stale ? { wsJobsBounded } : {}),
        ...(typeof wsFlagged === "boolean" && !stale ? { wsFlagged } : {}),
        ...(typeof wsSeedJobs === "number" && !stale ? { wsSeedJobs } : {}),
        ...(typeof jobsKept === "number" && !stale ? { jobsKept } : {}),
        ...(otherItemCounts && typeof otherItemCounts === "object" && !stale ? { otherItemCounts } : {}),
      };
    }, watch);
  }

  /** Bounded as `loadFirst` is (`LOAD_REST_TIMEOUT_MS`): one that fails has the engine take the copy whole (`Engine.readRest`). */
  loadRest(): Promise<Rest> {
    return this.bounded((watch) => this.readRest(watch), this.loadRestTimeoutMs, "reading the rest of the device's copy");
  }

  private readRest(watch: Watch): Promise<Rest> {
    return this.withDb(async (db) => {
      const tx = watch.begin(db, ["base", "rows", "meta"]);
      const base = tx.objectStore("base");
      const deltaStore = tx.objectStore("rows");
      const meta = tx.objectStore("meta");
      // Only the bases and deltas outside the `FIRST` kinds, by key range: the thread index's base, large as any, is
      // never read twice. The bases a record at a time, never the text of every one at once.
      const bases: Bases = new Map();
      const ranges = restDeltaRanges();
      const [chunkedHave, fullHave, wsHave, ...read] = await readAll(tx, [
        watch.done(meta.get(CHUNKED_HAVE)),
        watch.done(meta.get("have")),
        watch.done(meta.get("wsHave")),
        ...ranges.flatMap((r) => [watch.done(deltaStore.getAllKeys(r)), watch.done(deltaStore.getAll(r))]),
        ...restBaseRanges().map((r) => readBases(base, r, bases, watch.progress)),
      ]);
      const stale = chunksStale(chunkedHave, fullHave, wsHave);
      const deltas = new Map<string, Map<string, Row | null>>();
      ranges.forEach((_, n) => deltasOf(read[2 * n] as string[], read[2 * n + 1] as Array<Row | null>, deltas));
      const rows: Array<[string, string, Row]> = [];
      for (const kind of [...new Set([...bases.keys(), ...deltas.keys()])]) {
        rowsOf(kind, baseOf(bases, kind, stale), deltas.get(kind), rows);
        bases.delete(kind);
      }
      return { rows, deltas: deltaKeys(deltas) };
    }, watch);
  }

  /** Bounded as `loadFirst` is (`LOAD_RUNS_TIMEOUT_MS`): a thread is not drawn while its run is being read. */
  async loadRuns(threads: string[]): Promise<Run[]> {
    if (threads.length === 0) return [];
    const read = (watch: Watch) =>
      this.withDb(async (db) => {
        const tx = watch.begin(db, "runs");
        const runs = tx.objectStore("runs");
        const got = (await readAll(tx, threads.map((t) => watch.done(runs.get(t))))) as Array<Run | undefined>;
        return got.filter((r): r is Run => r !== undefined);
      }, watch);
    return this.bounded(read, this.loadRunsTimeoutMs, "reading threads from the device");
  }

  async saveRoute(route: LastRoute): Promise<void> {
    return this.withDb(async (db) => {
      const tx = db.transaction("meta", "readwrite");
      tx.objectStore("meta").put(route, "route");
      await finished(tx);
    });
  }

  async save(delta: Delta): Promise<void> {
    return this.withDb(async (db) => {
      if (this.wiped) {
        // The database was made afresh under this disk: a delta written now would say revisions over rows it lacks.
        this.wiped = false;
        throw new Error("the device's database was made afresh: the copy is saved whole next");
      }
      const tx = db.transaction(delta.outbox ? ["base", "rows", "meta", "runs", "outbox"] : ["base", "rows", "meta", "runs"], "readwrite");
      const saved = finished(tx);
      // Awaited below; said here too, so a save cut short while a chunk is being written is never a rejection nobody hears.
      saved.catch(() => {});
      try {
        await this.write(tx, delta);
      } catch (e) {
        // Nothing of it is kept: cut short already (its own reason is the one to say), or here.
        try {
          tx.abort();
        } catch {
          await saved;
        }
        throw e;
      }
      await saved;
    });
  }

  /** Writes a save in its transaction `tx`: all of it is kept, or nothing. */
  private async write(tx: IDBTransaction, delta: Delta): Promise<void> {
    const base = tx.objectStore("base");
    const rows = tx.objectStore("rows");
    const meta = tx.objectStore("meta");
    const [baseKeys, chunkedKept, fullHave, wsHave] = (await Promise.all([
      done(base.getAllKeys()),
      done(meta.get(CHUNKED_HAVE)),
      done(meta.get("have")),
      done(meta.get("wsHave")),
    ])) as [string[], HaveSaved | undefined, HaveSaved | undefined, HaveSaved | undefined];
    // As the launch read them: counts written below over chunks gone missing must not make the old revisions whole again.
    const chunkedHave = chunkedKept && vouched(chunkedKept, baseKeys);
    const chunked = new Set(baseKeys.filter((key) => key.includes(SEP)));
    const stale = chunksStale(chunkedHave, fullHave, wsHave);
    if (stale) {
      for (const key of chunked) base.delete(key);
      chunked.clear();
    }
    const drop = (kind: string) => {
      base.delete(baseRange(kind));
      rows.delete(range(kind));
      for (const key of chunked) if (key.startsWith(kind + SEP)) chunked.delete(key);
    };
    for (const kind of delta.emptied) drop(kind);
    // At most about a chunk's text waits to be taken by the database at a time.
    let waiting = 0;
    const put = async (text: string, key: string) => {
      const taken = done(base.put(text, key));
      waiting += text.length;
      if (waiting < this.chunkChars) {
        // Not waited on: one that fails cuts the transaction short, which says so.
        taken.catch(() => {});
        return;
      }
      waiting = 0;
      await taken;
    };
    for (const [kind, held] of delta.wholes) {
      drop(kind);
      const chunks = chunksOf(held, this.chunkChars);
      let text = chunks.next();
      let next = chunks.next();
      if (next.done) {
        await put(text.done ? "[]" : text.value, kind);
        continue;
      }
      for (let n = 0; !text.done; n++) {
        const key = chunkKey(kind, n);
        chunked.add(key);
        await put(text.value, key);
        text = next;
        next = chunks.next();
      }
    }
    for (const [place, row] of delta.rows) rows.put(row ?? null, place);
    // The revisions, under the name that says how the bases are kept, with how many chunks each is in: written as they
    // change, and as that does.
    const inChunks = chunked.size > 0;
    const chunks = chunkCounts(chunked);
    const was = chunkedKept?.chunks ?? {};
    const moved = Object.keys({ ...was, ...chunks }).some((kind) => was[kind] !== chunks[kind]);
    if (delta.have || stale || moved || inChunks !== (chunkedHave !== undefined)) {
      const older = delta.partial === true ? (wsHave ?? fullHave) : fullHave;
      const have = delta.have ? ({ ...delta.have, held: HELD } satisfies HaveSaved) : ((stale ? undefined : chunkedHave) ?? older);
      const kept = inChunks ? CHUNKED_HAVE : delta.partial === true ? "wsHave" : "have";
      if (have) {
        const { chunks: _old, ...rest } = have as HaveSaved;
        meta.put(inChunks ? { ...rest, chunks } : rest, kept);
      }
      for (const name of [CHUNKED_HAVE, "have", "wsHave"]) if (name !== kept) meta.delete(name);
    }
    if (delta.member) meta.put(delta.member, "member");
    if (delta.tails) meta.put(delta.tails, "tails");
    if (delta.slim) meta.put(delta.slim, "slim");
    // What was said of the copy an older client has since written over is not of that client's.
    if (stale) for (const name of ["wsJobsBounded", "wsFlagged", "wsSeedJobs", "jobsKept", "otherItemCounts"]) meta.delete(name);
    for (const name of ["workingSet", "partial", "wsSeedThreads", "wsJobsBounded", "wsFlagged", "wsSeedJobs", "jobsKept", "otherItemCounts"] as const) {
      if (delta[name] === null) meta.delete(name);
      else if (delta[name] !== undefined) meta.put(delta[name], name);
    }
    const runs = tx.objectStore("runs");
    for (const run of delta.runs) runs.put(run, run.thread);
    for (const thread of delta.runsGone) runs.delete(thread);
    if (delta.outbox) {
      const outbox = tx.objectStore("outbox");
      outbox.clear();
      for (const command of delta.outbox) if (!keptOffDevice(command.name, command.args)) outbox.put(command, command.n);
    }
  }

  async putCommand(command: Waiting): Promise<void> {
    if (keptOffDevice(command.name, command.args)) return;
    return this.withDb(async (db) => {
      const tx = db.transaction("outbox", "readwrite");
      tx.objectStore("outbox").put(command, command.n);
      await finished(tx);
    });
  }

  async dropCommand(n: number): Promise<void> {
    return this.withDb(async (db) => {
      const tx = db.transaction("outbox", "readwrite");
      tx.objectStore("outbox").delete(n);
      await finished(tx);
    });
  }

  async loadOutbox(): Promise<Waiting[]> {
    return this.withDb(async (db) => {
      const tx = db.transaction("outbox", "readonly");
      const all = (await done(tx.objectStore("outbox").getAll())) as Waiting[];
      return all.sort((a, b) => a.n - b.n);
    });
  }

  async replaceOutbox(commands: Waiting[]): Promise<void> {
    return this.withDb(async (db) => {
      const tx = db.transaction("outbox", "readwrite");
      const outbox = tx.objectStore("outbox");
      outbox.clear();
      for (const command of commands) if (!keptOffDevice(command.name, command.args)) outbox.put(command, command.n);
      await finished(tx);
    });
  }

  async clear(): Promise<void> {
    return this.withDb(async (db) => {
      const tx = db.transaction(STORES, "readwrite");
      for (const store of STORES) tx.objectStore(store).clear();
      await finished(tx);
      // Emptied on purpose: whatever is saved next describes what it holds.
      this.wiped = false;
    });
  }

  close(): void {
    this.closed = true;
    const db = this.db;
    this.db = null;
    void db?.then(
      (db) => db.close(),
      () => {},
    );
  }
}
