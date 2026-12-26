// When the hub would not take an answer: why, in plain words, and what can be done. Never the record's own words,
// which name commands, fields and ids. And when Always can be offered at all: a standing approval needs a gate the
// ask names to cover.

import type { Row } from "@pill/sync";
import { REMOTE_GATE, parseRemoteGate, SEALED } from "../settings/remoteCommands";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

// What the record says when a change itself cannot be made, whoever says yes and however often.
const PERMANENT = ["not allowed:", "name the thread", "name the paths", "a task's path", "a task names", "a task never"];
// A cap on how many paths a task or a thread is let read: "at most 32 paths", "at most 128 paths node by node".
const PATHS_CAP = /\bat most \d+ paths\b/;

/** Said when the hub refused an answer because its part was rewritten since it was read (`expect_rev`). */
export const REWRITTEN = "This part was just rewritten. Check it, then answer again.";

/** Whether the hub refused an answer because its part was rewritten since it was read: the refusal is the look. */
export function isRewrittenRefusal(reason: string): boolean {
  const r = reason.toLowerCase();
  return r.includes("updated while you were answering") || r.includes("changed while it was being answered");
}

/**
 * Said when the hub refused a yes to a script approval because its programs are no longer what was shown (gap G14): the
 * card draws the proposal as it is now (nothing has to be read before answering again). Classified from the hub's own
 * reason, before it is mapped to the general words below. The words are kept as tests and the hub's reasons pin them.
 */
export const ROUTINE_CHANGED = "This routine changed since it was asked. Read it again.";

/** Whether the hub refused an answer because the routine's programs changed since they were shown (G14). */
export function isRoutineChangedRefusal(reason: string): boolean {
  const r = reason.toLowerCase();
  // Only a refusal about a routine or its programs: "read it again" or a hash on any other ask is not G14.
  if (!/\b(?:routine|programs?)\b/.test(r)) return false;
  return /\bsha-?256\b/.test(r) || r.includes("changed since it was asked") || r.includes("read it again") || /\bprograms? (?:have |has )?changed\b/.test(r) || /\bprograms? (?:are|is) no longer\b/.test(r);
}

/** Said when a part was answered before the one it follows (its `when`): the hub does not ask it yet. */
export const ANSWER_EARLIER = "Answer the earlier question first, then try again.";

/** Whether the hub refused an answer or an edit because the part is not asked under the answers it has. */
export function isInactiveRefusal(reason: string): boolean {
  return reason.toLowerCase().includes("not active under the current answers");
}

/** Said when an answer or a dismissal came after someone else had answered the ask. */
export const ALREADY_ANSWERED = "This was already answered.";
/** Said when a dismissal came after the ask was withdrawn or dismissed by someone else. */
export const ALREADY_WITHDRAWN = "This ask was already withdrawn.";
/** Said under the note when a dismissal did not reach the hub: the window stays, the note kept. */
export const NOT_DISMISSED = "The ask was not dismissed. Check the connection and try again.";

/** Said when the hub no longer keeps a file on a dismissal's note: the note is kept, the file still on it. */
export const DISMISS_FILE_GONE = "The ask was not dismissed. One of the files is no longer available: remove it, or upload it again.";
/** Said when the thread that asked may not open a reference on a dismissal's note, or it is gone. */
export const DISMISS_REF_REFUSED = "The ask was not dismissed. The thread that asked can't open one of the references: remove it and try again.";
/** Said when a dismissal's note carries files and the hub keeps none. */
export const DISMISS_NO_FILES = "The ask was not dismissed. This hub can't take files.";

/** A row the record refused as not there, by its id: `thread thr_… does not exist`. */
const NOT_THERE = /\b([a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}) does not exist/;

/**
 * Why a dismissal (`ask.withdraw`) was not taken: the ask had already ended, and how (`closed`: the window closes and
 * a toast says which), what its note carries was refused, or it was not sent. The record refuses an ask that is not open
 * with "the ask is answered" or "the ask is withdrawn", a file as one it does not keep, and a reference as not there;
 * never its words on screen. `sent`: the ask dismissed, and whether its note carries references: a row not there is one
 * of them only then, and never the ask itself.
 */
export function dismissRefusal(reason: string, sent: { ask?: string; refs?: boolean } = {}): { closed: boolean; words: string } {
  // The conflict alone: another refusal that names a withdrawal (who may withdraw an ask) is not one of these.
  const ended = /the ask is (answered|withdrawn)/i.exec(reason);
  if (ended?.[1]?.toLowerCase() === "answered") return { closed: true, words: ALREADY_ANSWERED };
  if (ended) return { closed: true, words: ALREADY_WITHDRAWN };
  const r = reason.toLowerCase();
  if (r.includes("keeps no files")) return { closed: false, words: DISMISS_NO_FILES };
  if (r.includes("no file") && (r.includes("is kept") || r.includes("attachment.upload"))) return { closed: false, words: DISMISS_FILE_GONE };
  const gone = NOT_THERE.exec(reason)?.[1];
  if (sent.refs && ((gone && gone !== sent.ask) || r.includes("not a reference of its own"))) return { closed: false, words: DISMISS_REF_REFUSED };
  return { closed: false, words: NOT_DISMISSED };
}

/** Why an answer was not taken, said to the person who gave it. */
export function refusalWords(reason: string): string {
  if (isRewrittenRefusal(reason)) return REWRITTEN;
  if (isRoutineChangedRefusal(reason)) return ROUTINE_CHANGED;
  if (isInactiveRefusal(reason)) return ANSWER_EARLIER;
  const r = reason.toLowerCase();
  // The hub says it both ways: "already answered", and a part's "that part is answered already" (take it back first).
  if (r.includes("already answered") || r.includes("answered already") || r.includes("answered or withdrawn")) return ALREADY_ANSWERED;
  if (r.includes("withdrawn")) return "This ask was withdrawn, so your answer was not sent.";
  if (r.includes("another member")) return "This ask is for someone else.";
  if (r.includes("for hive")) return "Hive answers this one.";
  if (r.includes("names none") || r.includes("`always`")) return "Always isn't available for this one. Approve it once instead.";
  if (r.includes("member's to answer")) return "Only you can answer this one.";
  // Only the refusal of blank words: every other refusal of a part's answer also names `text` "with words in it".
  if (r.includes("needs words in it")) return "Write an answer first.";
  // A `file` part's answer (the record's `takes`, the hub's `fill_answer_files`).
  if (r.includes("keeps no files")) return "This hub can't take files.";
  if (r.includes("upload at least one file")) return "Upload a file.";
  if (r.includes("this upload takes one file")) return "Only one file is needed.";
  const files = /(?:upload|uploads) at most (\d+)(?: different)? files/.exec(r);
  if (files) return `Too many files. Upload at most ${files[1]}.`;
  if (r.includes("duplicate file")) return "The same file is in there twice. Remove one.";
  if (r.includes("no file") && (r.includes("is kept") || r.includes("attachment.upload"))) return "One of the files is no longer available. Upload it again.";
  if (r.includes("a `file` part takes")) return "Upload a file, or answer in words.";
  const most = /pick at most (\d+)/.exec(r);
  if (most) return `Pick at most ${most[1]}.`;
  if (r.includes("takes one answer")) return "Pick one.";
  // A yes the record cannot apply as asked: the same yes again is refused the same way, so never "Try again". Before
  // the connection words: a missing connection row is named "connection … does not exist".
  if (r.includes("does not exist")) return "This is no longer there.";
  if (PERMANENT.some((words) => r.includes(words)) || PATHS_CAP.test(r)) return "This can't be done as asked.";
  if (r.includes("connection") || r.includes("offline") || r.includes("timed out") || r.includes("network")) return NO_CONNECTION;
  return ANSWER_NOT_SENT;
}

/** Said when an answer did not reach the hub: no connection, or it timed out. */
export const NO_CONNECTION = "Not sent: no connection to the hub. Try again.";
/** Said when an answer was not taken for a reason the hub did not name. */
export const ANSWER_NOT_SENT = "Your answer was not sent. Try again.";

/**
 * What kind of failure a toast says (#19748, item 13), from the words it says: the ask closed elsewhere (`conflict`:
 * View and Open thread), the ask or its routine rewritten since it was read (`rewritten`: Review changes), the hub not
 * reached (`offline`: Retry, with Details), or a refusal that the same press would meet again (`refused`).
 */
export type FaultKind = "conflict" | "rewritten" | "offline" | "refused";
export function faultKindOf(words: string): FaultKind {
  if (words === REWRITTEN || words === ROUTINE_CHANGED) return "rewritten";
  if (words === ALREADY_ANSWERED || words === ALREADY_WITHDRAWN || words.startsWith("This ask was withdrawn")) return "conflict";
  // Offline only when the hub was not reached: a refusal it gave (however it reads) is never Retry's to try again.
  if (words === NO_CONNECTION) return "offline";
  return "refused";
}

/** Said when Undo came after the answer was already acted on (the hub: "the answer has been used"). */
export const ALREADY_USED = "This answer was already acted on, so it can't be taken back.";
/** Said when Undo found nothing to take back (the part has no answer any more). */
export const NOTHING_TO_TAKE_BACK = "This answer was already taken back.";
/** Said when Undo's ask lost the thread that asked it. */
export const ASKER_GONE = "The thread that asked was removed, so the answer stays.";

/** Said when Undo was refused for a reason the hub did not name: never an answer's "not sent". */
export const UNDO_FAILED = "Couldn't undo that answer.";

/** Why an Undo (`ask.take_back`) was not taken, in plain words: the record's own refusals first, then an answer's. */
export function takeBackWords(reason: string): string {
  const r = reason.toLowerCase();
  if (r.includes("answer has been used")) return ALREADY_USED;
  if (r.includes("has no answer")) return NOTHING_TO_TAKE_BACK;
  if (r.includes("thread that asked was removed")) return ASKER_GONE;
  const words = refusalWords(reason);
  return words === ANSWER_NOT_SENT ? UNDO_FAILED : words;
}

/** What a refused secret answer does to the field: keeps its value to try again, or empties it. */
export type SecretRefusal = {
  /** What the member reads, never the hub's own words. */
  words: string;
  /** The value stays in the field (trying again needs no second paste); else it is emptied. */
  keep: boolean;
  /** The saved names are read again (a refusal that names a saved one). */
  refresh: boolean;
  /** Nothing stays picked among the saved ones. */
  unpick: boolean;
  /** The hub keeps a secret of this name already: the question under Replace opens, the value kept (`secret_exists`). */
  replace: boolean;
  /** The part was rewritten while it was answered: drawn again from the record. */
  rewritten: boolean;
  /** No secret is kept under this name any more: dropped from the part's saved choices (in memory). A value may still
   *  be pasted under it: never a block. */
  missing: boolean;
  /** The hub will refuse this name for this part whatever is sent (it keeps it for itself, or for work this ask does
   *  not share): dropped from the choices, and the asked name among them reads as one this ask cannot save or use. */
  block: boolean;
};

/**
 * Why a `secret` part's answer was not taken (Secret ask, the table under "The answer bar"), from the hub's reason and
 * its tagged refusal: the words, and what becomes of the value. `name`: the name the answer went under (the asked one,
 * or the saved one picked); `who`: the asking role's name; `exists`: a secret of the asked name was kept already.
 */
export function secretRefusal(
  reason: string,
  rejected: { why?: unknown; name?: unknown } | null | undefined,
  ctx: { name: string; who: string; exists: boolean; picked?: boolean },
): SecretRefusal {
  const base = { keep: true, refresh: false, unpick: false, replace: false, rewritten: false, missing: false, block: false };
  const r = reason.toLowerCase();
  const name = str(rejected?.name) || ctx.name;
  if (str(rejected?.why) === "secret_exists") return { ...base, words: "", refresh: true, replace: true };
  if (isRewrittenRefusal(reason)) return { ...base, words: REWRITTEN, rewritten: true };
  if (r.includes("could not be kept")) return { ...base, words: ctx.exists ? "Your hub could not save the secret. The one saved before is untouched. Try again." : "Your hub could not save the secret. Nothing was kept. Try again." };
  if (r.includes("no secret is kept under")) return { ...base, words: `${name} is no longer saved. Pick another, or paste a new one.`, refresh: true, unpick: true, missing: true };
  if (r.includes("keeps for itself") || r.includes("holds a sign-in") || r.includes("never handed to an ask"))
    return { ...base, words: `Your hub keeps ${name} for itself, so an ask cannot save or use it. ${ctx.who} has to ask for another name.`, keep: false, refresh: true, unpick: true, block: true };
  // Kept for work this ask does not share: a pick drops that name from this part's choices; a value pasted under the
  // asked name would be refused the same again (the hub: "keep this one under a new name"), so the field empties.
  if (r.includes("does not share") || r.includes("across a compartment")) {
    if (ctx.picked) return { ...base, words: `${name} is kept for work this ask cannot reach. Pick another, or paste a new one.`, unpick: true, block: true };
    return { ...base, words: `Your hub keeps ${name} for other work, so this ask cannot save it. ${ctx.who} has to ask for another name.`, keep: false, block: true };
  }
  if (r.includes("could not be read")) return { ...base, words: `Your hub could not read the secret saved as ${name}, so it was left as it is. ${ctx.who} has to ask for another name.`, keep: false };
  if (/at most \d+ kib/.test(r)) return { ...base, words: "That is more than a secret holds here (64 KB). Check what was pasted." };
  if (r.includes("messaging channel")) return { ...base, words: `A secret is never asked for in a chat app. ${ctx.who} has to ask in a Pill thread.`, keep: false };
  if (r.includes("pasted by the member alone")) return { ...base, words: "Only you can answer this one.", keep: false };
  const words = refusalWords(reason);
  if (words === ALREADY_ANSWERED) return { ...base, words: `${ALREADY_ANSWERED} This value was not saved.`, keep: false };
  const ended = words.startsWith("This ask was withdrawn") || words === "This ask is for someone else." || words === "Only you can answer this one.";
  return { ...base, words, keep: !ended };
}

/** Where the hub says an Always on this ask would hold (`always_scope`), or null when an older hub kept none. */
function keptScope(ask: Row | null | undefined): Row | null {
  const scope = ask?.always_scope;
  return scope && typeof scope === "object" ? (scope as Row) : null;
}

/**
 * A remote command's standing-approval key on an ask (`job.remote:<node>:<project|-|sealed>`, RC-1) as its machine and
 * where the command came from (`place`: a project's id, `-` for threads outside a project, `sealed` for a thread behind
 * a sealed wall); null for any other gate.
 */
export function remoteJobGate(ask: Row | null | undefined): { node: string; place: string } | null {
  return parseRemoteGate(ask?.gate);
}

/** Whether an ask's gate is in remote commands' reserved space at all, well-formed or not: never offered or said as a gate. */
const remoteKeyed = (ask: Row | null | undefined): boolean => str(ask?.gate).trim().startsWith(`${REMOTE_GATE}:`);

/** Whether a part is a command to run that the member is asked to start (`change` of the setting `job.start`). */
export function isRemoteJobChange(part: Row): boolean {
  const spec = (part.spec ?? {}) as Row;
  if (str(spec.kind) !== "change") return false;
  const of = (spec.of ?? {}) as Row;
  return str(of.kind) === "setting" && str(((of.command ?? {}) as Row).name) === "job.start";
}

/**
 * A remote command's key on an ask the record raised, for a command that may be always approved: never a sealed one,
 * and only for the command the key names, on that machine and not in a sandbox (as the record's own Always holds it).
 */
function remoteAlways(ask: Row | null | undefined, part: Row): { node: string; place: string } | null {
  if (!ask?.record_raised || !isRemoteJobChange(part)) return null;
  const key = remoteJobGate(ask);
  if (!key || key.place === SEALED) return null;
  const args = ((((part.spec as Row).of as Row).command as Row).args ?? {}) as Row;
  return str(args.node) === key.node && !args.sandbox ? key : null;
}

/**
 * Whether Always may be offered on a part: an approval in an ask for a gate, where the record would make the standing
 * approval (for a send, for that recipient alone), or a remote command the record asked about under its machine's key
 * (the standing approval then covers that machine from where the command came). Never where the hub says it is
 * refused: the asking thread reaches across a sealed compartment's wall, or is gone.
 */
export function canAlways(ask: Row | null | undefined, part: Row): boolean {
  const spec = (part.spec ?? {}) as Row;
  // An approval under a remote command's key is never offered Always as a gate's: only as the command it asks to run.
  const approve = str(spec.kind) === "approve" && !!str(ask?.gate) && !remoteKeyed(ask);
  if (!approve && !remoteAlways(ask, part)) return false;
  return str(keptScope(ask)?.kind) !== "refused";
}

/**
 * The project an Always on this ask would hold in, by id: the one the hub keeps (`always_scope`), which for a helper
 * outside projects is the project it works for; null for the workspace or a refused one. An older hub keeps none:
 * then the ask's own project.
 */
export function alwaysScopeProject(ask: Row | null | undefined): string | null {
  const scope = keptScope(ask);
  if (!scope) return str(ask?.project) || null;
  return str(scope.kind) === "project" ? str(scope.project) || null : null;
}

/**
 * A send's standing-approval key (`channel.send:<channel>:<contact>:<project|-|sealed>`) as its channel, its contact and
 * where its sends come from (`place`: a project's id, `-` for threads outside a project, `sealed` for a thread behind a
 * sealed wall no one project keeps). The hub matches the key whole, so a rule for it covers sends from there alone.
 */
export function sendTo(action: string): { channel: string; contact: string; place: string } | null {
  if (!action.startsWith("channel.send:")) return null;
  // The channel's own name may hold a colon: the contact and the project are the last two.
  const rest = action.slice("channel.send:".length).split(":");
  if (rest.length < 3) return null;
  const contact = rest[rest.length - 2];
  const place = rest[rest.length - 1];
  const channel = rest.slice(0, -2).join(":");
  return channel && contact && place ? { channel, contact, place } : null;
}

/** The project a send's key names, by id: none for `-` (outside a project) or `sealed`. */
const sendProject = (place: string): string | null => (place === "-" || place === "sealed" ? null : place);

/**
 * The project whose name the line under Always needs, by id: a send's own key's (what the rule covers is sends from
 * there), else where the hub keeps the ask's Always (`alwaysScopeProject`).
 */
export function alwaysLineProject(ask: Row | null | undefined, part: Row): string | null {
  const send = sendTo(str(((part.spec ?? {}) as Row).action));
  if (send && send.place !== "sealed") return sendProject(send.place);
  const remote = remoteAlways(ask, part);
  if (remote) return remote.place === "-" ? null : remote.place;
  return alwaysScopeProject(ask);
}

/** The machine whose name the line under Always needs, by id: a remote command's; null for any other ask. */
export function alwaysLineNode(ask: Row | null | undefined, part: Row): string | null {
  return remoteAlways(ask, part)?.node ?? null;
}

const CHANNELS: Record<string, string> = { imessage: "iMessage", sendblue: "iMessage", whatsapp: "WhatsApp", telegram: "Telegram", slack: "Slack", discord: "Discord", email: "email", sms: "SMS" };
const GATE_WORDS: Record<string, string> = { outside: "outside action", spends: "spend", irreversible: "action that can't be undone", rules: "rule change" };

/**
 * What Always grants, said under it before it is tapped: the standing approval the record makes covers every action
 * behind the ask's gate, where the hub says it holds (`always_scope`): one project, or anywhere in the workspace. An
 * older hub keeps none: then the ask's project, else the workspace. A send's covers every message to that one
 * recipient on that channel from where its key says (the hub matches the key whole): from threads in one project, or
 * from threads outside a project; never anywhere in the workspace. A remote command's covers every command on that
 * machine from where its key says, as a send's. `project` (`alwaysLineProject`), `contact`, `machine`
 * (`alwaysLineNode`): their names, null when not known yet.
 */
export function alwaysScope(ask: Row | null | undefined, part: Row, project: string | null, contact: string | null, machine: string | null = null): string {
  const remote = remoteAlways(ask, part);
  if (remote) {
    const on = machine ? `on ${machine}` : "on that machine";
    if (remote.place === "-") return `Always approves remote commands ${on} from threads outside a project.`;
    return `Always approves remote commands ${on} ${project ? `in ${project}` : "in this project"}.`;
  }
  const action = str(((part.spec ?? {}) as Row).action);
  const kept = keptScope(ask);
  const inProject = kept ? str(kept.kind) === "project" : !!str(ask?.project);
  const where = !inProject ? "anywhere in the workspace" : project ? `in ${project}` : "in this project";
  const send = sendTo(action);
  if (send) {
    const channel = CHANNELS[send.channel.toLowerCase()] ?? send.channel;
    const from = send.place === "sealed" ? where : send.place === "-" ? "from threads outside a project" : project ? `in ${project}` : "in this project";
    return `Always approves every message to ${contact || "this contact"} on ${channel} ${from}.`;
  }
  // A remote command's key is never said as it is: Always is not offered on it but as the command it asks to run.
  if (remoteKeyed(ask)) return `Always approves every remote command ${where}.`;
  const gate = str(ask?.gate);
  return `Always approves every ${GATE_WORDS[gate] ?? `“${gate}” action`} ${where}.`;
}
