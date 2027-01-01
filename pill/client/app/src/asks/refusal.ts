// When the hub would not take what an ask's card sent: a dismissal, a secret, and the words of any answer
// (`refusalWords.ts`). And when Always can be offered at all: a standing approval needs a gate the ask names to cover.

import type { Row } from "@pill/sync";
import { REMOTE_GATE, parseRemoteGate, SEALED } from "../settings/remoteCommands";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";
import "../i18n/catalogs/en/asks";
import { gatesOf } from "./quick";
import { ALREADY_ANSWERED, ALREADY_WITHDRAWN, REWRITTEN, isRemoteJobChange, isRewrittenRefusal, refusalWords } from "./refusalWords";

export * from "./refusalWords";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/** Said under the note when a dismissal did not reach the hub: the window stays, the note kept. */
export const NOT_DISMISSED = (): string => t("asks.no.notDismissed");

/** Said when the hub no longer keeps a file on a dismissal's note: the note is kept, the file still on it. */
export const DISMISS_FILE_GONE = (): string => t("asks.no.dismissFile");
/** Said when the thread that asked may not open a reference on a dismissal's note, or it is gone. */
export const DISMISS_REF_REFUSED = (): string => t("asks.no.dismissRef");
/** Said when a dismissal's note carries files and the hub keeps none. */
export const DISMISS_NO_FILES = (): string => t("asks.no.dismissFiles");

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
  if (ended?.[1]?.toLowerCase() === "answered") return { closed: true, words: ALREADY_ANSWERED() };
  if (ended) return { closed: true, words: ALREADY_WITHDRAWN() };
  const r = reason.toLowerCase();
  if (r.includes("keeps no files")) return { closed: false, words: DISMISS_NO_FILES() };
  if (r.includes("no file") && (r.includes("is kept") || r.includes("attachment.upload"))) return { closed: false, words: DISMISS_FILE_GONE() };
  const gone = NOT_THERE.exec(reason)?.[1];
  if (sent.refs && ((gone && gone !== sent.ask) || r.includes("not a reference of its own"))) return { closed: false, words: DISMISS_REF_REFUSED() };
  return { closed: false, words: NOT_DISMISSED() };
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
  if (isRewrittenRefusal(reason)) return { ...base, words: REWRITTEN(), rewritten: true };
  if (r.includes("could not be kept")) return { ...base, words: ctx.exists ? t("asks.no.secretKept") : t("asks.no.secretNone") };
  if (r.includes("no secret is kept under")) return { ...base, words: t("asks.no.nameGone", { name }), refresh: true, unpick: true, missing: true };
  if (r.includes("keeps for itself") || r.includes("holds a sign-in") || r.includes("never handed to an ask"))
    return { ...base, words: t("asks.no.nameHub", { name, who: ctx.who }), keep: false, refresh: true, unpick: true, block: true };
  // Kept for work this ask does not share: a pick drops that name from this part's choices; a value pasted under the
  // asked name would be refused the same again (the hub: "keep this one under a new name"), so the field empties.
  if (r.includes("does not share") || r.includes("across a compartment")) {
    if (ctx.picked) return { ...base, words: t("asks.no.nameOther", { name }), unpick: true, block: true };
    return { ...base, words: t("asks.no.nameWork", { name, who: ctx.who }), keep: false, block: true };
  }
  // Over a locked secret with something the ask does not show (a login, a card, a custom secret's or a one-time code's
  // other fields): refused the same until it is changed in Settings, and still there to pick.
  if (r.includes("locked by the vault password")) return { ...base, words: t("asks.no.nameLocked", { name }), keep: false };
  if (r.includes("could not be read")) return { ...base, words: t("asks.no.nameUnread", { name, who: ctx.who }), keep: false };
  // A login with every website it can hold takes no other: the same answer is refused again until its website is blank.
  const full = /at most (\d+) urls, and this one has them already/.exec(r);
  if (full) return { ...base, words: t("asks.no.nameFull", { name, n: full[1]! }) };
  // With what is kept under the name, past what one secret holds: the same again never fits. A shorter value may, so that
  // stays to be changed; its fields are the asker's.
  // "has 1 to" is an older hub's, over a secret kept already; with none kept it is only an answer with no field filled.
  const fields = /at most (\d+) fields/.exec(r) ?? (ctx.exists ? /has 1 to (\d+) fields/.exec(r) : null);
  if (fields) return { ...base, words: t("asks.no.nameFields", { name, n: fields[1]!, who: ctx.who }), keep: false };
  if (/at most \d+ kib, and with what is kept/.test(r)) return { ...base, words: t("asks.no.nameBig", { name }) };
  if (/at most \d+ kib/.test(r)) return { ...base, words: t("asks.secret.tooBig") };
  if (r.includes("messaging channel")) return { ...base, words: t("asks.no.chatApp", { who: ctx.who }), keep: false };
  if (r.includes("pasted by the member alone")) return { ...base, words: t("inbox.no.onlyYou"), keep: false };
  const words = refusalWords(reason);
  if (words === ALREADY_ANSWERED()) return { ...base, words: t("asks.no.answeredValue"), keep: false };
  const ended = words === t("inbox.no.withdrawnSent") || words === t("inbox.no.someoneElse") || words === t("inbox.no.onlyYou");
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
 * refused: the asking thread reaches across a sealed compartment's wall, or is gone. Nor on an ask for several gates,
 * whatever the hub says: a standing approval covers one gate, and a yes to this ask is a yes to all of them.
 */
export function canAlways(ask: Row | null | undefined, part: Row): boolean {
  if (ask && gatesOf(ask).length > 1) return false;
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

const CHANNELS: Record<string, string> = { imessage: "iMessage", sendblue: "iMessage", whatsapp: "WhatsApp", telegram: "Telegram", slack: "Slack", discord: "Discord", get email() { return t("asks.always.email"); }, sms: "SMS" };
/** Where an Always holds, for a sentence: the project by its name, or as "this project" before it is known. */
const inHere = (project: string | null): string => (project ? t("asks.always.inProject", { project }) : t("asks.always.inThis"));

const GATE_WORDS: Record<string, string> = { get outside() { return t("asks.always.outside"); }, get spends() { return t("asks.always.spend"); }, get irreversible() { return t("asks.always.irreversible"); }, get rules() { return t("asks.always.rules"); } };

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
    const on = machine ? t("asks.always.onMachine", { machine }) : t("asks.always.onThat");
    if (remote.place === "-") return t("asks.always.remoteOn", { on, where: t("asks.always.outsideProject") });
    return t("asks.always.remoteOn", { on, where: inHere(project) });
  }
  const action = str(((part.spec ?? {}) as Row).action);
  const kept = keptScope(ask);
  const inProject = kept ? str(kept.kind) === "project" : !!str(ask?.project);
  const where = !inProject ? t("asks.always.anywhere") : inHere(project);
  const send = sendTo(action);
  if (send) {
    const channel = CHANNELS[send.channel.toLowerCase()] ?? send.channel;
    const from = send.place === "sealed" ? where : send.place === "-" ? t("asks.always.outsideProject") : inHere(project);
    return t("asks.always.messages", { contact: contact || t("asks.always.thisContact"), channel, where: from });
  }
  // A remote command's key is never said as it is: Always is not offered on it but as the command it asks to run.
  if (remoteKeyed(ask)) return t("asks.always.everyRemote", { where });
  const gate = str(ask?.gate);
  return t("asks.always.every", { kind: GATE_WORDS[gate] ?? t("asks.always.named", { gate }), where });
}
