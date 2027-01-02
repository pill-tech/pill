// The frames of the feed, as `docs/sync.md` writes them. Written by hand
// from that document; the files in `frames/` (written by the hub's side)
// catch any drift: every one must be read and written back the same.
//
// A reader keeps only the fields it knows, in the order the hub writes
// them, and ignores the rest. A frame whose `t` it does not know is read as
// `{ t: "unknown" }` and ignored.

import { DICTATION_CHUNKED_AUDIO } from "./dictation.js";
import type { ThreadSearchKind } from "./uiPrefs.js";
import type { SecretKind } from "./vault.js";

export const VERSION = 1;
/** The oldest version of the frames this client still speaks; the hello says the range, the welcome the one picked. */
export const MIN_VERSION = 1;
/** What this client can do beyond its version's frames, said in the hello. */
/** The welcome's feature that says the hub reads `page` `after` and `around` (`PAGE_WINDOW_FEATURE`). */
export const PAGE_WINDOW = "page_window";
/**
 * The hub keeps a View's member-scoped store apart from its shared one (`scope: "member"`, a View's
 * `window.localStorage`). A hub without it drops `scope` and would put a member's own state in the View's shared
 * store: a View's host sends no member-scoped write to one (`Pill.hasFeature`).
 */
export const MEMBER_STORE_FEATURE = "sidebar_page_member_store";
/**
 * The hub keeps the member's sign-ins for Views sealed (`get` `sidebar_page_auth`, `sidebar_page_auth_changed`) and
 * gives them to a View's actions. A View's `pill.auth` is refused on a hub without it (`Pill.hasFeature`).
 */
export const PAGE_AUTH_FEATURE = "sidebar_page_auth";
/**
 * The hub takes the pieces of one upload pipelined: a piece told again after a line drop is taken where its bytes
 * already are (`attachments.rs` `keep_piece`), so several may be on their way at once (`attach/transfer.ts`).
 */
export const PIPELINED_UPLOAD = "pipelined_upload";
/**
 * A file's bytes go as they are (`FLAG_BINARY`): an `attachment.upload` piece's after its command, an
 * `attachment.file` piece's after the hub's answer, never as base64. Only on a line whose welcome said it.
 */
export const BINARY_BYTES = "binary_bytes";
/**
 * A machine's or a kept file's piece (`files` with `piece`, `Wanted::File`) comes with its bytes as they are after the
 * frame (`FLAG_BINARY`, `piece.bytes`, no `base64`), on a line that said this and `BINARY_BYTES` (`wire.ts` reads it).
 * Its own feature: an app from before it took a binary message only as a read's answer, so a hub sends a binary piece
 * only to one that says this.
 */
export const BINARY_FILES = "binary_files";
/**
 * The feature a hub says when it narrows a page of `threads_page` by its filters (`query`, `hidden_hub`, `contact`,
 * `channel`, `routine`, `origin_thread`). A hub that did not say so answers the whole bucket: a screen asks them only of
 * one that did (`Status.threadsPageFilters`).
 */
export const THREADS_PAGE_FILTERS = "threads_page_filters";
/**
 * The feature a hub says when it narrows a page of `threads_page` by its scopes too (`outcome`, `search_kind`). A hub
 * that said `threads_page_filters` alone reads neither and answers the page unscoped (its `total` and `has_more` of the
 * wider list): a screen asks them only of one that said this (`Status.threadsPageScopes`).
 */
export const THREADS_PAGE_SCOPES = "threads_page_scopes";
/** The longest `query` (trimmed, in characters) a hub narrows a page of threads by: a longer one is answered `failed`. */
export const THREADS_PAGE_QUERY_MAX = 500;
/**
 * The feature a client says when it asks for standalone terminals and reads their frames (`pill_proto::terminal`,
 * `terminal_*` gets and frames). A hub that did not say it answers a terminal's get `failed`.
 */
export const TERMINAL_PTY = "terminal_pty";
/**
 * The feature a hub says when it reads a machine's clipboard for the owner (`terminal_clipboard_read`). Whether the
 * machine's node does is on each of its terminals (`TerminalSessionInfo.clipboard_read`): it is asked for only where both
 * say so.
 */
export const TERMINAL_CLIPBOARD = "terminal_clipboard";
/**
 * The feature a hub says when a proposed project is a name, an icon and a team alone, and its yes makes nothing else. A
 * hub from before it also makes the sections its proposal holds (folders, gates, rules): a screen that draws the team
 * alone shows those too, and never confirms them unseen, unless the hub said this.
 */
export const PROJECT_PROPOSE_TEAM = "project_propose_team";
/**
 * The hub takes the code an integration's sign-in page shows (`integration.owner_step_input`, and
 * `integration.owner_step`'s `login_complete`). A way in that needs one is offered only on a hub that said so.
 */
export const SIGN_IN_CODES = "integration_owner_step_input";
/**
 * The feature a hub says when a machine's remote commands turned off keep threads at other places from starting on it or
 * moving onto it too. A hub from before it holds back their commands alone: a screen says the switch covers threads only
 * on a hub that said this.
 */
export const REMOTE_COMMANDS_THREADS = "remote_commands_threads";
/**
 * The feature a hub says when it takes a pull request card's commands (`integration.pr_refresh`,
 * `integration.pr_action`). A hub that did not say it knows neither: the card is drawn read-only there.
 */
export const INTEGRATION_PR_CARD = "integration_pr_card";
/**
 * The feature a hub says when it takes a web deploy's two owner actions (`integration.web_deploy_promote_ask` and
 * `integration.web_deploy_rollback`): on one that did not, a deploy's card offers and sends neither.
 */
export const WEB_DEPLOY_ACTIONS = "web_deploy_actions";
/**
 * The feature a hub says when it reads `query`, `kind`, `include_pages` and `cursor` of `deliverables.list`. A hub that
 * did not say so answers its newest again, whatever the cursor: a screen asks them only of one that did.
 */
export const DELIVERABLES_PAGED = "deliverables_paged";
/**
 * The hub takes a notice (`ntc_…`) as a reference: in `thread.send_attached`'s `refs`, as an inline chip and in
 * `entities.resolve`. One that did not say so refuses a message that names one, so it is sent the ID as plain words.
 */
export const NOTICE_REF = "notice_ref";
/**
 * The feature a hub says when its `integration.extension_pair` read takes a `node`: a new browser's checklist on that
 * machine, before anything is connected there. A hub that did not say so leaves `node` unread and answers for the
 * machine its connection names, so the app names one only to a hub that did.
 */
export const EXTENSION_PAIR_NODE = "extension_pair_node";
/**
 * The feature a hub says when it sends an integration's sign-in back to the app's own page (`bounce_origin`) for a
 * client the member made and for a program's own sign-in too. One that did not say so sends its loopback address there,
 * so the page's address is shown, and asked for, only on a hub that did.
 */
export const INTEGRATION_CONNECTED_REDIRECT = "integration_connected_redirect";
/**
 * The feature that says how many open items of each project are in no outcome (the sidebar's "Other"), which a working
 * set does not hold all of: every project's on a catch-up's first `caught_up`, then those that changed on each batch
 * (`other_items`). A hub that did not say it sends none, and a screen counts what the device holds.
 */
export const OTHER_ITEM_COUNTS = "other_item_counts";
/**
 * The feature a hub says when it narrows a page of `items_page` to the items in no outcome (`no_outcome`). A hub that
 * did not say so answers the whole project's: a screen asks it only of one that did (`Status.itemsPageNoOutcome`).
 */
export const ITEMS_PAGE_NO_OUTCOME = "items_page_no_outcome";
/**
 * The feature a hub says when it takes `deliverables` (a list of them came on screen, or left it) and tells the line that
 * watches what changed in it. A hub that did not say so knows no such frame, so it is never sent one: the list there is
 * read again on its timer alone.
 */
export const DELIVERABLES_WATCH = "deliverables_watch";
/**
 * The feature a hub says when it paces a line for a slow link once its client says it is on one (`pace`, and the hello's
 * `low_bandwidth`): live changes gathered into fewer frames, smaller frames in a catch-up, everything deflated harder.
 * Either is said only to a hub whose welcome said this.
 */
export const SLOW_LINK_TUNING = "slow_link_tuning";
/**
 * The hub takes a View (`spg_…`) as a reference: in `thread.send_attached`'s `refs`, as an inline chip and in
 * `entities.resolve`. One that did not say so refuses a message that names one, so none is offered there.
 */
export const VIEW_REF = "view_ref";
/**
 * The feature a hub says when it can hold back the live pictures of screens (`cua_pip`, `integration_pip`) from a line on
 * a slow link: only once its client asks for that (`Pace.defer_live_screens`), and then it says what they show in words
 * (`live_screen_held`) until the client asks for a thread's (`Pace.live_screen_threads`). Asked only of a hub whose
 * welcome said this and `slow_link_tuning`.
 */
export const CUA_FRAME_DEFERRAL = "cua_frame_deferral";
/**
 * The feature a hub says when it takes a person's Take over of the desktop a thread drives (`thread.cua_takeover`) and
 * their input on it (`cua_input`): a screen sends neither to a hub that did not say it.
 */
export const CUA_TAKEOVER = "computer_use_takeover";
/** The most threads a line may ask the live pictures of while the rest are held back (`Pace.live_screen_threads`). */
export const LIVE_SCREEN_THREADS_MOST = 16;
/** The most pictures a line may say its client has (`Pace.live_screens_received`). */
export const LIVE_SCREENS_RECEIVED_MOST = 32;
/**
 * The feature a hub says when it keeps which machine a device runs on (`Device.node`, `device.set_node`). A hub that did
 * not say so knows neither, so no link is shown or sent there.
 */
export const DEVICE_NODE_LINK = "device_node_link";
/**
 * The feature a hub says when an approval of a View's script says the rules and the schedule it was given for
 * (`policy_version`, `approved_schedule_ms`), and one that says neither lets nothing run. A hub from before it says
 * neither of any, and runs what they approve: the app counts one there by its script and machine alone. It says too that
 * the hub refuses a yes to an action published again since it was shown (`sidebar_page.action_approve`'s `expected_*`).
 */
export const PAGE_APPROVAL_POLICY = "sidebar_page_approval_policy";
/**
 * The feature a hub says when it keeps in-app and push apart (`NOTIFICATION_CHANNELS_FEATURE`): `in_app` and `push` in
 * `member.set_notification_prefs`, the member's and a device's. A hub that did not say it drops the member's and refuses
 * a device's: a screen sends neither to one (`Pill.hasFeature`).
 */
export const NOTIFICATION_CHANNELS_FEATURE = "notification_channels_v1";
/**
 * The feature a hub says when its agents read a View by its sections (`sidebar_page_read` with `outline` or `section`)
 * and change it by them (`sidebar_page_patch`). Words written for an agent name neither on a hub that did not say so.
 */
export const VIEW_SECTIONS = "view_sections";
/**
 * The feature a hub says when a model picked in a role's ask (`ask.edit`) is the whole of what the role runs at: picked
 * with no effort or no speed, the role's own are emptied. A hub from before it keeps the role's effort: the open editor
 * goes on showing it, so none is confirmed unseen, unless the hub said this.
 */
export const ROLE_PICK_WHOLE = "role_pick_whole";
/**
 * The feature a hub says when it keeps a "Not now" on a thread's Connect card (`integration.suggest_dismiss`): said by
 * no message and with no turn, and offered there no more. A hub from before it does not know the command: the card is
 * then put away on this device alone.
 */
export const INTEGRATION_SUGGEST_DISMISS = "integration_suggest_dismiss";
export const FEATURES: readonly string[] = ["catch_up_parts", "app_version", "notifications_v1", PAGE_WINDOW, MEMBER_STORE_FEATURE, PAGE_AUTH_FEATURE, PIPELINED_UPLOAD, BINARY_BYTES, BINARY_FILES, THREADS_PAGE_FILTERS, THREADS_PAGE_SCOPES, TERMINAL_PTY, PROJECT_PROPOSE_TEAM, SIGN_IN_CODES, REMOTE_COMMANDS_THREADS, INTEGRATION_PR_CARD, DICTATION_CHUNKED_AUDIO, WEB_DEPLOY_ACTIONS, DELIVERABLES_PAGED, NOTICE_REF, EXTENSION_PAIR_NODE, TERMINAL_CLIPBOARD, INTEGRATION_CONNECTED_REDIRECT, OTHER_ITEM_COUNTS, ITEMS_PAGE_NO_OUTCOME, DELIVERABLES_WATCH, SLOW_LINK_TUNING, VIEW_REF, CUA_FRAME_DEFERRAL, CUA_TAKEOVER, DEVICE_NODE_LINK, PAGE_APPROVAL_POLICY, NOTIFICATION_CHANNELS_FEATURE, VIEW_SECTIONS, ROLE_PICK_WHOLE, INTEGRATION_SUGGEST_DISMISS];
/**
 * The feature a client says when it holds a bounded working set (`WORKING_SET_FEATURE`): a catch-up sends the threads
 * that matter now, their `seen` rows and the latest notices; the rest is read a page at a time (`threads_page`,
 * `notices_page`) or by id (`threads`). Said only by an engine started with `workingSet`.
 */
export const WORKING_SET_FEATURE = "working_set";
/**
 * The feature that says a working set holds the jobs that matter now alone (those under way, and those of the threads
 * it holds), and that the hub answers `get` `thread_jobs` for any other thread's (`WORKING_SET_JOBS_FEATURE`). Said
 * with `WORKING_SET_FEATURE`; a thread's jobs are asked for only of a hub that said it.
 */
export const WORKING_SET_JOBS_FEATURE = "working_set_jobs";
/** Which threads a page of `threads_page` holds: archived listed discussions, agents' threads, listed ones not archived, or all. */
export type ThreadPageBucket = "settled" | "agent" | "listed" | "all";
export const FLAG_DEFLATE = 0x01;
/** The JSON is followed by bytes as they are; its length (u32, big-endian) comes first. Never with `FLAG_DEFLATE`. */
export const FLAG_BINARY = 0x02;

export type Rev = number;
export type Millis = number;

export type Collection = "core" | "open" | "threads";
export const COLLECTIONS: readonly Collection[] = ["core", "open", "threads"];

/** The kinds of row in each collection a client holds. */
export const KINDS: Readonly<Record<Collection, readonly string[]>> = {
  core: [
    "workspace", "project", "outcome", "role", "rule", "place", "provider", "queue_entry", "member", "contact",
    "model", "account", "sign_in", "harness", "node", "channel", "channel_rule", "routine", "connection",
    "resource", "playbook", "hold", "source", "plugin", "git_account", "compartment", "device", "dictation", "tts", "wiki_page", "wiki_review_schedule",
    // Never a wiki's pictures (`wiki_asset`): read on demand (`wiki.asset_list`, `wiki.asset_read`), never synced.
    // Outward actions a thread recorded (a charge, an email, a booking), with the ids a reply may carry.
    "outward_action",
    // Pages agents made for a project's sidebar or Home's: their manifests (never their store, datasets or diagnostics).
    "sidebar_page",
    // Decisions a project's conversations settled (Wave HM-5): provisional, apart from its rules.
    "decision",
    // The Assistant (Slice E): held requests, pre-approvals, its changes, agent-to-agent messages, what it watches.
    "assistant_request", "preapproval", "audit_entry", "a2a_message", "subscription",
    // The Assistant Hive Mind (S1): the notes the owner's assistant and the conversations sharing its mind keep.
    "assistant_note",
    // The composer's prompt snippets (C12): Home's and each project's, on every screen.
    "snippet",
    // Integrations: each one connected, its profiles (their non-secret values alone), what each place may use of it,
    // and a thread's "Allow once".
    "integration_connection", "integration_profile", "integration_access", "integration_thread_grant",
    // Skills and MCP servers the hub keeps for the whole workspace: their manifests (never a file's bytes) and the
    // names of an MCP server's secrets (never their values). Each kept under its id.
    "skill", "mcp_server",
  ],
  // `run`: each routine's newest runs (the hub's Open collection sends them), so Routines can say what one did.
  // `integration_access_request`: a thread's ask for an integration its place does not give it, until answered.
  // `integration_session`: a metered session an integration holds open for a thread (a cloud simulator, a cloud
  // browser, a vault left unlocked), until the hub stops or reaps it.
  // `composer_draft`: a composer's draft not sent yet (C13), whatever thread it is in, kept under `<member>:<target>`.
  // The feed sends a screen its own member's alone, put and gone.
  open: ["item", "thing", "item_thing", "ask", "wake", "notice", "run", "job", "integration_access_request", "integration_session", "composer_draft"],
  threads: ["thread", "seen"],
};

const COLLECTION_OF = new Map<string, Collection>();
for (const c of COLLECTIONS) for (const k of KINDS[c]) COLLECTION_OF.set(k, c);

/** The collection a kind of row is in; undefined for a kind not held. */
export function collectionOf(kind: string): Collection | undefined {
  return COLLECTION_OF.get(kind);
}

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type Row = { [field: string]: Json };

/**
 * Kinds the hub's frames name otherwise: a past-sessions folder is tagged
 * `session_source` in a frame's rows (its name in the record's code), and is
 * `source` everywhere else, in a list, a `get` and this copy. Read in, a
 * frame's kind is the one a client holds.
 */
const WIRE_KIND: Readonly<Record<string, string>> = { session_source: "source" };
export const heldKind = (wire: string): string => WIRE_KIND[wire] ?? wire;

/** The key a row is kept under within its kind (`sync.md`, "What a client holds"). */
export function keyOf(kind: string, row: Row): string {
  const s = (v: Json | undefined) => (typeof v === "string" ? v : String(v ?? ""));
  switch (kind) {
    case "workspace":
      return "workspace";
    case "dictation":
      return "dictation";
    case "tts":
      return "tts";
    case "model":
    case "account":
    case "harness":
    case "provider":
    case "channel":
      return s(row.name);
    case "sign_in":
      return s(row.account);
    case "wiki_review_schedule":
      return s(row.project);
    case "item_thing":
      return `${s(row.item)}:${s(row.thing)}`;
    case "seen": {
      const of = (row.row ?? {}) as Row;
      return `${s(row.member)}:${s(of.kind)}:${s(of.id)}`;
    }
    case "queue_entry": {
      const who = (row.who ?? {}) as Row;
      return who.thread !== undefined ? `thread:${s(who.thread)}` : `job:${s(who.job)}`;
    }
    case "channel_rule":
      return `${s(row.channel)}:${s(row.matches)}`;
    case "source":
      return `${s(row.node)}:${s(row.path)}`;
    // Kept under their own id: a snippet's, and a draft's `<member>:<target>`.
    case "snippet":
    case "composer_draft":
      return s(row.id);
    // A place's policy for an integration, as `pill_proto::integrations::integration_access_key` keys it: the place's
    // key (its project's id, or `home` for Personal & Home), then the integration's id.
    case "integration_access": {
      const place = (row.place ?? {}) as Row;
      return `${place.kind === "project" ? s(place.project) : "home"}/${s(row.integration_id)}`;
    }
    default:
      return s(row.id);
  }
}

export interface Have {
  core: Rev;
  open: Rev;
  threads: Rev;
}
export interface RowRef {
  kind: string;
  id: string;
}
export interface AnyRow {
  kind: string;
  row: Row;
}
export type Change = { change: "put"; row: AnyRow } | { change: "gone"; row: RowRef; rev: Rev };

export interface Piece {
  seq: number;
  /** For joined pieces, the number of the first. Absent: the same as `seq`. */
  first?: number;
  /**
   * When the node first had it; for joined pieces, the first one's (`sync.md`). A piece the client put in place of its
   * block's earlier one (a call that returned) keeps its own: when it returned.
   */
  at: Millis;
  /**
   * The client's own, never on the wire: when the earliest piece of its block was had, kept as a call's finished
   * piece replaces its running one, so the block knows when it started as well as when it returned. Absent (a single
   * piece, text joined, or a run kept from before it was): the same as `at`.
   */
  firstAt?: Millis;
  block: number;
  open?: boolean;
  entry?: Row;
  turn?: Row;
  ask?: Row;
  /**
   * The text and thinking of `block` are taken back (`sync.md`, "Words taken back"): the words a harness's abandoned
   * model request streamed. Such a piece carries nothing else and is never drawn.
   */
  retract?: boolean;
  /**
   * On a turn's end mark served live (`TurnMark::Ended`): the `seq` of the thread's newest channel send as of the
   * turn's end, `0` when it has none. A client holding every send up to it holds every send of the turn. Absent on
   * every other piece, on a page read back, and from an older hub.
   */
  sent_seq?: number;
}

/** An address on a channel, as the hub writes one (`pill_proto::rows::ChannelAddress`). */
export interface ChannelAddress {
  kind: string;
  address: string;
}

/**
 * One person in a group contact, as its row keeps them (`Contact.members`, `pill_proto::rows::GroupMember`): the name
 * the owner gave them in this group, and the one the line last showed. A label in the group alone, never a contact.
 */
export interface GroupMember {
  channel: string;
  address: string;
  kind?: string;
  name?: string;
  seen_name?: string;
}

/**
 * A group's person as `assistant.contact.get` and `assistant.contacts.list` resolve them (`members` beside `is_group`):
 * the name they are told apart by, whether they are the owner, and the 1:1 contact they are known as, when one is.
 */
export interface ResolvedGroupMember extends GroupMember {
  display_name: string;
  is_owner: boolean;
  contact_id?: string | null;
  contact_name?: string | null;
}

/** Who sent a message on its channel (`EntryBody::Message`'s `via_from`, `sender_name`): none from the app, or an older node. */
export interface MessageSender {
  via_from?: ChannelAddress;
  sender_name?: string;
}

/**
 * Who sent a transcript message on its channel, as its entry says: `via_from` only when it is a whole address, and
 * `sender_name` only when it says something. Anything else the entry holds is not read here.
 */
export function messageSender(entry: { readonly [field: string]: unknown } | null | undefined): MessageSender {
  const out: MessageSender = {};
  if (!entry || entry.kind !== "message") return out;
  const v = entry.via_from;
  if (v && typeof v === "object" && !Array.isArray(v)) {
    const at = v as { [field: string]: unknown };
    const address = typeof at.address === "string" ? at.address.trim() : "";
    if (address) out.via_from = { kind: typeof at.kind === "string" ? at.kind : "", address };
  }
  const name = typeof entry.sender_name === "string" ? entry.sender_name.trim() : "";
  if (name) out.sender_name = name;
  return out;
}

export function firstOf(p: Piece): number {
  return p.first ? p.first : p.seq;
}

/** When a piece's block was first said: its `firstAt`, else its `at`. */
export function startOf(p: Piece): Millis {
  return typeof p.firstAt === "number" && Number.isFinite(p.firstAt) && p.firstAt < p.at ? p.firstAt : p.at;
}

// --------------------------------------------------------------- the client's

export interface Hello {
  t: "hello";
  token: string;
  have?: Partial<Have>;
  project?: string | null;
  tails?: Record<string, number>;
  parts?: boolean;
  /** The newest version of the frames this client speaks, and the range: the hub picks the highest both speak. */
  version?: number;
  min_version?: number;
  max_version?: number;
  features?: string[];
  /** The line is on a slow link (`Pace`): said here too, so the catch-up after the hello is paced for it. Only to a hub that said `slow_link_tuning` before. */
  low_bandwidth?: boolean;
  /** In place of `token` (left empty): the device's key, over the challenge this line was given (`device_prove`). */
  proof?: DeviceProof;
}
/** A device's proof that it holds the key the hub kept for it: ECDSA P-256 over the line's challenge (`deviceAuth.ts`). */
export interface DeviceProof { device: string; key: string; sig: string }
/** Before a hello, from a device that proves its key: answered `device_challenge`. Only to a hub that offers `web_token_hardening`. */
export interface DeviceProve { t: "device_prove" }
/** The public half of this device's key (an uncompressed P-256 point, unpadded base64url), taken with the device's own token alone: answered `device_key_kept`. */
export interface DeviceKeyAdd { t: "device_key_add"; public_key: string; token: string }
export interface View { t: "view"; project?: string | null }
export interface Open { t: "open"; thread: string; have: number }
export interface Close { t: "close"; thread: string }
/**
 * A page of a thread's stored pieces, one of: `before` (older, the nearest below it), `after` (newer, the nearest above
 * it) or `around` (a window with that piece in its middle). `after` and `around` only to a hub that said `page_window`.
 */
export interface Page { t: "page"; req: number; thread: string; before?: number; after?: number; around?: number; limit?: number | null }
export interface DetailAsk { t: "detail"; req: number; thread: string; seq: number }
export type Get =
  | { t: "get"; req: number; what: "closed_items"; project: string; since?: Rev }
  | { t: "get"; req: number; what: "threads"; threads: string[] }
  /** The jobs of a thread a working set may not hold (`WORKING_SET_JOBS_FEATURE`), answered `got`. */
  | { t: "get"; req: number; what: "thread_jobs"; thread: string }
  /** A page of threads a working set does not hold: `project`'s (Home's alone with `home_only`; every place when neither), of `bucket`, after `after` (a page's `next_cursor`), `limit` (50; 1 to 200). */
  | {
      t: "get";
      req: number;
      what: "threads_page";
      project?: string;
      home_only?: boolean;
      bucket?: ThreadPageBucket;
      after?: string;
      limit?: number;
      /** Filters a hub that said `threads_page_filters` narrows the page by (`THREADS_PAGE_FILTERS`); another reads none. */
      query?: string;
      hidden_hub?: boolean;
      contact?: string;
      channel?: string;
      routine?: string;
      origin_thread?: string;
      /** Scopes a hub that said `threads_page_scopes` narrows the page by (`THREADS_PAGE_SCOPES`); another reads neither. */
      outcome?: string;
      search_kind?: ThreadSearchKind;
    }
  /** A page of notices, newest first, as `threads_page`. */
  | { t: "get"; req: number; what: "notices_page"; project?: string; home_only?: boolean; after?: string; limit?: number }
  /** A page of open items a working set does not hold: `project`'s (Home's alone with `home_only`; every project's when neither), of `outcome` when named (those in none with `no_outcome`, to a hub that said `items_page_no_outcome` alone), in their order (`rank`, then the oldest made), each with its `item_thing` links. */
  | { t: "get"; req: number; what: "items_page"; project?: string; home_only?: boolean; outcome?: string; no_outcome?: boolean; after?: string; limit?: number }
  /** Open items by id (200 at most), each with its `item_thing` links: answered by `got`. */
  | { t: "get"; req: number; what: "items"; items: string[] }
  | { t: "get"; req: number; what: "folder"; node?: string | null; place?: string | null; project?: string | null; path: string; after?: string | null; limit?: number | null }
  | { t: "get"; req: number; what: "file"; node?: string | null; place?: string | null; project?: string | null; path: string; offset?: number; length?: number | null; thread?: string }
  | { t: "get"; req: number; what: "page"; page: string; version?: number }
  | { t: "get"; req: number; what: "picture"; at: string }
  | { t: "get"; req: number; what: "settings" }
  /** What a node's machine has, for first run: harnesses, forge tools signed in, repositories under `folders`. */
  | { t: "get"; req: number; what: "found"; node: string; folders?: string[]; fresh?: boolean }
  /** What a thread's turn changed: files with status and patch, for @pierre/diffs and @pierre/trees. */
  | { t: "get"; req: number; what: "changes"; thread: string; scope?: "turn" | "branch" | "working"; base?: string }
  /** Hive's few lines on a project since the member last looked. */
  | { t: "get"; req: number; what: "since_seen"; project: string }
  /** What a thread sent on a channel (`channel.send`), as the record wrote it (`channel.sent`). */
  | { t: "get"; req: number; what: "channel_sent"; thread: string }
  /** A project's message board: its channels, by name (answered by `got`). */
  | { t: "get"; req: number; what: "board_channels"; project: string }
  /** One of the board's reads (`board.read`, `board.tasks`, `board.leases`, `board.schedules`, `board.search`...), as the member (answered by `board_got`). */
  | { t: "get"; req: number; what: "board_read"; name: string; args: Json }
  /** The subscription providers the hub signs in and reaches (`providers.list`): public fields only. */
  | { t: "get"; req: number; what: "providers" }
  /** One of the reads by its name (`sandboxes.list`, `hub.move_preflight`...), as the member: answered by `read_got`. */
  | { t: "get"; req: number; what: "read"; name: string; args?: Json }
  /** A metered session's newest frames (40 at most), oldest first: answered by `integration_session_frames`. */
  | { t: "get"; req: number; what: "integration_session_frames"; session_id: string; limit?: number; refresh_live_url?: boolean }
  /** The usage dashboard for a window, grouped and filtered; `live` sends `usage_tick` deltas after it. */
  | { t: "get"; req: number; what: "usage_dashboard"; range: UsageRange; tz?: string; group_by: UsageGroup; filter?: UsageFilter; live: boolean }
  /** The usage settings (time zone, own prices, plans), after `change` when one is given. */
  | { t: "get"; req: number; what: "usage_settings"; change?: UsageChange }
  /** Speech written down on the hub: base64 audio (25 MB at most), then cleaned up unless `skip_cleanup`. `project`/`thread`: where it is spoken from, whose project names the hub adds to the vocabulary. */
  | { t: "get"; req: number; what: "dictation_transcribe"; project?: string; thread?: string; audio_base64: string; mime_type: string; filename?: string; skip_cleanup?: boolean }
  /** How dictation stands: settings, local models and their downloads. */
  | { t: "get"; req: number; what: "dictation_status" }
  /** The member began to dictate from `project`/`thread`: the hub readies the recording's transcription and cleanup (answered by an empty `got`; an older hub says `failed`). */
  | { t: "get"; req: number; what: "dictation_warm"; project?: string; thread?: string }
  /**
   * A recording streamed while the member speaks begins on this line: 16-bit mono PCM at `rate` (16000 alone) follows
   * in `dictation_chunk`s, `seq` from 0 with no gap, and `dictation_end` has it written down (answered as
   * `dictation_transcribe` is). Kept by this line alone. Offered by a hub whose `dictation_status` says `streaming_pcm`.
   * With `mime_type`, the pieces are the recording's own bytes as the browser recorded it (`rate` is not read, and
   * `filename` names it): only to a hub that said `DICTATION_CHUNKED_AUDIO`.
   * `dictation_begin`, `dictation_chunk` and `dictation_abort` are answered by an empty `got`.
   */
  | { t: "get"; req: number; what: "dictation_begin"; id: string; rate: number; project?: string; thread?: string; skip_cleanup?: boolean; mime_type?: string; filename?: string }
  | { t: "get"; req: number; what: "dictation_chunk"; id: string; seq: number; pcm_b64: string }
  | { t: "get"; req: number; what: "dictation_end"; id: string }
  | { t: "get"; req: number; what: "dictation_abort"; id: string }
  /** How read aloud stands on the hub: settings, local models and their downloads, presets. */
  | { t: "get"; req: number; what: "tts_status" }
  /**
   * Speak `text` with the hub's local model or cloud provider. Answered by `tts_started` (or `tts_error` with its
   * `req`), then `tts_chunk`s to this line alone and `tts_end` or `tts_error`: none of them before its `tts_started`.
   * A new session of this line ends the one before, as `tts_cancel` does: at once, with no `tts_end` or `tts_error` of
   * it. So does one under the id of the one before, which it replaces: what comes under that id before the new one's
   * `tts_started` (told by its `req`) is the old one's. One ended before it was answered is answered by a `tts_error`
   * with its `req`. An ask refused for its own id, text or pace ends nothing; one the hub's settings refuse has ended
   * the one before already.
   */
  | { t: "get"; req: number; what: "tts_speak"; rate?: number; session_id: string; text: string; voice?: string }
  /** A spoken session called off at once. Answered by an empty `got`. */
  | { t: "get"; req: number; what: "tts_cancel"; session_id: string }
  /** A harness's own account on the member's machines: how it stands, or a sign-in started, called off, or a sign-out on `node`. */
  | { t: "get"; req: number; what: "harness_sign_in"; node?: string; harness: string; action: HarnessSignInAction }
  /** An installed harness's CLI on the member's machines: how it stands (`status`), looked up now (`check`), or an update applied or called off on `node`. */
  | { t: "get"; req: number; what: "harness_updates"; node?: string; harness: string; action: HarnessUpdatesAction }
  /** The member's own sign-ins for a View: how one stands, every one the View may use, one connected or let go. Never a value back. */
  | { t: "get"; req: number; what: "sidebar_page_auth"; page?: string; scope?: PageAuthScope; provider: string; action?: PageAuthClientAction }
  | TerminalGet;
/**
 * A standalone terminal's asks (`pill_proto::terminal`): open a login shell on a machine or sandbox (`cwd` its home
 * when none), list one machine's terminals or every one's, watch one (sent its output after `after_seq`, then live, as
 * `terminal_event`s), stop watching it (its shell keeps running), type into one (numbered from 1 by `viewer_id`, so
 * it is written once; base64, 64 KiB at most), resize, close or look at one. Typing, a resize and an unsubscribe are
 * taken in the order sent. The owner's alone.
 */
export type TerminalGet =
  | { t: "get"; req: number; what: "terminal_open"; node: string; cwd?: string; cols: number; rows: number; shell?: string }
  | { t: "get"; req: number; what: "terminal_list"; node?: string }
  | { t: "get"; req: number; what: "terminal_subscribe"; node: string; terminal_id: string; after_seq?: number }
  | { t: "get"; req: number; what: "terminal_unsubscribe"; node: string; terminal_id: string }
  | { t: "get"; req: number; what: "cua_input"; thread: string; node?: string; seq: number; event: CuaHumanInput }
  | { t: "get"; req: number; what: "terminal_input"; node: string; terminal_id: string; viewer_id: string; seq: number; data_b64: string }
  | { t: "get"; req: number; what: "terminal_resize"; node: string; terminal_id: string; cols: number; rows: number }
  | { t: "get"; req: number; what: "terminal_close"; node: string; terminal_id: string }
  | { t: "get"; req: number; what: "terminal_status"; node: string; terminal_id: string }
  /** The text on a machine's clipboard, for a control the owner pressed: never for anything a terminal printed. */
  | { t: "get"; req: number; what: "terminal_clipboard_read"; node: string };
export type UsageRangeName = "24h" | "7d" | "30d" | "90d" | "all";
export type UsageRange = UsageRangeName | { custom: { from: number; to: number } };
/** What the series is split by: a dim the rollups keep, or (read from the hub's events) a thread or an outcome. */
export type UsageGroup = "model" | "provider" | "harness" | "role" | "project" | "thread" | "outcome";
/** The splits a tick's deltas carry. */
export type UsageDimGroup = Exclude<UsageGroup, "thread" | "outcome">;
/** `threads` and `outcomes` (with their sub-outcomes) are read from the hub's events, not its rollups. */
export interface UsageSets { models?: string[]; providers?: string[]; harnesses?: string[]; roles?: string[]; projects?: string[]; threads?: string[]; outcomes?: string[] }
export interface UsageFilter { include?: UsageSets; exclude?: UsageSets }
/** A day of the week, as prices' peak windows name it (Monday first). */
export type WeekDay = "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun";
/** Rates per 1M tokens above `above_tokens` prompt tokens (strictly above): on a standard (tier 0) price only. */
export interface ContextTier {
  above_tokens: number;
  usd_in: number;
  usd_out: number;
  usd_cache_read?: number;
  usd_write_short?: number;
  usd_write_long?: number;
}
/**
 * A time of day a price costs more (or less): `start_minute` to `end_minute` past local midnight in `tz`
 * (an end before its start runs past midnight; `days` name the day it starts on; `[]` every day). Either a
 * `multiplier` (0 to 100) of every rate, or rates of its own, never both.
 */
export interface PeakWindow {
  label?: string;
  days?: WeekDay[];
  start_minute: number;
  end_minute: number;
  tz?: string;
  multiplier?: number;
  usd_in?: number;
  usd_out?: number;
  usd_cache_read?: number;
  usd_write_short?: number;
  usd_write_long?: number;
}
export type UsageChange =
  | { op: "tz"; tz: string }
  | {
      op: "price";
      model: string;
      tier?: number;
      from: string;
      usd_in: number;
      usd_out: number;
      usd_cache_read?: number;
      usd_write_short?: number;
      usd_write_long?: number;
      tier_over?: number;
      /** At most 7, each threshold once. */
      context_tiers?: ContextTier[];
      /** At most 3; the first that covers a request's instant applies. */
      peak_windows?: PeakWindow[];
    }
  | { op: "drop_price"; model: string; tier?: number; from: string }
  | { op: "plan"; id?: number; name: string; provider?: string; usd_month: number }
  | { op: "drop_plan"; id: number };
/** One merged change to the usage rollups: an hour and local day of one model, harness, role, project and tier. */
export interface UsageDelta {
  bucket_hour: number;
  day: number;
  model: number;
  harness: number;
  role: number;
  project: number;
  provider: number;
  tier: number;
  events: number;
  input: number;
  output: number;
  reasoning: number;
  cache_read: number;
  cache_write_short: number;
  cache_write_long: number;
  gen_ms: number;
}
/** A name first seen in a tick: 1 provider, 2 model, 3 harness, 4 role, 5 project. */
export interface UsageDim { id: number; kind: number; name: string; display?: string; provider?: number }
export interface Expect { row: RowRef; rev: Rev }
export interface Cmd { t: "cmd"; id: string; name: string; args: Json; expect?: Expect[] }
export interface Ping { t: "ping"; n: number }
/** Whether the line is on a slow link now, to a hub that said `slow_link_tuning`: never answered. */
export interface Pace {
  t: "pace";
  low_bandwidth: boolean;
  /** While on a slow link, live pictures of screens are held back and said in words. Only to a hub that said `cua_frame_deferral`. */
  defer_live_screens?: boolean;
  /** The open threads whose pictures are sent all the same: all of them, each time. Only with `defer_live_screens`. */
  live_screen_threads?: string[];
  /** The newest picture this client has of each screen of those threads: one kept from a line before is sent again unless said here. */
  live_screens_received?: LiveScreenReceived[];
}
/** A live picture this client has: by its number and its time, as a desktop's numbers begin again at 1 each time a thread takes one. */
export interface LiveScreenReceived { thread_id: string; session_id?: string; seq: number; timestamp_ms: Millis }
/**
 * The board on screen (`board.sub`), or none: while it is, the hub pushes the messages that change in `scope`
 * (`*`, `dev/`, `dev/hub`) as `board_frame`s, resuming after the seq `after` and, with `rev` (the revision of the
 * client's own read), every message changed after it too; and says which channels changed.
 */
export interface BoardWatch { t: "board"; project?: string | null; scope?: string; after?: number; rev?: number }
/**
 * A list of deliverables on screen (`watch`), or none any more: while it is, the hub says which changed (`deliverables`).
 * `project` absent: the whole workspace's, every project's and those outside projects. One scope a line. Only to a hub
 * that said `DELIVERABLES_WATCH`.
 */
export interface DeliverablesWatch { t: "deliverables"; watch: boolean; project?: string }
/** In place of a hello, from a screen with a pairing link: answered `paired`, then the line closes. */
export interface PairAsk { t: "pair"; token: string; name: string; hub_key?: string; os?: string; client?: string }
/**
 * In place of a hello, from the `pill.link/secret` form (wiki `security/native-vault-cards-and-secret-forms` 3.3): a
 * one-time intake token's spec (`get_spec`), or the secret it asks for (`submit`). Its own line, never admitted to the
 * feed: answered `secret_intake_reply`. `payload` is the plain string or the typed object (`vault.ts`), sent once; for an
 * unlock or a setup, the Vault password (`use_recovery_key`: the recovery key), or nothing with `deny`.
 */
export type SecretIntakeAsk =
  | { t: "secret_intake"; op: "get_spec"; token: string; hub_key?: string }
  | { t: "secret_intake"; op: "submit"; token: string; hub_key?: string; label?: string; payload: Json; deny?: boolean; use_recovery_key?: boolean };
/** Whether this device is in use now: while one of a member's devices is, the others may keep quiet (`notifications_v1`). */
export interface FocusFrame { t: "focus"; focused: boolean; surface?: string }
/**
 * This device takes pushes: its provider's token and its X25519 push key (unpadded base64url). Both go to the hub's
 * sealed keys alone, never into the record or a log.
 */
export interface RegisterPushFrame {
  t: "register_push"; provider: "apns" | "fcm"; environment?: "production" | "sandbox" | null; device_token: string; push_public_key: string; topic?: string;
}
/** This device takes no more pushes. */
export interface UnregisterPushFrame { t: "unregister_push" }
export type ClientFrame = Hello | View | Open | Close | Page | DetailAsk | Get | Cmd | Ping | Pace | BoardWatch | DeliverablesWatch | PairAsk | SecretIntakeAsk | FocusFrame | RegisterPushFrame | UnregisterPushFrame | DeviceProve | DeviceKeyAdd;

// ------------------------------------------------------------------ the hub's

export interface Welcome {
  t: "welcome";
  member: string;
  rev: Rev;
  batch_ms: number;
  screenful: number;
  warm_most: number;
  /** The version of the frames the hub picked; absent from a hub from before ranges (it speaks `VERSION`). */
  version?: number;
  /** The features both sides have, then the parts of the app this hub offers (`feat:<id>`, said unasked; a hub from before one never says it). */
  features?: string[];
  /** The version of the app the hub serves: one that changes across reconnects offers a reload. */
  app_version?: string;
  /** The device this line is, as the hub names it. */
  device?: string;
  /** Which hub this is (`hpk_…`, as `/pill.json` says it): learned from the first welcome and pinned; a welcome with another closes the line. Absent from a hub from before it. */
  hub_key?: string;
  /** The hub's Ed25519 key, while it takes end-to-end streams straight to it (`/e2e`): pinned like `hub_key`, and what a way to the local network is checked against. */
  hub_e2e_key?: string;
  /**
   * The key to say the next line's hello to inside the end-to-end one, through a relay: unpadded base64url, and how long the
   * hub still reads what is sealed to it. Kept only from a line on which the hub proved its Ed25519 key (`relay.ts`).
   */
  relay_early_key?: { id: string; key: string; ttl_ms: number };
}
export interface Rows {
  t: "rows";
  from?: Rev;
  to?: Rev;
  reset?: Collection[];
  changes: Change[];
  slim?: boolean;
  /** How many rows the whole catch-up sends: on its first `rows` frame only. Absent from a batch, and from a hub from before it. */
  catch_up_total?: number;
  /** How many rows the part of a catch-up this frame starts sends: on each part's first `rows` frame only. */
  part_total?: number;
  /** How many open items each project has in no outcome as of `to`, of those whose count this batch changed alone (0: none left). */
  other_items?: Record<string, number>;
}
/** `part`: what is whole in a catch-up taken in parts. None: everything, and the catch-up is over. */
export type Part = "core" | "first" | "threads";
export interface CaughtUp {
  t: "caught_up";
  rev: Rev;
  part?: Part;
  /** How many open items each project has in no outcome as of `rev`, in place of all said before (one left out: none). On a catch-up's first `caught_up` alone. */
  other_items?: Record<string, number>;
}

/**
 * The fields of a thread row a list draws: what a thread row holds when a
 * catch-up taken in parts sends it (`rows` with `slim`). The rest comes with
 * `get` `threads`, or with the row's next change.
 */
export const SLIM_THREAD: readonly string[] = [
  "id", "project", "title", "role", "state", "origin", "parent", "pinned", "no_auto_settle", "rank", "bumped_rev", "snoozed_until",
  "last_seq", "last_line", "last_at", "turn", "running_since", "turn_by", "joined_at", "project_setup", "last_turn", "wait_cancelled_at", "quiet", "model", "harness", "place",
  "pinned_place", "outcomes", "queued", "sent_with", "reply_sent", "handle", "hue", "rev", "created_rev", "assistant",
  // What it waits on in the background (the sidebar's Waiting fold), each left out where unset.
  "holds_work", "waits_on_helpers", "helper_wait_indefinite",
];

/** Of `SLIM_THREAD`, the fields left out where they are empty (`null` or `[]`). */
export const SLIM_WHEN_SET: readonly string[] = ["model", "harness", "place", "pinned_place", "outcomes", "queued", "assistant", "waits_on_helpers"];

/**
 * A thread row cut to `SLIM_THREAD`. Who a turn is for (`turn_by`) is kept only while the thread runs; when a person
 * first wrote in it (`joined_at`) is kept at rest too, so a list tells a discussion as the hub does.
 */
export function cut(row: Row): Row {
  const out: Row = {};
  for (const field of SLIM_THREAD) {
    if (!(field in row)) continue;
    if (field === "turn_by" && row.state !== "running") continue;
    const v = row[field]!;
    if (SLIM_WHEN_SET.includes(field) && (v === null || (Array.isArray(v) && v.length === 0))) continue;
    out[field] = v;
  }
  return out;
}
export interface Behind { t: "behind"; from: Rev }
export interface Done { t: "done"; id: string; rev: Rev; output: Row; again?: boolean }
export interface Rejected { why: string; [field: string]: Json }
export interface Refused { t: "refused"; id: string; reason: string; rejected: Rejected }
/**
 * A run of a thread's pieces with no gap. On a page's answer, `has_older` / `has_newer` say stored pieces are left
 * before `after` / after the last (when the hub knows), and `window` that it answers `around`: a window away from the
 * live tail, not a page to put in front of the run.
 */
export interface Pieces { t: "pieces"; thread: string; after: number; pieces: Piece[]; req?: number; live?: boolean; has_older?: boolean; has_newer?: boolean; window?: boolean }
export interface OnePiece { t: "piece"; thread: string; p: Piece }
export interface Warm { t: "warm"; threads: string[] }
export interface DetailReply { t: "detail"; req: number; thread: string; seq: number; detail?: Row | null }
export interface Got { t: "got"; req: number; rev: Rev; rows: AnyRow[] }
/**
 * A page of rows a working set does not hold: the page's rows and those that go with them (a thread's `seen`, a
 * notice's thread, cut), `total` matched across every page, and the cursor of the next while `has_more`.
 */
export interface PageGot { t: "threads_page" | "notices_page" | "items_page"; req: number; rev: Rev; rows: AnyRow[]; total: number; has_more: boolean; next_cursor?: string }
/** A folder's page (`page`) or a file's piece (`piece`), as the place's node read it. */
/**
 * A folder's page or a file's piece. On a line that said `binary_bytes`, a piece of a machine's file comes with its
 * bytes as they are after the frame (`FLAG_BINARY`, `wire.ts`): its `bytes`, a `Uint8Array`, with no `base64`; from an
 * older hub, or on any other line, its `base64` (or `text`) as before.
 */
export interface FilesGot { t: "files"; req: number; page?: Row; piece?: Row }
/** A page's row as of `rev`, and the content of `version`, which the hub keeps and the record does not. */
export interface PageRead { t: "page_read"; req: number; rev: Rev; page: Row; version: number; content: string; notes?: Row[]; open_notes?: number }
/** A picture an icon names: its type (PNG, JPEG, GIF or WebP) and its bytes in base64. */
export interface PictureRead { t: "picture_read"; req: number; at: string; media_type: string; data: string }
/** Every setting as the record lists them, each with the commands that change it (and each command's schema). */
export interface SettingsGot { t: "settings"; req: number; settings: Json[]; not_commands?: Json[] }
export interface Failed { t: "failed"; req: number; thread?: string; reason: string }
export interface Pong { t: "pong"; n: number }
/** `updating`: the hub swaps its binary now and is back in a moment, as a newer version (`to`; an older hub names it in `reason` only). */
export type ByeWhy = "token" | "hello" | "protocol" | "dead" | "stopping" | "updating" | string;
export interface Bye { t: "bye"; why: ByeWhy; reason: string; to?: string }
/**
 * The workspace's health row, whole: the hub works it out and the record
 * does not keep it. Sent after `welcome` and when it changes, at most once a
 * second. Held in the copy as kind `health`, key `HEALTH_KEY`, in memory only.
 */
export interface HealthFrame { t: "health"; row: Row }
/**
 * The address to open to sign an account in, from a harness on one of the
 * member's nodes, and the code to check on that page when there is one. It
 * can carry a secret: sent only to the member's connected devices, kept
 * nowhere (not in the copy). The account's sign-in row says how it stands.
 */
export interface SignInLink { t: "sign_in_link"; account: string; link: string; code?: string }
/**
 * An open thread's turn failed on an account its person must verify (`pill_proto::verification`): the address to do it
 * at carries a one-time sign-in, so it is only for a thread this client has open, never kept, and offered until
 * `expires_at`. `credentials_cleared`: the harness is signed out too.
 */
export interface VerificationRequiredFrame {
  t: "verification_required"; thread: string; harness: string; reason: string; verification_url: string; credentials_cleared?: boolean; expires_at: Millis;
}
/** An open thread's verification stands no longer: a turn of it completed, or the account was signed in again. */
export interface VerificationClearedFrame { t: "verification_cleared"; thread: string }
/**
 * How the catchers of a sign-in's return stand (`OauthCaptureSaid`): `none`, `starting`, `listening`, `port_in_use`,
 * `unavailable` or `caught`; open, for a newer hub's.
 */
export type OauthCaptureState = "none" | "starting" | "listening" | "port_in_use" | "unavailable" | "caught" | (string & {});
/**
 * How the member's own machines stand to catch the browser's return of one sign-in: an account's (`account`), or an
 * integration's (`flow_id`), and the port it comes to. Never the return itself. Sent to that member's connected
 * devices as it changes, and as one connects (an account's); kept nowhere (not in the copy).
 */
export interface OauthCapture { t: "oauth_capture"; account?: string; flow_id?: string; state: OauthCaptureState; port?: number }
export type OauthCaptureSaid = Omit<OauthCapture, "t">;
/**
 * One key of a View's store as it is now: a key of the member's own store
 * (`scope: "member"`, the View's `window.localStorage` under `__ls__:` keys)
 * sent to that member's connected devices alone, or of the View's shared
 * store (`scope: "page"`) to every member's. No value when `removed`. Kept
 * nowhere (not in the copy).
 */
/** What a member's sign-in for a View is. */
export type PageAuthKind = "api_key" | "bearer" | "oauth" | "cookies";
/** Where it is kept: for one View alone (`page`, the default) or for every View of the member's (`workspace`). */
export type PageAuthScope = "page" | "workspace";
/**
 * A sign-in whole, as the member's device sends it to be kept sealed on the hub: `secret` for `api_key`/`bearer`;
 * `access_token` (with `token_type`, `refresh_token`, `expires_at`) for `oauth`; `cookies` (Netscape or JSON) for
 * `cookies`. Never kept on the device, never sent to a View.
 */
export interface PageAuthBundle {
  kind: PageAuthKind;
  secret?: string;
  access_token?: string;
  token_type?: string;
  refresh_token?: string;
  expires_at?: number;
  cookies?: string;
  extra_headers?: Record<string, string>;
  account_label?: string;
}
export type PageAuthClientAction = { op: "status" } | { op: "list" } | { op: "connect"; bundle: PageAuthBundle } | { op: "disconnect" };
/** How a sign-in stands: never a value. */
export interface PageAuthStatus {
  connected: boolean;
  provider: string;
  scope: PageAuthScope;
  kind?: PageAuthKind;
  account_label?: string;
  updated_at?: number;
  expires_at?: number;
  expired: boolean;
  version?: number;
}
export interface SidebarPageAuthGot { t: "sidebar_page_auth"; req: number; status?: PageAuthStatus; items?: PageAuthStatus[] }
/** One of the member's sign-ins for Views changed: to that member's devices alone, never a value. */
export interface SidebarPageAuthChanged { t: "sidebar_page_auth_changed"; page?: string; status: PageAuthStatus }
export interface SidebarPageStoreChanged {
  t: "sidebar_page_store_changed"; page: string; scope: "page" | "member"; key: string; value?: Json; entry_rev: number; removed: boolean; updated_at: number;
}
/**
 * A View's Data Contract slot changed (Foundations F2): read it again (`invalidate`), its binding moved on (`reset`: a
 * new `generation`, the lease let go) or it can no longer be read (`unavailable`). No row and no source in it.
 */
export interface ViewContractChanged { t: "view_contract_changed"; page: string; slot: string; seq: number; kind: "invalidate" | "reset" | "unavailable"; generation: number }
/** What a node's machine has: `node`, `at`, `harnesses` (with `signed_in`), `git` (forge, cli, host, login), `repos` and `installing`. */
export interface FoundGot { t: "found"; req: number; found: Row }
/** One changed file: what @pierre/diffs takes (`patch`) and @pierre/trees shows (`path`, `status`). */
export interface ChangedFile { path: string; old_path?: string; status: string; additions: number; deletions: number; binary: boolean; patch: string }
/** A failing check's line or a review comment, pinned to lines of the new side. */
export interface DiffNote { path: string; line: number; end_line?: number; kind: "check" | "review" | string; text: string; by?: string; link?: string }
export interface ChangesGot { t: "changes"; req: number; thread: string; branch?: string | null; files: ChangedFile[]; additions: number; deletions: number; truncated: boolean; notes: DiffNote[] }
/** A few plain lines on a project since `since`, the revision the member had seen. */
export interface SinceSeenGot { t: "since_seen"; req: number; project: string; lines: string[]; since: Rev }
/** One `channel.send` a thread made: its words, the channel, and the contact it went to (none: the member). */
export interface SentOnChannel {
  seq: number;
  at: number;
  channel: string;
  contact?: string;
  /** It went to the member, on his own assistant line. */
  member?: boolean;
  messages: string[];
  /** The files it carried, by name alone. */
  attachments?: string[];
}
/** What a thread sent on a channel, oldest first, as of `rev`. */
export interface ChannelSentGot { t: "channel_sent"; req: number; thread: string; rev: Rev; sent: SentOnChannel[] }
/** What a board read answered, whole, as the read gives it. */
export interface BoardGot { t: "board_got"; req: number; rev: Rev; name: string; result: Json }
/** Messages that changed on the board on screen (new, or their labels, task, acks or replies moved), at most 256; `from`..`to` their seqs. */
export interface BoardFrame { t: "board_frame"; project: string; rev: Rev; from: number; to: number; msgs: Row[] }
/**
 * More changed than frames carry, or a slow line's queued frames collapsed: the client reads `from`..`to` itself.
 * `from` is one past the newest seq sent, `to` the head at `rev`; `from` past `to`: no range to page, the client reads
 * the board afresh, its newest page in place of all it holds. Either only older messages changed, or what it holds is
 * of a record since rolled back, and may be gone.
 */
export interface BoardGap { t: "board_gap"; project: string; rev: Rev; from: number; to: number }
/**
 * A watched message board changed at `rev`: these channels were made or posted in. `schedules`: a schedule of the
 * board was set, fired or ended. `tasks`: a task or lease moved in a channel outside the scope watched, which no
 * frame carries to this client. Each is absent when false; with either, `channels` may be empty. A client also reads
 * its leases again on any `board_gap`, whatever its scope: a task may have moved in what the gap skipped.
 */
export interface BoardChanged { t: "board"; project: string; rev: Rev; channels: string[]; schedules?: boolean; tasks?: boolean }
/**
 * Deliverables or agents' pages of a watched scope changed at `rev`, in one place (`project` absent: outside projects).
 * `deliverables`: those that changed, themselves or in a revision or a note, at most 64. `pages`: pages changed there.
 * With neither, more changed than a frame names: anything in the scope watched may have.
 */
export interface DeliverablesChanged { t: "deliverables"; rev: Rev; project?: string; deliverables?: string[]; pages?: boolean }
/**
 * A subscription provider the hub knows: how its accounts are reached and signed in (`oauth` through the hub,
 * `paste`), its plans, the models a new account serves by default, and whether its terms carry a risk notice.
 */
export interface Provider {
  id: string;
  name: string;
  format: string;
  address: string;
  sign_in: "oauth" | "paste" | string;
  dialect?: string | null;
  plans: Array<{ name: string; worth: number }>;
  models: Record<string, string>;
  risk_notice: boolean;
  renew_lead_ms?: number | null;
}
export interface ProvidersGot { t: "providers"; req: number; providers: Provider[] }
/** The device a pairing link made, with its own token (shown this once) and the hub's key. */
export interface Paired { t: "paired"; device: string; member: string; token: string; hub_key: string; /** The hub offers `web_token_hardening`. */ hardens?: boolean }
/** What a line's proof signs: good for its hello alone. */
export interface DeviceChallenge { t: "device_challenge"; nonce: string }
/** The hub kept this device's key (what it calls it, and the hub's key proofs are made for), or why not. */
export interface DeviceKeyKept { t: "device_key_kept"; key?: string; hub_key?: string; error?: string }
/** Before `paired`: the link was good and a signed-in member is asked to approve this screen, until `expires_at`. */
export interface PairWaiting { t: "pair_waiting"; request: string; expires_at: number }
/** What a secret intake token asks for: never a value, only what the form draws. */
export interface SecretIntakeSpec {
  title: string;
  what: string;
  requester: string;
  name: string;
  secret_kind: string;
  label?: string | null;
  fields: Json[];
  scope?: string | null;
  expires_at: number;
  /** The assistant's name, said as where the secret goes; left out by an older hub. */
  assistant_name?: string | null;
  /** The assistant's picture (`data:image/...;base64,...`), where one is set and at most 512 KiB. */
  assistant_picture?: string | null;
  /** What the form is for; left out, a secret to keep (`intake`). */
  mode?: SecretIntakeMode;
  /** An unlock's: what the item is unlocked for, and where. */
  action?: VaultUnlockAction | null;
  target?: string | null;
  /** A spend's, in minor units, with its currency. */
  amount?: number | null;
  currency?: string | null;
  /**
   * A vault card saved on file: with whom, why and on what terms. The same hub says the risk as `what` and the merchant as
   * `target`, for a form from before this.
   */
  card_save?: CardSaveTerms | null;
  /** The card's label, never its number. */
  card_label?: string | null;
  /** An unlock's: how many wrong passwords the link still takes. */
  attempts_remaining?: number | null;
  /** A card's share, as it stands now: what a `card_approve` form shows. */
  card?: CardApprovalSpec | null;
}
/** Who a vault card is put on file with, why, and what they say they will charge (`CardSaveSpec`). */
export interface CardSaveTerms { vendor: string; purpose: string; billing_terms?: string | null }
/** What a one-use end-to-end form is for (`SecretIntakeMode`). */
export type SecretIntakeMode = "intake" | "vault_unlock" | "vault_password_setup" | "card_approve";
/** An answer to a card's share, by its option's id. */
export type CardShareChoice = "allow_once" | "always" | "in_app_only" | "decline";
/** A card's share: the link's terms as the hub kept them, and the answers its ask takes now, in order (`CardApprovalSpec`). */
export interface CardApprovalSpec {
  title: string;
  kind: string;
  /** Left out: the link never ends. */
  expires_in_days?: number | null;
  expires_label: string;
  /** Whose password the link has as asked; left out, none. */
  password?: "member" | "agent" | null;
  /** The member's own password is taken off, or replaced by the agent's. */
  replaces_yours: boolean;
  preview_hidden: boolean;
  /** The link is out already: a no leaves it out. */
  already_public: boolean;
  options: Array<{ id: string; label: string }>;
}
/** What a vault item is unlocked for (`VaultUnlockAction`); `use`: whichever its kind takes. */
export type VaultUnlockAction = "card_fill" | "login_fill" | "totp" | "secret_env" | "use";
/**
 * Where a submitted secret was kept: its name, kind, label and safe metadata (never the value). An unlock's says until
 * when it lasts, or that it was `denied`; a setup's, the recovery key, told this once; a card share's, in `meta`, its
 * `choice` and whether a password was set (`password_set`), never the password.
 */
export interface SecretIntakeKept { name: string; kind: string; label?: string | null; meta?: Json; unlocked_until?: number | null; denied?: boolean; recovery_key?: string | null }
/** The workspace row's `vault_lock` (`VaultLockSettings`): left out while no Vault password is on. */
export interface VaultLockSettings { enabled: boolean; channels_may_unlock: boolean }
/** An ask part that unlocks one vault item for one use (`PartSpec::VaultUnlock`). `secret_kind`: the item's, as the hub stamps it; none from an older hub. */
export interface VaultUnlockSpec { kind: "vault_unlock"; secret: string; action?: VaultUnlockAction; reason: string; target?: string | null; secret_kind?: SecretKind | null }
/** An ask part that saves one vault card on file with a merchant, nothing charged now (`PartSpec::CardSave`). */
export interface CardSavePartSpec extends CardSaveTerms { kind: "card_save"; card: string }
/** The Vault password's commands and what each carries, as `pill_proto::vault` has them. None is ever kept on the device (`ALWAYS_SECRET`). */
export interface VaultPasswordCommands {
  "vault.lock_status": { settings_token?: string };
  "vault.password_enable": { password: string };
  "vault.password_change": { current_password?: string; recovery_key?: string; new_password: string; rotate_recovery_key?: boolean };
  "vault.password_disable": { password?: string; recovery_key?: string };
  "vault.password_set_options": { channels_may_unlock: boolean; settings_token?: string };
  "vault.settings_unlock": { password?: string; recovery_key?: string };
  "vault.settings_lock": { settings_token?: string };
  "vault.unlock_for_ask": { ask: string; part: string; password?: string; recovery_key?: string; deny?: boolean; expect_rev?: number };
  /** `secret`: the new login's payload, as `ask.answer`'s `given` carries one. */
  "vault.replace_secret_for_ask": { ask: string; part: string; secret: string; password?: string; recovery_key?: string; expect_rev?: number };
}
/** The answer to `secret_intake`: the spec, or where it was kept, or why not. Then the line closes. */
export interface SecretIntakeReply { t: "secret_intake_reply"; ok: boolean; spec?: SecretIntakeSpec; kept?: SecretIntakeKept; error?: string }
/** The answer to a read, as its tool gives it. */
export interface ReadGot { t: "read_got"; req: number; answer: Json }
/** The dashboard's columnar view (`docs/usage.md`): read by `usage.ts`. */
export interface UsageDashboardGot { t: "usage_dashboard"; req: number; view: Json }
/** What was written since `from`, up to `watermark`: applied to a view at `from`. */
/** How far a harness's history import has come. */
export interface UsageImporting { harness: string; done: number; total: number }
/**
 * New usage since the last tick. `importing`: the history imports as they stand now, when that changed (a tick
 * may carry only this). `changed`: the time zone, a price or a plan changed, and every view is read again.
 */
export interface UsageTickFrame { t: "usage_tick"; from: number; watermark: number; at: number; deltas: UsageDelta[]; dims?: UsageDim[]; importing?: UsageImporting[]; changed?: boolean }
export interface UsageSettingsGot { t: "usage_settings"; req: number; settings: Json }
/** What a dictation gave: `text` is cleaned where cleanup worked, else as spoken. */
export interface DictationResultGot {
  t: "dictation_result"; req: number; ok: boolean; text?: string; raw_text?: string; cleaned_text?: string; used_cleanup?: boolean;
  cleanup_warning?: string; provider?: string; model?: string; duration_ms?: number; error?: string; needs_setup?: boolean;
}
export interface DictationStatusGot { t: "dictation_status"; req: number; status: Json }
/** How read aloud stands on the hub. */
export interface TtsStatusGot { t: "tts_status"; req: number; status: Json }
/** A spoken session began: its audio follows. */
export interface TtsStartedFrame { t: "tts_started"; req: number; session_id: string }
/** A piece of a spoken session's audio, whole on its own, `seq` from 0 with no gap. */
export interface TtsChunkFrame { t: "tts_chunk"; session_id: string; seq: number; audio_base64: string; mime_type: string; sample_rate: number; channels: number }
/** A spoken session's audio is all sent. */
export interface TtsEndFrame { t: "tts_end"; session_id: string }
/** A spoken session could not begin (`req` set), or stopped. */
export interface TtsErrorFrame { t: "tts_error"; req?: number; session_id: string; error: string }
/** What is asked of a harness's own account on a machine. */
export type HarnessSignInAction = "status" | "start" | "cancel" | "logout";
/** One window of a subscription's usage: `used_percent` is above 100 when over quota. */
export interface HarnessSignInUsageWindow { label: string; used_percent: number; resets_at_ms?: number }
export interface HarnessSignInUsage { tier: string; windows: HarnessSignInUsageWindow[] }
/**
 * How a harness's own account stands on one machine. `state` is `signed_in`, `signed_out`, `waiting`, `not_installed` or
 * `error` (the machine's), or `offline` or `unsupported` (the hub's); open, for a newer one's. `verification_url` and
 * `user_code` are said only while a sign-in waits.
 */
export interface NodeHarnessSignIn {
  node: string; name: string; online: boolean; supported: boolean; state: string; label?: string; avatar_url?: string;
  verification_url?: string; user_code?: string; usage?: HarnessSignInUsage; error?: string;
}
export interface HarnessSignInGot { t: "harness_sign_in"; req: number; harness: string; nodes: NodeHarnessSignIn[] }
/** What is asked of an installed harness's CLI on a machine. `apply` and `cancel` name the machine. */
export type HarnessUpdatesAction = "status" | "check" | "apply" | "cancel";
/**
 * How an installed harness's CLI stands on one machine. `state` is `current`, `available`, `manual`, `updating`, `checking`,
 * `unknown`, `not_installed` or `error` (the machine's), or `offline` or `unsupported` (the hub's); open, for a newer one's.
 * `manual_command` says how to update it by hand where the machine cannot; `checked_at` is in ms since the epoch;
 * `wait_reason`, while `updating`, why it waits (for running chats to end, say). An update answers within seconds: one that
 * waits says `updating` and goes on, and `status` tells how it goes.
 */
export interface NodeHarnessUpdate {
  node: string; name: string; online: boolean; supported: boolean; state: string; installed_version?: string; latest_version?: string;
  can_apply: boolean; manual_command?: string; checked_at?: number; error?: string; wait_reason?: string;
}
export interface HarnessUpdatesGot { t: "harness_updates"; req: number; harness: string; nodes: NodeHarnessUpdate[] }
/** A standalone terminal as its node says it is (`pill_proto::terminal::TerminalSessionInfo`). */
export interface TerminalSessionInfo {
  id: string; node: string; cwd: string; shell: string; cols: number; rows: number; title?: string; program?: string;
  busy: boolean; exited: boolean; exit_code?: number; created_at: number; host_replies: boolean;
  /** Its node reads its machine's clipboard for the owner; left out by a node or hub from before that. */
  clipboard_read?: boolean;
}
/**
 * What happened in a terminal (`pill_proto::terminal::TerminalEventKind`): output (raw PTY bytes in base64, numbered by
 * `seq` from 1), its shell's exit, how it stands, `lagged` (output from `earliest_seq` could not be sent whole: reset
 * the screen and subscribe again with no `after_seq`), or its node gone or back (`node_state`: subscribe again from
 * the last `seq` held once it is back), or input refused (`input_refused`). One from a newer hub is `unknown`.
 */
export type TerminalEventKind =
  | { kind: "data"; seq: number; data_b64: string }
  | { kind: "exit"; seq: number; exit_code: number; signal?: string }
  | { kind: "status"; busy: boolean; exited: boolean; program?: string; cwd?: string; title?: string }
  | { kind: "lagged"; earliest_seq: number }
  | { kind: "node_state"; online: boolean }
  /** Input `viewer_id` numbered `seq` was not written and never will be (`reason`); input sent again under a number already written is no refusal. */
  | { kind: "input_refused"; viewer_id: string; seq: number; reason: string }
  | { kind: "unknown" };
/** A machine a list of terminals could not hear from, and why. */
export interface TerminalNodeNote { node: string; reason: string }
export interface TerminalOpenedGot { t: "terminal_opened"; req: number; session: TerminalSessionInfo }
export interface TerminalListedGot { t: "terminal_listed"; req: number; sessions: TerminalSessionInfo[]; notes?: TerminalNodeNote[] }
export interface TerminalSubscribedGot { t: "terminal_subscribed"; req: number; session: TerminalSessionInfo }
export interface TerminalStatusGot { t: "terminal_status"; req: number; session: TerminalSessionInfo }
/** The text on a machine's clipboard, to the line that asked for it alone: kept nowhere, and in no log. */
export interface TerminalClipboardGot { t: "terminal_clipboard"; req: number; text: string }
export interface TerminalAckGot { t: "terminal_ack"; req: number }
/** One event of a terminal this line watches: sent only to it, kept nowhere. */
export interface TerminalEventFrame { t: "terminal_event"; node: string; terminal_id: string; event: TerminalEventKind }
// One live picture-in-picture frame of the desktop an open thread drives
// with computer use (`pill_proto::cua::CuaPipFrameEvent`): only for a thread
// this client has open, never kept.
export interface CuaPipFrame {
  t: "cua_pip"; thread_id: string; seq: number; timestamp_ms: number; mime_type: string; width: number; height: number;
  data_base64: string; active_app?: string; last_action_label?: string; cursor?: Json;
  /** What it is a picture of, from a machine that says. */
  target_kind?: "window" | "desktop";
}
/**
 * One thing a person does on a desktop they took over (`pill_proto::cua::CuaHumanInput`): points from 0 to 1 across and
 * down its live picture, a scroll in notches right and down, `text` 4096 characters at most.
 */
export type CuaHumanInput =
  | { kind: "click"; x: number; y: number; button?: "left" | "right" | "middle"; count?: number; modifiers?: string[] }
  | { kind: "drag"; x1: number; y1: number; x2: number; y2: number }
  | { kind: "scroll"; x: number; y: number; dx: number; dy: number }
  | { kind: "type_text"; text: string }
  | { kind: "press_key"; key: string; modifiers?: string[] }
  | { kind: "focus_target" };
/**
 * A live screen of an open thread whose pictures the hub holds back from this line (`pill_proto::client::LiveScreenHeld`):
 * what the newest shows, in words. `session_id`: the metered session whose screen it is; none, the desktop the thread
 * drives. `seq` is the number of the picture the words were first said of: the one that comes once asked for has this
 * number or a later one. `ended`: the screen is no more, nothing of it is held back, and there are no words.
 */
export interface LiveScreenHeldFrame {
  t: "live_screen_held"; thread_id: string; session_id?: string; seq: number; timestamp_ms: Millis;
  active_app?: string; last_action_label?: string; url?: string; ended?: boolean;
}
export type LiveScreenHeld = Omit<LiveScreenHeldFrame, "t" | "ended">;
/** What a metered integration session is (`pill_proto::integration_sessions::IntegrationSessionKind`); open, for a newer one's. */
export type IntegrationSessionKind = "run_cloud_ios" | "run_cloud_android" | "browser_use_cloud" | "vault_unlock" | "sandbox_desktop" | "sandbox_android";
export type IntegrationSessionState = "active" | "stopping" | "stopped" | "reaped" | "teardown_failed";
export type IntegrationSessionStopReason =
  | "manual" | "idle_ttl" | "hard_ttl" | "thread_settled" | "thread_archived" | "thread_crashed" | "provider_closed" | "hub_recovery";
/** A metered session an integration holds open (`IntegrationSessionRow`): never a secret or a CDP address. */
export interface IntegrationSessionRow {
  id: string; kind: IntegrationSessionKind; integration_id: string; profile_id?: string | null; thread_id?: string | null;
  project_id?: string | null; node_id?: string | null; provider_session_id: string; label: string; live_url?: string | null;
  state: IntegrationSessionState; stop_reason?: IntegrationSessionStopReason | null; error?: string | null; started_at: Millis;
  last_activity_at: Millis; idle_ttl_ms: number; expires_at?: Millis | null; stopped_at?: Millis | null; frame_count: number;
  /** A cloud sandbox's screen alone: what it runs, how it is watched, its size, and who drives it. */
  sandbox_os?: "linux" | "macos" | "windows" | "android" | null; live_stream_mode?: "vnc" | "iframe" | "frames" | null;
  width?: number | null; height?: number | null; controller?: "agent" | "human" | null; agent_paused?: boolean | null;
  sandbox_provider?: string | null; sandbox_made?: boolean | null;
  created_rev: Rev; rev: Rev;
}
/**
 * One live frame of a metered session's screen (`IntegrationPipFrameEvent`): only for a thread this client has open,
 * never kept. `url` is the page a cloud browser shows (`https://` alone).
 */
export interface IntegrationPipFrame {
  t: "integration_pip"; session_id: string; thread_id?: string; kind: IntegrationSessionKind; seq: number; timestamp_ms: Millis;
  mime_type: string; width: number; height: number; data_base64: string; last_action_label?: string; url?: string;
}
export type IntegrationPipFrameEvent = Omit<IntegrationPipFrame, "t">;
/**
 * A session's newest frames, oldest first (`get` `integration_session_frames`). While the session is active, a cloud
 * browser's whole live view (`live_url`, its query with it: a bearer address) and its number: held in memory alone.
 */
export interface IntegrationSessionFramesGot { t: "integration_session_frames"; req: number; session_id: string; frames: IntegrationPipFrameEvent[]; live_url?: string; live_url_seq?: number }
/**
 * A cloud browser's whole live view as it arrives or rotates (`IntegrationSessionLiveUrlEvent`): only for a thread this
 * client has open, never kept (no disk, no outbox, no log). `seq` grows with each new address.
 */
export interface IntegrationSessionLiveUrlFrame { t: "integration_session_live_url"; session_id: string; thread_id?: string; seq: number; live_url: string }
export type IntegrationSessionLiveUrlEvent = Omit<IntegrationSessionLiveUrlFrame, "t">;
/** A lock-screen answer: only for an ask of one approval part. */
export interface QuickApprove { ask_id: string; approve_label: string; decline_label: string; approve_value: string; decline_value: string }
/** The reply field on the assistant's In-app message: a reply typed there is sent on that In-app channel (`channel.in_app_send`). */
export interface QuickReplyField { channel: string; reply_label: string; placeholder: string }
/** The older name of `QuickReplyField`, kept so code that names it still builds. */
export type QuickReply = QuickReplyField;
/**
 * A notification, for a client that said `notifications_v1`: the same JSON a push seals (`pill.push.v1`). Kept nowhere.
 * `kind` is a category's (`inbox_notice`, `inbox_ask_blocking`, `inbox_ask_nonblocking`, `thread_done`, `discussion_done`,
 * `agent_activity`, `task_done`, `agent_ping`, `in_app_assistant`, `update_available`) or `dismiss`. `sound` is `default`, `subtle` or `none`.
 */
export interface NotifyFrame {
  t: "notify"; v: number; id: string; kind: string; title?: string; body?: string; project_id?: string; project_name?: string;
  deep_link?: string; collapse_id?: string; badge?: number; sound?: string; quick_approve?: QuickApprove; quick_reply?: QuickReplyField;
}
/** Notifications with this collapse id leave the screen; an empty one names none, and only the badge is set. `badge` is what still waits. */
export interface NotifyDismissFrame { t: "notify_dismiss"; collapse_id: string; badge: number }
export const HEALTH_KEY = "workspace";
export interface Unknown { t: "unknown" }
export type HubFrame =
  | Welcome | Rows | CaughtUp | Behind | Done | Refused | Pieces | OnePiece | Warm | DetailReply | Got | FilesGot | PageRead | PictureRead | SettingsGot
  | Failed
  | Pong | Bye | HealthFrame | SignInLink | VerificationRequiredFrame | VerificationClearedFrame | OauthCapture | FoundGot | ChangesGot | SinceSeenGot | ChannelSentGot | BoardGot | BoardFrame | BoardGap | BoardChanged | DeliverablesChanged | ProvidersGot | Paired | PairWaiting | DeviceChallenge | DeviceKeyKept | SecretIntakeReply | ReadGot
  | UsageDashboardGot | UsageTickFrame | UsageSettingsGot | DictationResultGot | DictationStatusGot | TtsStatusGot | TtsStartedFrame | TtsChunkFrame | TtsEndFrame | TtsErrorFrame | HarnessSignInGot | HarnessUpdatesGot | CuaPipFrame | LiveScreenHeldFrame | IntegrationPipFrame | IntegrationSessionFramesGot | IntegrationSessionLiveUrlFrame | NotifyFrame | NotifyDismissFrame | SidebarPageStoreChanged | ViewContractChanged | SidebarPageAuthGot | SidebarPageAuthChanged | PageGot
  | TerminalOpenedGot | TerminalListedGot | TerminalSubscribedGot | TerminalStatusGot | TerminalAckGot | TerminalEventFrame | TerminalClipboardGot | Unknown;

// ------------------------------------------------------------ reading, writing

/** The fields of each frame, in the order the hub writes them. */
export const CLIENT_FIELDS: Readonly<Record<ClientFrame["t"], readonly string[]>> = {
  hello: ["token", "have", "project", "tails", "parts", "version", "min_version", "max_version", "features", "low_bandwidth", "proof"],
  pair: ["token", "name", "hub_key", "os", "client"],
  secret_intake: ["op", "token", "hub_key", "label", "payload", "deny", "use_recovery_key"],
  view: ["project"],
  open: ["thread", "have"],
  close: ["thread"],
  page: ["req", "thread", "before", "after", "around", "limit"],
  detail: ["req", "thread", "seq"],
  get: ["req", "what", "id", "rate", "seq", "pcm_b64", "place", "project", "since", "threads", "items", "home_only", "bucket", "outcome", "no_outcome", "path", "after", "limit", "offset", "length", "page", "version", "at", "node", "folders", "fresh", "thread", "scope", "base", "name", "args", "range", "tz", "group_by", "filter", "live", "change", "audio_base64", "mime_type", "filename", "skip_cleanup", "harness", "provider", "action", "query", "hidden_hub", "contact", "channel", "routine", "origin_thread", "search_kind", "session_id", "refresh_live_url", "text", "voice", "event"],
  cmd: ["id", "name", "args", "expect"],
  ping: ["n"],
  pace: ["low_bandwidth", "defer_live_screens", "live_screen_threads", "live_screens_received"],
  board: ["project", "scope", "after", "rev"],
  deliverables: ["watch", "project"],
  focus: ["focused", "surface"],
  register_push: ["provider", "environment", "device_token", "push_public_key", "topic"],
  unregister_push: [],
  device_prove: [],
  device_key_add: ["public_key", "token"],
};

export const HUB_FIELDS: Readonly<Record<Exclude<HubFrame["t"], "unknown">, readonly string[]>> = {
  welcome: ["member", "rev", "batch_ms", "screenful", "warm_most", "version", "features", "app_version", "device", "hub_key", "hub_e2e_key", "relay_early_key"],
  paired: ["device", "member", "token", "hub_key", "hardens"],
  device_challenge: ["nonce"],
  device_key_kept: ["key", "hub_key", "error"],
  pair_waiting: ["request", "expires_at"],
  secret_intake_reply: ["ok", "spec", "kept", "error"],
  read_got: ["req", "answer"],
  rows: ["from", "to", "reset", "changes", "slim", "catch_up_total", "part_total", "other_items"],
  caught_up: ["rev", "part", "other_items"],
  behind: ["from"],
  done: ["id", "rev", "output", "again"],
  refused: ["id", "reason", "rejected"],
  pieces: ["thread", "after", "pieces", "req", "live", "has_older", "has_newer", "window"],
  piece: ["thread", "p"],
  warm: ["threads"],
  detail: ["req", "thread", "seq", "detail"],
  got: ["req", "rev", "rows"],
  files: ["req", "page", "piece"],
  page_read: ["req", "rev", "page", "version", "content", "notes", "open_notes"],
  picture_read: ["req", "at", "media_type", "data"],
  settings: ["req", "settings", "not_commands"],
  failed: ["req", "thread", "reason"],
  pong: ["n"],
  bye: ["why", "reason", "to"],
  health: ["row"],
  sign_in_link: ["account", "link", "code"],
  verification_required: ["thread", "harness", "reason", "verification_url", "credentials_cleared", "expires_at"],
  verification_cleared: ["thread"],
  oauth_capture: ["account", "flow_id", "state", "port"],
  found: ["req", "found"],
  changes: ["req", "thread", "branch", "files", "additions", "deletions", "truncated", "notes"],
  since_seen: ["req", "project", "lines", "since"],
  channel_sent: ["req", "thread", "rev", "sent"],
  board_got: ["req", "rev", "name", "result"],
  board_frame: ["project", "rev", "from", "to", "msgs"],
  board_gap: ["project", "rev", "from", "to"],
  board: ["project", "rev", "channels", "schedules", "tasks"],
  deliverables: ["rev", "project", "deliverables", "pages"],
  providers: ["req", "providers"],
  usage_dashboard: ["req", "view"],
  usage_tick: ["from", "watermark", "at", "deltas", "dims", "importing", "changed"],
  usage_settings: ["req", "settings"],
  dictation_result: ["req", "ok", "text", "raw_text", "cleaned_text", "used_cleanup", "cleanup_warning", "provider", "model", "duration_ms", "error", "needs_setup"],
  dictation_status: ["req", "status"],
  tts_status: ["req", "status"],
  tts_started: ["req", "session_id"],
  tts_chunk: ["session_id", "seq", "audio_base64", "mime_type", "sample_rate", "channels"],
  tts_end: ["session_id"],
  tts_error: ["req", "session_id", "error"],
  harness_sign_in: ["req", "harness", "nodes"],
  harness_updates: ["req", "harness", "nodes"],
  cua_pip: ["thread_id", "seq", "timestamp_ms", "mime_type", "width", "height", "data_base64", "active_app", "last_action_label", "cursor", "target_kind"],
  live_screen_held: ["thread_id", "session_id", "seq", "timestamp_ms", "active_app", "last_action_label", "url", "ended"],
  integration_pip: ["session_id", "thread_id", "kind", "seq", "timestamp_ms", "mime_type", "width", "height", "data_base64", "last_action_label", "url"],
  integration_session_frames: ["req", "session_id", "frames", "live_url", "live_url_seq"],
  integration_session_live_url: ["session_id", "thread_id", "seq", "live_url"],
  notify: ["v", "id", "kind", "title", "body", "project_id", "project_name", "deep_link", "collapse_id", "badge", "sound", "quick_approve", "quick_reply"],
  notify_dismiss: ["collapse_id", "badge"],
  sidebar_page_store_changed: ["page", "scope", "key", "value", "entry_rev", "removed", "updated_at"],
  view_contract_changed: ["page", "slot", "seq", "kind", "generation"],
  sidebar_page_auth: ["req", "status", "items"],
  sidebar_page_auth_changed: ["page", "status"],
  threads_page: ["req", "rev", "rows", "total", "has_more", "next_cursor"],
  notices_page: ["req", "rev", "rows", "total", "has_more", "next_cursor"],
  items_page: ["req", "rev", "rows", "total", "has_more", "next_cursor"],
  terminal_opened: ["req", "session"],
  terminal_listed: ["req", "sessions", "notes"],
  terminal_subscribed: ["req", "session"],
  terminal_status: ["req", "session"],
  terminal_ack: ["req"],
  terminal_event: ["node", "terminal_id", "event"],
  terminal_clipboard: ["req", "text"],
};

export const PIECE_FIELDS: readonly string[] = ["seq", "first", "at", "block", "open", "entry", "turn", "ask", "retract", "sent_seq"];
const HAVE_FIELDS: readonly string[] = ["core", "open", "threads"];

function pick(source: Record<string, unknown>, fields: readonly string[], into: Record<string, unknown>) {
  for (const f of fields) if (source[f] !== undefined) into[f] = source[f];
  return into;
}

export function readPiece(source: unknown): Piece {
  return pick(source as Record<string, unknown>, PIECE_FIELDS, {}) as unknown as Piece;
}

/** A hub's frame from its parsed JSON: known fields only. */
export function readHub(source: unknown): HubFrame {
  const o = source as Record<string, unknown>;
  const t = typeof o?.t === "string" ? o.t : "";
  // Own keys only: `toString`, `constructor` or `__proto__` is no frame kind, and reading one off the object literal
  // would hand back a function (or Object.prototype) where a field list is wanted.
  const fields = Object.hasOwn(HUB_FIELDS, t) ? (HUB_FIELDS as Record<string, readonly string[] | undefined>)[t] : undefined;
  if (!fields) return { t: "unknown" };
  const out = pick(o, fields, { t }) as Record<string, unknown>;
  if (t === "pieces" && Array.isArray(out.pieces)) out.pieces = (out.pieces as unknown[]).map(readPiece);
  if (t === "piece" && out.p) out.p = readPiece(out.p);
  return out as unknown as HubFrame;
}

/** A client's frame from its parsed JSON: known fields only. */
export function readClient(source: unknown): ClientFrame | Unknown {
  const o = source as Record<string, unknown>;
  const t = typeof o?.t === "string" ? o.t : "";
  const fields = Object.hasOwn(CLIENT_FIELDS, t) ? (CLIENT_FIELDS as Record<string, readonly string[] | undefined>)[t] : undefined;
  if (!fields) return { t: "unknown" };
  const out = pick(o, fields, { t }) as Record<string, unknown>;
  if (t === "hello" && out.have) out.have = pick(out.have as Record<string, unknown>, HAVE_FIELDS, {});
  return out as unknown as ClientFrame;
}

/** A frame as JSON text, its fields in the order they are known. */
export function writeFrame(frame: ClientFrame | HubFrame): string {
  return JSON.stringify(frame);
}
