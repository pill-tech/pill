// What a command does to the copy before the hub has answered it: the rows
// it changes, as the screen should draw them at once. The hub's answer, and
// the batch that carries the rows it changed, have the last word.
//
// Each function reads rows through `get` (the copy with every command still
// waiting already applied) and says what it puts or takes away. A command
// with no function here changes nothing ahead of its answer. `thread.send`
// (and `thread.send_attached`, queued the same way) alone also goes by what the hub's row names (the command each member's
// message came with) and, from a hub that names none, by what it saw before:
// what the thread's queue held when it was first drawn, and the hub's entry
// it took for its copy, kept for the newest 500 commands. So does a wake drawn on a thread for what the member did
// elsewhere (an ask answered or dismissed with a note, a deliverable's notes sent, `wakeEdits`): the hub's messages
// its queue held when first drawn, and the hub's message it took for its copy.

import type { Json, Row } from "./frames.js";
import { activePartIds } from "./when.js";
import { applyMemberUiPrefsPatch, heldMemberUiPrefs } from "./uiPrefs.js";

export interface Edit {
  kind: string;
  key: string;
  /** The row as it is to be drawn; `null`: it is no longer in the copy. */
  row: Row | null;
}

export interface Context {
  /** The id of the command. */
  id: string;
  /** The member whose device this is. */
  member: string;
  /** Now, in UTC milliseconds. */
  now: number;
  get(kind: string, key: string): Row | undefined;
  /**
   * Every row of a kind as `get` reads it: the copy's, with what the commands before this one drew over it (a row they
   * took away left out, one they made in).
   */
  all(kind: string): Iterable<[string, Row]>;
}

/** Every row of a kind as the context reads it. */
function rowsOf(ctx: Context, kind: string): Array<[string, Row]> {
  return [...ctx.all(kind)];
}

export type Predict = (args: Json, ctx: Context) => Edit[];

function obj(v: Json | undefined): Row {
  return v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {};
}
function str(v: Json | undefined): string | undefined {
  return typeof v === "string" ? v : undefined;
}

/** What a `thread.send` saw when it was first drawn. */
interface Look {
  /** The thread's queued messages then, by the hub's id: none of them is the hub's copy of this one. */
  before: Set<string>;
  /**
   * The device's own copies of the same words by the member then (earlier sends still on their way): the hub queues
   * their copies ahead of this one's, as it applies commands in the order they were sent.
   */
  ahead: number;
  /**
   * When the oldest send in flight here then was made, by the device's clock: this one, or the earliest of those ahead
   * (their copies are stamped with it). The hub stamped none of their copies before it.
   */
  since: number;
}
/**
 * What each `thread.send` saw when it was first drawn, by the command's id: when it is made, or read back from the
 * outbox, before the hub has it. Kept for the most recent commands only; one forgotten looks again (and takes nothing
 * the hub has by then for its copy).
 */
const looked = new Map<string, Look>();
/**
 * The hub's queued message each command took for its copy, by the hub's id: its own from then on, whichever other
 * command is still waiting, and whether or not the one that took it has been answered since.
 */
const took = new Map<string, string>();
const KEPT = 500;
const remember = <K, V>(map: Map<K, V>, key: K, value: V) => {
  map.delete(key);
  map.set(key, value);
  if (map.size > KEPT) map.delete(map.keys().next().value!);
};

/**
 * How far the device's clock may run ahead of the hub's, in milliseconds, where the hub's row names no commands (see
 * `hubsCopy`). The hub stamps a queued message with its own
 * time when it applies the send (`at`), never before the send was made: one stamped more than this before a send was
 * made is not its copy. It may be an earlier send's from this device (one ahead of it, made long before while the copy
 * stood still), or an older message (the member's from another device, come with a catch-up): older than every send
 * in flight here, only the latter. A clock further ahead than this can skip a send's own copy: then it takes nothing,
 * or, with an earlier send of the same words answered only after its batch, the copy of a later one (the same words).
 */
const SKEW = 60_000;

/**
 * How the ids of the hub's put-backs of a member's words start (`hub.steer_folded`): folded back into the queue after
 * a turn took them, or put back after a turn failed. Freshly stamped and often first, but never a send's copy, nor
 * one of a send ahead of it: the hub gives a send's copy an id of its own.
 */
const PUT_BACK = ["folded-", "failed-"];

/**
 * The command each member's message waiting in the thread's queue came with, by the message's id (`sent_with`):
 * nothing where the hub names none, as one from before it did, or with no such message waiting.
 */
function sentWith(row: Row): Row | undefined {
  const named = obj(row.sent_with);
  return named === row.sent_with && Object.keys(named).length > 0 ? named : undefined;
}

/** A queued message of these words by the member, as a row; else nothing. */
function said(q: Json | undefined, text: Json, member: string): Row | undefined {
  const m = obj(q);
  const by = obj(m.by);
  return m === q && !!member && m.text === text && by.kind === "member" && by.member === member ? m : undefined;
}

function firstLook(id: string, row: Row | undefined, text: Json, member: string, made: number): Look | undefined {
  let look = looked.get(id);
  // No thread to look at yet: nothing is known to be older than the message, so nothing is taken for its copy.
  if (!look && row) {
    const before = new Set<string>();
    let ahead = 0;
    let since = made;
    for (const q of Array.isArray(row.queued) ? row.queued : []) {
      const m = obj(q);
      if (m !== q) continue;
      if (m.local !== true) before.add(String(m.id));
      else if (said(q, text, member)) {
        ahead++;
        if (typeof m.at === "number" && m.at < since) since = m.at;
      }
    }
    look = { before, ahead, since };
    remember(looked, id, look);
  }
  return look;
}

/**
 * Which of the thread's queued messages is the hub's copy of this send (command `id`, made at `made` by the device's
 * clock), by its place. -1: none.
 *
 * Where the hub names the command each member's message came with (`sent`), the one it names with this send's, and
 * none other: not the same words sent from another device, put back by the hub, or taken before by its words alone.
 *
 * Else, as from a hub that names none: the one it took before while it is there; else, of the member's messages of
 * the same words come since it was first drawn (put-backs aside), the one after those of the sends ahead of it (each
 * taken or not), unless another command has taken it.
 *
 * One stamped more than `SKEW` before this send was made is not its copy: counted among the sends ahead when another
 * command marked or took it, passed over when it is older than every send in flight here, and otherwise a doubt
 * (an earlier send's, or another device's) that takes nothing, never risking another send's copy.
 *
 * From a hub that names no commands, the same words sent by the member from another device after `made - SKEW`, and
 * before this send reaches the hub (for a send made offline, all the while it was), are told apart from it by nothing
 * the hub's row holds: one of those that reaches the queue first may still be taken for its copy.
 */
function hubsCopy(
  queued: Json[],
  id: string,
  text: Json,
  member: string,
  made: number,
  look: Look | undefined,
  sent: Row | undefined,
): number {
  if (sent) {
    const own = queued.findIndex((q) => sent[String(obj(q).id)] === id);
    if (own >= 0) return own;
    // One it took before by its words alone, still waiting, is not its copy: the hub names another command, or none.
    for (const q of queued) if (took.get(String(obj(q).id)) === id) took.delete(String(obj(q).id));
    return -1;
  }
  const mine = queued.findIndex((q) => took.get(String(obj(q).id)) === id);
  if (mine >= 0 || !look) return mine;
  let n = 0;
  for (let at = 0; at < queued.length; at++) {
    const m = said(queued[at], text, member);
    if (!m || m.local === true || PUT_BACK.some((p) => String(m.id).startsWith(p)) || look.before.has(String(m.id))) continue;
    const owned = m.cmd !== undefined || took.has(String(m.id));
    if (!owned && typeof m.at === "number" && m.at < made - SKEW) {
      if (m.at < look.since - SKEW) continue;
      return -1;
    }
    if (n++ < look.ahead) continue;
    return m.cmd === undefined && !took.has(String(m.id)) ? at : -1;
  }
  return -1;
}

/**
 * An answer's value as the copy draws it before the hub takes it: a `secret` part's value pasted (or a saved secret
 * named) is never drawn, only the name it is kept under, as the hub will write it (`kept`).
 */
export function drawnValue(value: Json | undefined, part: Row): Json {
  if (!value || typeof value !== "object" || Array.isArray(value)) return value ?? null;
  const v = value as Row;
  if (v.kind === "model") return drawnModel(v);
  if (v.kind !== "given") return v;
  const spec = (part.spec ?? {}) as Row;
  const saved = typeof v.saved === "string" && v.saved ? v.saved : null;
  const named = typeof spec.name === "string" && spec.name ? spec.name : null;
  const kept = spec.kind === "secret" ? (saved ?? (v.secret ? named : null)) : null;
  return kept ? { kind: "given", kept } : { kind: "given" };
}

/**
 * A speed (service tier) by its canonical name, as the record keeps one (`catalog::normalize_speed`): `default` is
 * `standard`, `priority` is `fast`. None for a word of no known speed (the hub refuses it).
 */
function canonicalSpeed(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const s = raw.trim().toLowerCase();
  return s === "default" || s === "standard" ? "standard" : s === "priority" || s === "fast" ? "fast" : s === "ultrafast" || s === "flex" ? s : null;
}

/**
 * A `model` answer as the record writes it: the model picked, its name, harness and effort trimmed and an empty harness
 * or effort left out, its speed canonical (left out when none); no `model` at all for "Use default".
 */
function drawnModel(v: Row): Json {
  const m = v.model;
  if (!m || typeof m !== "object" || Array.isArray(m)) return { kind: "model" };
  const given = m as Row;
  const model: Row = { model: typeof given.model === "string" ? given.model.trim() : "" };
  for (const field of ["harness", "effort"]) {
    const said = given[field];
    if (typeof said === "string" && said.trim() !== "") model[field] = said.trim();
  }
  const speed = canonicalSpeed(given.speed);
  if (speed) model.speed = speed;
  return { kind: "model", model };
}

/**
 * Whether an answer gives a `secret` part its value (pasted, or a saved one named): the one answer never drawn before
 * the hub takes it (Secret ask, Open point 20). The part stays open, read as "Saving", "Replacing" or "Sending" where it
 * was answered, until the hub says it kept it: a tab closed meanwhile loses the value (it is sent from memory alone,
 * `disk.ts`), and no screen ever said it was saved. An answer in words to a secret part is drawn as any other.
 */
export function keepsSecret(ask: Row, a: Row): boolean {
  const v = a.value as Row | null | undefined;
  if (!v || typeof v !== "object" || v.kind !== "given") return false;
  const part = (ask.parts as Row[] | undefined)?.find((p) => p.id === a.part);
  const spec = (part?.spec ?? {}) as Row;
  return spec.kind === "secret" || (typeof v.secret === "string" && v.secret !== "") || (typeof v.saved === "string" && v.saved !== "");
}

/**
 * Whether an answer lands on a `secret_lease` part (NI-P3): never drawn before the hub takes it, whatever its value. A
 * yes is refused while the vault is locked or its unlock ran out, and the lease it mints (its id, its expiry) is the
 * hub's alone to say: drawn ahead, the part would read approved, or even active, on a lease that was never issued.
 * A `vault_unlock` part's likewise (VP-2): its yes is the hub's to give, with the Vault password. A `card_save`'s too: the
 * owner's alone, it is never drawn as allowed before the hub says it is. So is a plain yes to a
 * `spend` on a vault card while one is on (`locked`), which the hub refuses; a no, and words, are drawn as any.
 */
export function leasesSecret(ask: Row, a: Row, locked = false): boolean {
  const part = (ask.parts as Row[] | undefined)?.find((p) => p.id === a.part);
  const spec = (part?.spec ?? {}) as Row;
  if (spec.kind === "secret_lease" || spec.kind === "vault_unlock" || spec.kind === "card_save") return true;
  return locked && spec.kind === "spend" && !!spec.card && (a.value as Row | null | undefined)?.kind === "yes";
}
/** Whether a Vault password is on, as the workspace's row says. */
const vaultLocked = (ctx: Context): boolean => ((ctx.get("workspace", "workspace")?.vault_lock ?? {}) as Row).enabled === true;

/** A reference's kind on the wire, as the hub resolves it on an answer (`Resolved::kind`): an item is a task. */
const RESOLVED_KIND: Record<string, string> = { item: "task" };

/**
 * The comment an answer carries, as the hub keeps it on the answer: its words trimmed (none when empty), the ids of its
 * files (`note_files`; what the hub kept of each, `note_stored`, is the hub's alone to say), and its references by kind,
 * id and any title the client gave (`note_refs`, resolved by the hub). Each left out when there is none, as the hub
 * leaves them out.
 */
export function noteDrawn(a: Row): Row {
  const out: Row = {};
  const note = typeof a.note === "string" ? a.note.trim() : "";
  if (note) out.note = note;
  const files: string[] = [];
  for (const f of Array.isArray(a.note_files) ? a.note_files : []) if (typeof f === "string" && f && !files.includes(f)) files.push(f);
  if (files.length) out.note_files = files;
  const refs: Row[] = [];
  for (const r of Array.isArray(a.note_refs) ? (a.note_refs as Json[]).map(obj) : []) {
    const id = str(r.id);
    const kind = str(r.kind);
    if (!id || !kind) continue;
    // Own keys only: a kind named `constructor` or `toString` is drawn as itself, never as what an object inherits.
    const shown = Object.hasOwn(RESOLVED_KIND, kind) ? RESOLVED_KIND[kind]! : kind;
    if (refs.some((x) => x.id === id && x.kind === shown)) continue;
    refs.push({ kind: shown, id, title: str(r.title) ?? "", read_with: [] });
  }
  if (refs.length) out.note_refs = refs;
  return out;
}

/** An ask's parts with one part's answer drawn on it; one answered already keeps the answer it has. */
function answeredParts(ask: Row, a: Row, ctx: { member: string; now: number }): Row[] {
  return (ask.parts as Row[]).map((part): Row =>
    part.id === a.part && !part.answer
      ? {
          ...part,
          answer: {
            value: drawnValue(a.value, part),
            by: ctx.member,
            at: ctx.now,
            through: a.through ?? "",
            on: { version: null, last_message: null },
            used: null,
            ...noteDrawn(a),
          },
          asked_again: null,
        }
      : part,
  );
}

/**
 * One part's answer drawn over an ask: the part answered, and the ask gone from the copy (null) once every part asked
 * now (`when.ts`: a part a condition leaves out is not) and required has its answer, as the record decides it
 * (`Ask::active_parts`).
 */
function answerOne(ask: Row, a: Row, ctx: { member: string; now: number }): Row | null {
  // A secret's value is never drawn ahead of the hub: the ask stays as it is until the hub has kept it.
  if (keepsSecret(ask, a)) return ask;
  const parts = answeredParts(ask, a, ctx);
  const asked = activePartIds(parts);
  const answered = parts.filter((p) => p.required !== false && asked.has(String(p.id))).every((p) => p.answer);
  // An ask that is answered is no longer open, and leaves the copy.
  if (answered && ask.state === "open") return null;
  return { ...ask, parts };
}

// ------------------------------------------------------------------------------------------------ wakes drawn ahead
//
// What the member does elsewhere that the hub tells a thread (an ask answered or dismissed with a note, a deliverable's
// notes sent): drawn on that thread at once, as a message of the hub's waiting in its queue (`local`, under
// `<command>:<thread>`, `cmd` naming the command), and the thread woken where nothing holds it. Once the hub's own
// message holds what it was told (a new one, or one still waiting it was joined into, `hub.rs::told_open`), nothing
// more is drawn: the queue never lists it twice, and none is drawn again after a turn took the hub's.

/** How the hub starts what it tells a thread (`hub.rs::told`): each thing on a line of its own starting `- `. */
const WHAT_HAPPENED = "What happened:";
/** How the ids of the hub's told messages start (`hub.rs::TOLD`). */
const TOLD = "told:";

/** One thing a wake says: its words, and the start by which the hub's copy of it is known. */
interface Told {
  /** What is drawn: one thing under "What happened:", or the whole of a message of its own (`whole`). */
  text: string;
  /**
   * What the hub's copy holds of it, word for word: the whole line, or its start where the rest is the hub's to say
   * (and, for a deliverable's wake, each note's id). A copy holds every one.
   */
  heads: string[];
  /** Said once ever (it names an ask that can be dismissed only once): any copy holding it is the hub's for this one. */
  once?: boolean;
}

/** What a wake saw of the thread's queue when it was first drawn: the hub's messages there then, by id, with their words. */
const wakeLooked = new Map<string, Map<string, string>>();
/** The hub's queued message each wake took as its copy, by the wake's key (`<command>:<thread>`). */
const wakeTook = new Map<string, string>();

/**
 * How many times `head` is said in `text`: as a thing of a told message (after a line break, as `- ` and the head), or
 * anywhere in a message of its own (`told` false: a deliverable's wake may come after another's words, `fit_parts`).
 */
function saidIn(text: string, head: string, told: boolean): number {
  const said = told ? `\n- ${head}` : head;
  let n = 0;
  for (let at = text.indexOf(said); at >= 0; at = text.indexOf(said, at + 1)) n++;
  return n;
}

/** A queued message of the hub's own, as a row (never the device's copy of one); else nothing. */
function hubsOwn(q: Json | undefined): Row | undefined {
  const m = obj(q);
  return m === q && m.local !== true && obj(m.by).kind === "hub" && typeof m.id === "string" && typeof m.text === "string" ? m : undefined;
}

/**
 * Whether nothing holds the thread from a turn the wake starts: it is warm or asleep (not running, waiting for room,
 * parked or settled), its project is neither paused, stopped nor settled, and no other open ask it raised blocks it
 * (`closing`: the asks the command closes itself, left out).
 */
function wakes(ctx: Context, id: string, row: Row, closing: ReadonlySet<string>): boolean {
  if (row.state !== "warm" && row.state !== "asleep") return false;
  const project = str(row.project);
  const p = project ? ctx.get("project", project) : undefined;
  if (p && (p.state === "archived" || p.state === "paused" || p.state === "stopped")) return false;
  for (const [key, ask] of ctx.all("ask")) {
    // Its own asks alone, as the hub holds a thread (`blocked_by`) and the app reads it (`takesNow`): a merged draft's
    // thread is never held by the ask it went into.
    if (closing.has(key) || ask.state !== "open" || ask.blocking !== true) continue;
    if (str(ask.thread) === id) return false;
  }
  return true;
}

/** The threads an ask was raised from: its own, then each merged draft's, each once. */
function askThreads(ask: Row): string[] {
  const out: string[] = [];
  const own = str(ask.thread);
  if (own) out.push(own);
  for (const m of Array.isArray(ask.merged) ? (ask.merged as Json[]).map(obj) : []) {
    const t = str(m.thread);
    if (t && !out.includes(t)) out.push(t);
  }
  return out;
}

/** One message a command has the hub queue on a thread: what it says, and how. */
interface Wave {
  /** Told apart from the command's other messages to the same thread; "" for its only one (every command so far). */
  part: string;
  things: Told[];
  /** A message of its own (a deliverable's wake: its things' words, one after another), not a told one. */
  whole?: boolean;
  /** A told one that carries the member's direct word (`handsWord`), on a thread that may carry one (`mayCarry`). */
  directed?: boolean;
}

/**
 * Whether a thread may carry a member's direct word (`reduce/direct.rs::of_message`): not a contact's conversation, nor
 * one a routine opened.
 */
function mayCarry(row: Row): boolean {
  const tag = obj(row.assistant);
  return obj(row.origin).kind !== "routine" && (tag !== row.assistant || tag.contact_tier === "owner");
}

/**
 * The wakes a command has the hub queue on `thread` (`waves`), as the hub will queue them: a told message ("What
 * happened:" then each thing, the hub's `told`), or a message of its own (`whole`). Nothing for a thread the copy does
 * not hold, nor one settled (never brought back). Each is drawn under `<command>:<thread>` (and `:<part>`) until the
 * hub's message holds every thing it says, more than it did when first drawn (or at all, for a thing said `once`):
 * that is its copy, and nothing is drawn for it, then or after (a turn may take it before the answer comes). The
 * thread is woken (`running`) only where nothing holds it (`wakes`; `closing`: the asks the command closes).
 */
function wakeEdits(ctx: Context, thread: string, waves: Wave[], closing: ReadonlySet<string> = new Set()): Edit[] {
  const row = ctx.get("thread", thread);
  const queued = row && Array.isArray(row.queued) ? [...(row.queued as Row[])] : [];
  const drawn: Row[] = [];
  for (const wave of waves) {
    if (!wave.things.length) continue;
    const key = wave.part ? `${ctx.id}:${thread}:${wave.part}` : `${ctx.id}:${thread}`;
    let look = wakeLooked.get(key);
    if (!look && row) {
      look = new Map();
      for (const q of queued) {
        const m = hubsOwn(q);
        if (m) look.set(String(m.id), String(m.text));
      }
      remember(wakeLooked, key, look);
    }
    if (!row || row.state === "archived" || wakeTook.has(key)) continue;
    const told = wave.whole !== true;
    const copy = queued.find((q) => {
      const m = hubsOwn(q);
      if (!m || (told && !String(m.id).startsWith(TOLD))) return false;
      const was = look?.get(String(m.id));
      return wave.things.every((t) => t.heads.every((h) => saidIn(String(m.text), h, told) > (t.once || was === undefined ? 0 : saidIn(was, h, told))));
    });
    if (copy) {
      remember(wakeTook, key, String(copy.id));
      continue;
    }
    const text = told ? `${WHAT_HAPPENED}${wave.things.map((t) => `\n- ${t.text}`).join("")}` : wave.things.map((t) => t.text).join("\n");
    // `heads`: what the hub's copy will hold of it, word for word, so the thread's screen knows that copy as this one
    // whatever else the hub joins in with it, queued or steered (`app/src/thread/pending.ts`).
    // `directed_by`: the member's word, as the hub's message will carry it: it says which told message it joins
    // (`hub.rs::same_word`).
    const word: Row = wave.directed && mayCarry(row) ? { directed_by: { member: ctx.member, depth: 0, root_thread: thread } } : {};
    drawn.push({ id: key, text, by: { kind: "hub" }, at: ctx.now, local: true, cmd: ctx.id, heads: wave.things.flatMap((t) => t.heads), ...word });
  }
  if (!row || !drawn.length) return [];
  // Woken here, with no turn of its own yet (`woke`): at the head of the queue, the screen draws the wake where the turn
  // it starts will take it, never after a live end no turn has (`app/src/thread/pending.ts`).
  const woke = wakes(ctx, thread, row, closing);
  if (!woke) return [{ kind: "thread", key: thread, row: { ...row, queued: [...queued, ...drawn] } }];
  // As the hub writes a thread that begins to run (`record/src/ctx.rs`, `stored!(Thread)`): what the turn takes is not
  // said yet (`turn_unsaid`), so it may be the head of the queue (`Thread::may_take`), a member's message waiting there
  // before the wake included; and nothing said of a turn before (one settled then restored ahead of the hub keeps it)
  // is this turn's, nor where that one ran or what it waited for. When it began is the hub's to say.
  const queue = [...queued, ...drawn.map((m) => ({ ...m, woke: true }))];
  const before = { turn_message: undefined, running_since: undefined, sandbox_status: undefined, lease_wait: undefined, turn_off_machines: undefined, turn_node: undefined };
  // Work its runtime still holds (`holds_work`) runs where that turn ran: the hub keeps that place until the new turn's
  // is said (`works_on` there). Nothing works on in a thread put away or asleep.
  const worksOn = row.holds_work === true && row.state !== "archived" && row.state !== "asleep";
  const place = worksOn ? {} : { turn_in_sandbox: undefined, turn_sandbox_provider: undefined, turn_sandbox_workspace: undefined, turn_in_vm: undefined };
  return [{ kind: "thread", key: thread, row: withRow(row, { ...before, ...place, queued: queue, state: "running", turn_unsaid: true }) }];
}

/**
 * What the hub tells the asking thread of an ask the member's answer closes (`reduce/ask.rs::told_asker`): that the
 * member answered it, or Hive, where Hive answered any part of it before. The answers themselves, the notes open on its pages and the files it brought are the hub's to
 * say; the copy is known by the start alone. Nothing for an ask the harness raised (its node hears the answer itself).
 */
function answeredThing(ask: Row): Told | undefined {
  if (ask.from === "harness") return undefined;
  // Hive, where any part's answer is Hive's (no member's, Hive's thread named: `told_asker`'s `who`); else the member.
  const hive = (Array.isArray(ask.parts) ? (ask.parts as Json[]).map(obj) : []).some((p) => {
    const given = obj(p.answer);
    return given === p.answer && (given.by === undefined || given.by === null) && given.hive !== undefined && given.hive !== null;
  });
  const head = `${hive ? "Hive" : "The member"} answered your ask \u201c${rustTrim(String(ask.title ?? ""))}\u201d`;
  return { text: `${head}:\n  If you still need something from them, raise a new ask.`, heads: [head] };
}

/**
 * Whether the answers an ask closes with hand the member's direct word to the asker (`reduce/ask.rs::told_asker`, by
 * `hands_word`): every part asked now and answered goes ahead with what it asked. Never a No, words of his own in place
 * of what a part offers, a command on another machine, nor any answer on an ask to share a card.
 */
function handsWord(ask: Row): boolean {
  const parts = ask.parts as Row[];
  if (parts.some((p) => p.id === "share" && obj(p.spec).kind === "choice")) return false;
  const asked = activePartIds(parts);
  return parts.filter((p) => p.answer && asked.has(String(p.id))).every(carriesWord);
}

/** One part's answer, for `handsWord` (`reduce/ask.rs::carries_word`): one of a kind not known here carries nothing. */
function carriesWord(part: Row): boolean {
  const spec = obj(part.spec);
  const of = obj(spec.of);
  const command = obj(of.command);
  if (spec.kind === "change" && of.kind === "setting" && command.name === "job.start" && obj(command.args).node != null) return false;
  switch (obj(obj(part.answer).value).kind) {
    case "yes":
    case "always":
    case "chosen":
    case "given":
    case "files":
    case "model":
      return true;
    case "text":
      return spec.kind === "text";
    default:
      return false;
  }
}

/**
 * Each asking thread's wake for the asks an answer closes (`closed`, by id, with the answers they close with): one per
 * thread, carrying the member's word only where every ask it tells of hands it on (`reduce/ask.rs::tell_each`).
 */
function answeredWakes(ctx: Context, closed: Map<string, Row>): Edit[] {
  const by = new Map<string, { things: Told[]; directed: boolean }>();
  for (const ask of closed.values()) {
    const thread = str(ask.thread);
    const thing = answeredThing(ask);
    if (!thread || !thing) continue;
    const was = by.get(thread);
    by.set(thread, { things: [...(was?.things ?? []), thing], directed: (was?.directed ?? true) && handsWord(ask) });
  }
  const ids = new Set(closed.keys());
  return [...by].flatMap(([thread, told]) => wakeEdits(ctx, thread, [{ part: "", ...told }], ids));
}

/**
 * What a deliverable's wake says (`hub/deliverables.rs::notes_wake_text`, after `revision_wake_text` when the person's
 * edits go with it), as far as the command's own words know it: the copy holds no deliverable, note or pin rows
 * (`frames.ts` `KINDS`), so neither the deliverable's name nor the notes' words are drawn, only what the hub's words will
 * hold of them: the deliverable's id, and each note by its id where the command names them (`N. <note id> at …`), in
 * the hub's order (by id). Its copy is known by the deliverable's id and the first note's. Nothing when neither notes nor edits go.
 */
function deliverableThings(deliverable: string, notes: string[] | null, bodies: string[], edits: boolean): Told[] {
  const edited = `A person edited deliverable (${deliverable}).`;
  const named = notes ? [...new Set(notes)].sort() : [];
  // Named: those; none named (`null`): every draft of the sender's, how many the copy does not know.
  const count = notes ? named.length : bodies.length;
  if (notes && !count) return edits ? [{ text: edited, heads: [`(${deliverable}): revision `] }] : [];
  const reviewed = `(${deliverable}) came from a person's review:`;
  const said = count ? `${count} note${count === 1 ? "" : "s"} on deliverable ${reviewed}` : `Notes on deliverable ${reviewed}`;
  const lines = (named.length ? named : bodies).map((n, i) => `\n${i + 1}. ${n}`).join("");
  // Whether the person's edits go too is the hub's to say: the copy is known by the notes alone. Of those, only the
  // first (the lowest id): the hub cuts a wake over `WAKE_MOST` from its later note lines (`fit_keeping_tail`), never
  // its first, and a note sent is never sent again.
  return [{ text: `${edits ? `${edited}\n` : ""}${said}${lines}`, heads: [reviewed, ...named.slice(0, 1).map((n) => `. ${n} at `)] }];
}

/**
 * How long between a Hive Review's runs, by its cadence, in milliseconds (`WikiReviewCadence::every_ms`); `null`: off.
 * A cadence not listed here is one the hub refuses: nothing is drawn for it.
 */
const REVIEW_EVERY: Record<string, number | null> = {
  off: null,
  every_15m: 15 * 60_000,
  every_1h: 60 * 60_000,
  every_6h: 6 * 60 * 60_000,
  every_day: 24 * 60 * 60_000,
  every_week: 7 * 24 * 60 * 60_000,
};

/** Hive check-in's bounds in minutes apart, besides `0` (off): `MIN_HIVE_HEARTBEAT_MINS` to a week. */
const HEARTBEAT_MIN = 5;
const HEARTBEAT_MAX = 7 * 24 * 60;

/** A whole number of minutes as the record takes one (`u32`): nothing else is. */
const u32 = (v: Json | undefined): v is number => typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= 0xffff_ffff;

/**
 * A switch the record keeps as `skip_serializing_if = "is_true"` (on unless turned off): on, the field is left out of
 * the row, as the hub writes it; off, it is `false`. Never written `true`: a row carrying the field says the hub takes
 * it (gap G35), so a change that names only another field must not add it.
 */
function onUnlessOff(row: Row, field: string, on: boolean): void {
  if (on) delete row[field];
  else row[field] = false;
}

/** The modes of a project's memory interests (`InterestMode`). */
const INTEREST_MODES = ["all", "only", "except"];

/**
 * A project's `memory` as the hub writes it (`Memory`): on unless off, `since` always (none: `null`), the rest only
 * when set. A copy without one reads as the record's default.
 */
function memoryOf(v: Json | undefined): Row {
  const m = obj(v);
  const row: Row = { ...m, on: m.on !== false, since: m.since ?? null };
  if (m.default_excluded !== true) delete row.default_excluded;
  const i = obj(m.interests);
  if (i !== m.interests || (i.mode ?? "all") === "all") delete row.interests;
  return row;
}

/** What `Memory`'s equality compares, in one order: the record skips a change that leaves it so. */
function sameMemory(m: Row): Json[] {
  const i = obj(m.interests);
  return [m.on ?? true, m.since ?? null, m.default_excluded === true, String(i.mode ?? "all"), (i.projects as Json[] | undefined) ?? [], i.projectless === true];
}

/** The notification categories, as the record names them (`NotificationCategory`), and which are on unless chosen off. */
const NOTIFY_CATEGORIES = ["inbox_notices", "inbox_asks_blocking", "inbox_asks_nonblocking", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_pings", "in_app_assistant", "updates"];
/** What a badge counts, a lock screen shows and a sound is, as the record names them; the first of each its default. */
const BADGE_SOURCES = ["inbox_and_assistant", "assistant_only", "inbox_only"];
const PREVIEW_PRIVACIES = ["full", "private"];
const NOTIFY_SOUNDS = ["default", "subtle", "silent"];
/**
 * The categories of no project, never a project's override (`in_app_assistant`: the assistant's chat is Home's;
 * `updates`: a release is the workspace's).
 */
const HOME_CATEGORIES = ["in_app_assistant", "updates"];
const NOTIFY_OFF_BY_DEFAULT = ["inbox_asks_nonblocking", "agent_activity", "task_done", "updates"];
const notifyOnByDefault = (c: string) => !NOTIFY_OFF_BY_DEFAULT.includes(c);
/** On in the app unless chosen off (`NotificationCategory::on_by_default_for`, in-app): calmer than a push. */
const NOTIFY_IN_APP_ON_BY_DEFAULT = ["inbox_asks_blocking", "agent_pings"];
/** Whether a shared switch is each way's default (a push's and the app's), so is kept nowhere. */
const notifyDefaultBothWays = (c: string, on: boolean) => on === notifyOnByDefault(c) && on === NOTIFY_IN_APP_ON_BY_DEFAULT.includes(c);
const MINUTES_IN_DAY = 1440;

/** Categories as a patch names them: every key one of the record's and every value a boolean, else null (refused). */
function categoriesOf(v: Json | undefined): Record<string, boolean> | null {
  const c = obj(v);
  if (c !== v) return null;
  const out: Record<string, boolean> = {};
  for (const [k, on] of Object.entries(c)) {
    if (!NOTIFY_CATEGORIES.includes(k) || typeof on !== "boolean") return null;
    out[k] = on;
  }
  return out;
}

/** Per-category sounds as a patch names them: every key a category and every value a sound (or `null` where `nulls`). */
function categorySoundsOf(v: Json | undefined, nulls: boolean): Record<string, string | null> | null {
  const c = obj(v);
  if (c !== v) return null;
  const out: Record<string, string | null> = {};
  for (const [k, s] of Object.entries(c)) {
    if (!NOTIFY_CATEGORIES.includes(k)) return null;
    if (s === null && nulls) out[k] = null;
    else if (typeof s === "string" && NOTIFY_SOUNDS.includes(s)) out[k] = s;
    else return null;
  }
  return out;
}

/** One of `allowed`, left out (`undefined`), or refused (`null`). */
const choiceOf = (v: Json | undefined, allowed: readonly string[]): string | undefined | null => (v === undefined || v === null ? undefined : typeof v === "string" && allowed.includes(v) ? v : null);

/** The two ways a notification reaches a device, each with its own choices (`NotificationChannel`). */
const NOTIFY_CHANNELS = ["in_app", "push"] as const;

/**
 * A channel's choices (`in_app`, `push`) as a patch leaves them, as the hub's `ChannelOverrideChoices::applied` does:
 * `null` lets them go; `enabled` set, or let go by `null`; categories merged, one let go by `null`. Undefined when
 * nothing is left (none kept), null when the patch is refused.
 */
function channelPatch(held: Json | undefined, patch: Json | undefined): Row | undefined | null {
  if (patch === null || patch === undefined) return undefined;
  const p = obj(patch);
  if (p !== patch || Object.keys(p).some((k) => k !== "enabled" && k !== "categories")) return null;
  const out: Row = { ...obj(held) };
  const cats: Row = { ...obj(out.categories) };
  if ("enabled" in p) {
    if (p.enabled === null) delete out.enabled;
    else if (typeof p.enabled === "boolean") out.enabled = p.enabled;
    else return null;
  }
  if (p.categories !== undefined && p.categories !== null) {
    const c = obj(p.categories);
    if (c !== p.categories) return null;
    for (const [k, on] of Object.entries(c)) {
      if (!NOTIFY_CATEGORIES.includes(k)) return null;
      if (on === null) delete cats[k];
      else if (typeof on === "boolean") cats[k] = on;
      else return null;
    }
  }
  if (Object.keys(cats).length) out.categories = cats;
  else delete out.categories;
  return Object.keys(out).length ? out : undefined;
}

/**
 * Overrides as a patch names them (`OverrideChoices` for a device, `ProjectOverrideChoices` for a project, or `null` to
 * let one go), each written as the record keeps it. A project's takes its switches alone.
 */
function overridesPatch(held: Json | undefined, patch: Json | undefined, device: boolean): Row | null {
  const p = obj(patch);
  if (p !== patch) return null;
  const out: Row = { ...obj(held) };
  const fields = device ? ["enabled", "categories", "badge_source", "preview_privacy", "sound", "category_sounds", ...NOTIFY_CHANNELS] : ["enabled", "categories"];
  for (const [id, choice] of Object.entries(p)) {
    if (choice === null) {
      delete out[id];
      continue;
    }
    const c = obj(choice);
    if (c !== choice || Object.keys(c).some((k) => !fields.includes(k))) return null;
    if (c.enabled !== undefined && c.enabled !== null && typeof c.enabled !== "boolean") return null;
    const cats = c.categories === undefined ? {} : categoriesOf(c.categories);
    // One of no project (the In-app assistant, updates) is never a project's to choose: the hub refuses it there.
    if (!cats || (!device && HOME_CATEGORIES.some((k) => k in cats))) return null;
    const badge = choiceOf(c.badge_source, BADGE_SOURCES);
    const preview = choiceOf(c.preview_privacy, PREVIEW_PRIVACIES);
    const sound = choiceOf(c.sound, NOTIFY_SOUNDS);
    const sounds = c.category_sounds === undefined ? {} : categorySoundsOf(c.category_sounds, false);
    if (badge === null || preview === null || sound === null || !sounds) return null;
    // A device's channels, whole: each as sent over nothing.
    const channels: Row = {};
    if (device) {
      for (const ch of NOTIFY_CHANNELS) {
        const kept = channelPatch(undefined, c[ch]);
        if (kept === null) return null;
        if (kept) channels[ch] = kept;
      }
    }
    const kept: Row = {
      ...(typeof c.enabled === "boolean" ? { enabled: c.enabled } : {}),
      ...(Object.keys(cats).length ? { categories: cats } : {}),
      ...(badge ? { badge_source: badge } : {}),
      ...(preview ? { preview_privacy: preview } : {}),
      ...(sound ? { sound } : {}),
      ...(Object.keys(sounds).length ? { category_sounds: sounds as Row } : {}),
      ...channels,
    };
    if (Object.keys(kept).length) out[id] = kept;
    else delete out[id];
  }
  return out;
}

/** A project's row with its settings changed by `change`, as `project.set_*` writes them; none when it is not in the copy. */
function projectSettings(ctx: Context, project: string | undefined, change: (settings: Row, row: Row) => boolean): Edit[] {
  const old = project ? ctx.get("project", project) : undefined;
  if (!project || !old) return [];
  const settings: Row = { ...obj(old.settings) };
  const row: Row = { ...old, settings };
  // `false`: the hub skips it ("it is that already") and nothing moves.
  return change(settings, row) ? [{ kind: "project", key: project, row }] : [];
}

/** The project's discussion target a new thread takes from the hub when it names none (`reduce/run.rs` `named`). */
function discussionTarget(a: Row, ctx: Context): Json {
  const project = str(a.project);
  if (!project || a.target || a.anywhere === true || a.role || a.parent || a.origin) return null;
  return str(ctx.get("project", project)?.discussion_target) || null;
}


// ------------------------------------------------------------------ ranks (`pill_proto::rank`)

/** A rank's digits, as the record orders them: compared as plain strings. */
const RANK_DIGITS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const RANK_WHOLE = 6;
const RANK_WHOLE_MAX = 62 ** RANK_WHOLE - 1;
const rankDigit = (c: string | undefined): number | undefined => {
  if (c === undefined) return undefined;
  const at = RANK_DIGITS.indexOf(c);
  return at < 0 ? undefined : at;
};
const wholeOf = (r: string): number => [...r.slice(0, RANK_WHOLE)].reduce((acc, c) => acc * 62 + (rankDigit(c) ?? 0), 0);
function wholeText(value: number): string {
  let out = "";
  for (let i = 0; i < RANK_WHOLE; i++) {
    out = RANK_DIGITS[value % 62]! + out;
    value = Math.floor(value / 62);
  }
  return out;
}
/** A rank as the record takes one (`Rank::parse`): six base-62 digits, then a fraction that does not end in 0. */
export function isRank(v: Json | undefined): v is string {
  return typeof v === "string" && v.length >= RANK_WHOLE && [...v].every((c) => rankDigit(c) !== undefined) && (v.length === RANK_WHOLE || !v.endsWith("0"));
}
/** A fraction strictly between `a` and `b` (`midpoint`): `a` may be empty, `b` of `undefined` is one. */
function midpoint(a: string, b: string | undefined): string {
  if (b !== undefined) {
    let same = 0;
    while (same < b.length && (a[same] ?? "0") === b[same]) same++;
    if (same > 0) {
      const restA = same < a.length ? a.slice(same) : "";
      const restB = b.slice(same);
      return b.slice(0, same) + midpoint(restA, restB === "" ? undefined : restB);
    }
  }
  const low = rankDigit(a[0]) ?? 0;
  const high = b !== undefined ? (rankDigit(b[0]) ?? 62) : 62;
  if (high > low + 1) return RANK_DIGITS[Math.floor((low + high) / 2)]!;
  if (b !== undefined && b.length > 1) return b.slice(0, 1);
  return RANK_DIGITS[low]! + midpoint(a.length > 1 ? a.slice(1) : "", undefined);
}
/** A rank that sorts after `a` and before `b`, either side open, as the record makes one (`Rank::between`). */
export function rankBetween(a: string | undefined, b: string | undefined): string {
  if (a !== undefined && b !== undefined && a >= b) b = undefined;
  if (a === undefined && b === undefined) return wholeText(Math.floor(RANK_WHOLE_MAX / 2));
  if (a !== undefined && b === undefined) {
    const whole = wholeOf(a);
    return whole < RANK_WHOLE_MAX ? wholeText(whole + 1) : wholeText(whole) + midpoint(a.slice(RANK_WHOLE), undefined);
  }
  if (a === undefined) {
    const whole = wholeOf(b!);
    if (whole > 0) return wholeText(whole - 1);
    const frac = b!.slice(RANK_WHOLE);
    return frac === "" ? b! : wholeText(0) + midpoint("", frac);
  }
  const [aw, bw] = [wholeOf(a), wholeOf(b!)];
  if (aw === bw) return wholeText(aw) + midpoint(a.slice(RANK_WHOLE), b!.slice(RANK_WHOLE));
  if (bw - aw > 1) return wholeText(aw + Math.floor((bw - aw) / 2));
  return wholeText(aw) + midpoint(a.slice(RANK_WHOLE), undefined);
}

// ------------------------------------------------------------------ threads

/** A thread's row with the fields `change` names set, and those it names `undefined` left out, as the hub leaves them out. */
function withRow(row: Row, change: Record<string, Json | undefined>): Row {
  const out: Row = { ...row };
  for (const [k, v] of Object.entries(change)) {
    if (v === undefined) delete out[k];
    else out[k] = v;
  }
  return out;
}

/** The revision a thread bumped now is drawn at until the hub's row says its own: past every one held, so on top. */
function nextBumpRev(ctx: Context): number {
  let top = 0;
  for (const [, row] of ctx.all("thread")) {
    for (const rev of [row.bumped_rev, row.created_rev]) if (typeof rev === "number" && rev > top) top = rev;
  }
  return top + 1;
}

/** A thread the member writes in, on top of its list (`bump_for_member_message`); a pinned one stays where it is. */
function bumped(row: Row, ctx: Context): Row {
  return row.pinned === true ? row : withRow(row, { rank: undefined, bumped_rev: nextBumpRev(ctx) });
}

/**
 * A member's words that queue nothing here: only the thread's place in its list is drawn. The hub does queue those that
 * are no steer: once its row holds that message, by the command it names (`sent_with`), or did before a turn took it,
 * the thread stands where the hub put it.
 */
function bumpAlone(thread: string | undefined, ctx: Context, steer: boolean): Edit[] {
  const row = thread ? ctx.get("thread", thread) : undefined;
  if (row && !steer) {
    const queued = Array.isArray(row.queued) ? row.queued : [];
    // With no look, never by its words: they are blank, or not what the hub queues.
    const hub = hubsCopy(queued, ctx.id, "", ctx.member, ctx.now, undefined, sentWith(row));
    if (hub >= 0) remember(took, String(obj(queued[hub]).id), ctx.id);
    if ([...took.values()].includes(ctx.id)) return [];
  }
  // A steer goes into a running turn alone: the hub refuses any other.
  if (!thread || !row || row.pinned === true || (steer && row.state !== "running")) return [];
  return [{ kind: "thread", key: thread, row: bumped(row, ctx) }];
}

/** `auto_settle::fresh_window`: a whole auto-settle window from now, never one shorter than it had. */
function freshWindow(row: Row, now: number): number {
  return typeof row.settle_after_at === "number" ? Math.max(row.settle_after_at, now) : now;
}

/** A thread the command names, as the copy holds it: its id and row; none when either is missing. */
function threadOf(a: Row, ctx: Context): [string, Row] | undefined {
  const id = str(a.thread);
  const row = id ? ctx.get("thread", id) : undefined;
  return id && row ? [id, row] : undefined;
}


/**
 * Whether a character is one the record refuses in one-line text (`routine::is_unsafe`): a control character
 * (`char::is_control`, Cc), a mark that reorders text (`is_bidi`), or one that shows as nothing (`is_invisible`: the
 * shared `pill_proto::is_invisible` and line and paragraph separators). Held 1:1 by `predict.test.ts`.
 */
export function isUnsafe(ch: string): boolean {
  const c = ch.codePointAt(0)!;
  const within = (lo: number, hi: number) => c >= lo && c <= hi;
  // Cc.
  if (within(0x00, 0x1f) || within(0x7f, 0x9f)) return true;
  // is_bidi.
  if (within(0x202a, 0x202e) || within(0x2066, 0x2069) || c === 0x200e || c === 0x200f || c === 0x061c) return true;
  // is_invisible.
  return (
    c === 0x00ad ||
    c === 0x034f ||
    within(0x0600, 0x0605) ||
    c === 0x06dd ||
    c === 0x070f ||
    within(0x0890, 0x0891) ||
    c === 0x08e2 ||
    c === 0x115f ||
    c === 0x1160 ||
    within(0x17b4, 0x17b5) ||
    within(0x180b, 0x180f) ||
    within(0x200b, 0x200f) ||
    within(0x2028, 0x202e) ||
    within(0x2060, 0x206f) ||
    c === 0x3164 ||
    within(0xfe00, 0xfe0f) ||
    c === 0xfeff ||
    c === 0xffa0 ||
    within(0xfff0, 0xfffb) ||
    c === 0x110bd ||
    c === 0x110cd ||
    within(0x13430, 0x1343f) ||
    within(0x1bca0, 0x1bca3) ||
    within(0x1d173, 0x1d17a) ||
    within(0xe0000, 0xe0fff)
  );
}

/** Rust's `char::is_whitespace` (Unicode White_Space): unlike JavaScript's, U+0085 is one and U+FEFF is not. */
const RUST_SPACE = /[\u0009-\u000D\u0020\u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000]/;
/** `str::trim` as the record trims: Rust's whitespace off both ends, nothing else. */
export function rustTrim(text: string): string {
  let start = 0;
  let end = text.length;
  while (start < end && RUST_SPACE.test(text[start]!)) start++;
  while (end > start && RUST_SPACE.test(text[end - 1]!)) end--;
  return text.slice(start, end);
}

/** `PROJECT_DESCRIPTION_MAX`: a project's description, in characters once trimmed. */
const PROJECT_DESCRIPTION_MAX = 300;
/** The glyphs a project's icon may be (`GLYPHS`, then `CAPSULES`). */
const GLYPHS = ["anchor", "arrows", "shield", "house", "folder", "server", "laptop", "page", "gear", "star", "heart", "bolt", "flag", "book", "box", "chart", "code", "bag", "leaf", "mountain", "briefcase", "calendar", "capsule_moss", "capsule_porcelain", "capsule_cobalt", "capsule_butter", "capsule_ink", "capsule_lilac", "capsule_plum", "capsule_celadon"];

/** A task still owed (open or parked, `owed`) the command names, as the copy holds it: one closed is not in the copy. */
function ownedItem(a: Row, ctx: Context): [string, Row] | undefined {
  const id = str(a.item);
  const row = id ? ctx.get("item", id) : undefined;
  return id && row && (row.state === "open" || row.state === "later") ? [id, row] : undefined;
}

/** The earlier of a wake already due and a new one. */
const earliest = (was: Json | undefined, at: number): number => (typeof was === "number" && was < at ? was : at);

/** When an item's own wakes besides a park are next due (`hub::non_park_wakes_of`): its open waits on a time and a
 * hold until a time. A re-park replaces the park wakes before it, so only these outlast it. */
function nonParkTimeDue(row: Row): number | undefined {
  let due: number | undefined;
  const at = (t: Json | undefined) => {
    if (typeof t === "number" && (due === undefined || t < due)) due = t;
  };
  for (const w of Array.isArray(row.waits_on) ? row.waits_on : []) {
    const wait = obj(w);
    const on = obj(wait.on);
    if (wait.resolved == null && on.kind === "time") at(on.at);
  }
  const h = obj(row.holder);
  if (h.kind === "time") at(h.until);
  return due;
}


/** A release version as the record reads one (`ReleaseVersion::parse`), else nothing. */
interface Release {
  core: [number, number, number];
  pre: string[];
}
function releaseOf(text: string): Release | undefined {
  let t = text.trim();
  if (t.startsWith("v")) t = t.slice(1);
  const ids = (x: string) => x !== "" && x.split(".").every((id) => /^[0-9A-Za-z-]+$/.test(id));
  const plus = t.indexOf("+");
  if (plus >= 0) {
    if (!ids(t.slice(plus + 1))) return undefined;
    t = t.slice(0, plus);
  }
  const dash = t.indexOf("-");
  const core = dash >= 0 ? t.slice(0, dash) : t;
  const pre = dash >= 0 ? t.slice(dash + 1) : undefined;
  if (pre !== undefined && (!ids(pre) || pre.split(".").some((id) => id.length > 1 && /^0\d*$/.test(id)))) return undefined;
  const parts = core.split(".");
  if (parts.length !== 3 || parts.some((x) => !/^\d+$/.test(x))) return undefined;
  const n = parts.map(Number);
  if (n.some((x) => !Number.isSafeInteger(x))) return undefined;
  return { core: [n[0]!, n[1]!, n[2]!], pre: pre === undefined ? [] : pre.split(".") };
}
/** Release order (`Ord for ReleaseVersion`): -1, 0 or 1. */
function releaseCmp(a: Release, b: Release): number {
  for (let i = 0; i < 3; i++) if (a.core[i] !== b.core[i]) return a.core[i]! < b.core[i]! ? -1 : 1;
  if (!a.pre.length || !b.pre.length) return a.pre.length === b.pre.length ? 0 : a.pre.length ? -1 : 1;
  for (let i = 0; i < Math.min(a.pre.length, b.pre.length); i++) {
    const [x, y] = [a.pre[i]!, b.pre[i]!];
    const [xn, yn] = [/^\d+$/.test(x), /^\d+$/.test(y)];
    const order = xn && yn ? Math.sign(Number(x) - Number(y)) : xn ? -1 : yn ? 1 : x < y ? -1 : x > y ? 1 : 0;
    if (order) return order;
  }
  return Math.sign(a.pre.length - b.pre.length);
}
/** A release version in the record's normal form: no `v`, no build. */
const releaseText = (r: Release): string => `${r.core.join(".")}${r.pre.length ? `-${r.pre.join(".")}` : ""}`;

/**
 * A View's title as the record keeps it (`sidebar_page_title`): on one line, 1 to 60 characters, no emoji (read in the
 * text as said, as the hub reads `is_emoji` before `one_line`; a keycap's `U+20E3` too); else none.
 */
function viewTitle(text: string): string | undefined {
  const title = text.split(/[\s\p{Cc}]+/u).filter(Boolean).join(" ");
  if (!title || [...title].length > 60) return undefined;
  if (/[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B05}-\u{2B07}\u{2B1B}\u{2B1C}\u{2B50}\u{2B55}\u{FE0F}\u{200D}\u{20E3}\u{231A}\u{231B}\u{2328}\u{23CF}\u{23E9}-\u{23F3}\u{23F8}-\u{23FA}\u{24C2}\u{25AA}\u{25AB}\u{25B6}\u{25C0}\u{25FB}-\u{25FE}\u{3030}\u{303D}\u{3297}\u{3299}]/u.test(text)) return undefined;
  return title;
}
/** The icons a View may wear (`SIDEBAR_PAGE_ICONS`). */
const VIEW_ICONS = ["layout-dashboard", "bar-chart", "table", "kanban", "inbox", "bug", "git-pull-request", "wallet", "calendar", "check-square", "terminal", "activity", "database", "layers", "sliders", "compass", "file-text", "clock", "tag", "bookmark", "search", "folder", "globe", "users", "book-open", "shield", "message"];
/** Most Views a sidebar holds (`room_on`), of every status. */
const VIEWS_MOST = 200;
/** A View's scope as the record keys it: its project, or Home. */
const viewScope = (row: Row): string | null => str(row.project) ?? null;
/** Views in a scope (every status), in sidebar order (`on_sidebar`: by rank, then id). */
function viewsIn(ctx: Context, scope: string | null): Array<[string, Row]> {
  return rowsOf(ctx, "sidebar_page")
    .filter(([, r]) => viewScope(r) === scope && isRank(r.rank))
    .sort(([ka, a], [kb, b]) => {
      const [ra, rb] = [a.rank as string, b.rank as string];
      return ra < rb ? -1 : ra > rb ? 1 : ka < kb ? -1 : ka > kb ? 1 : 0;
    });
}
/** A View's status changed (`sidebar_page::archive`); the same again draws nothing. */
function viewStatus(args: Json, ctx: Context, status: "archived" | "pinned"): Edit[] {
  const id = str(obj(args).page);
  const row = id ? ctx.get("sidebar_page", id) : undefined;
  if (!id || !row || (row.status ?? "pinned") === status) return [];
  // An archived wiki doc's pin is never put back on the sidebar (`WIKI_ARCHIVED`): that waits for the hub's refusal.
  if (status === "pinned" && row.wiki_page != null && ctx.get("wiki_page", str(row.wiki_page) ?? "")?.archived === true) return [];
  const next: Row = { ...row, status, updated_at: ctx.now };
  if (status === "pinned") next.ever_pinned = true;
  return [{ kind: "sidebar_page", key: id, row: next }];
}

/** A wiki page a command names, as the copy holds it: by its wiki (a project's, or a contact's) and its trimmed slug. */
function wikiPageOf(a: Row, ctx: Context): [string, Row] | undefined {
  const project = str(a.project);
  const contact = str(a.contact);
  const slug = str(a.slug)?.trim();
  if (!slug || (project && contact) || (!project && !contact)) return undefined;
  if (project ? !ctx.get("project", project) : !ctx.get("contact", contact!)) return undefined;
  return rowsOf(ctx, "wiki_page").find(([, r]) => r.slug === slug && (project ? r.project === project && r.contact == null : r.contact === contact && r.project == null));
}

/** A routine turned on, off or to Test (`set_state`): the state alone, and what turning it on starts afresh. */
function routineState(args: Json, ctx: Context, state: "on" | "off" | "test"): Edit[] {
  const id = str(obj(args).routine);
  const row = id ? ctx.get("routine", id) : undefined;
  if (!id || !row || row.state === state) return [];
  const change: Record<string, Json | undefined> = { state };
  if (state === "on") {
    Object.assign(change, { failures: 0, since_on: undefined, limited: undefined });
    if (row.watch && typeof row.watch === "object") change.watch = { status: { state: "stopped" }, consecutive_failures: 0, updated_at: ctx.now };
  }
  if (state === "off") change.pending = undefined;
  // When it runs next is the hub's to work out (its schedule, its zone, what it waits on): off, it runs no more.
  if (state === "off") change.next_at = undefined;
  return [{ kind: "routine", key: id, row: withRow(row, change) }];
}

/** Whether the routine a command names runs a program anywhere (`runs_scripts`); one not in the copy reads as so. */
function runsScripts(args: Json, ctx: Context): boolean {
  const id = str(obj(args).routine);
  const row = id ? ctx.get("routine", id) : undefined;
  if (!row) return true;
  const when = obj(row.when).kind;
  return when === "watch" || when === "integration_trigger" || row.gate != null || obj(row.does).kind === "script";
}

/** A queue entry's key (`Runner::key`): `thread:<id>` or `job:<id>`; none for anything else. */
function queueKey(v: Json | undefined): string | undefined {
  const w = obj(v);
  if (w !== v) return undefined;
  if (w.kind === "thread" && typeof w.thread === "string" && w.thread) return `thread:${w.thread}`;
  if (w.kind === "job" && typeof w.job === "string" && w.job) return `job:${w.job}`;
  return undefined;
}

// ------------------------------------------------------------------ workspace and member settings (OPT-2)

/** The record's bounds for Auto-settle (`AUTO_SETTLE_LEAST_MS`, `AUTO_SETTLE_MOST_MS`) and Merge drafts (`WINDOW_MOST`). */
const AUTO_SETTLE_LEAST = 60_000;
const AUTO_SETTLE_MOST = 365 * 24 * 3_600_000;
const DRAFTS_MOST = 24 * 60 * 60_000;
/** `DRAFTS_WINDOW`: a workspace row that names none merges drafts within two minutes. */
const DRAFTS_DEFAULT = 2 * 60_000;
/** How much a harness asks first (`AsksFirst`). */
const ASKS_FIRST = ["nothing", "escalated", "commands", "everything"];
/** `DEFAULT_ASSISTANT_NAME`: the assistant's name when none is chosen. */
const ASSISTANT_NAME_DEFAULT = "Pill-E";
/** The longest voice name Read aloud keeps, in characters once trimmed. */
const VOICE_MOST = 200;
/** `settings::is_auto_timezone`: empty, or `auto` in any ASCII case, once trimmed. */
const isAutoZone = (name: string): boolean => {
  const t = rustTrim(name);
  return t === "" || /^auto$/i.test(t);
};

/** The workspace's row changed by `change`, as the record writes it; nothing when it is not in the copy or `change` says it is so already. */
function workspaceWith(ctx: Context, change: (row: Row) => boolean): Edit[] {
  const old = ctx.member ? ctx.get("workspace", "workspace") : undefined;
  if (!old) return [];
  const row: Row = { ...old };
  return change(row) ? [{ kind: "workspace", key: "workspace", row }] : [];
}

/** The fields of `role.update` drawn at once (`role_updated`): checked against the row and its project's roles alone. */
const ROLE_DRAWN = ["role", "name", "text", "auto_dispatch", "reads_only", "at_once", "clear"];
/** The fields `role.update` may empty and still be drawn. */
const ROLE_CLEARED = ["at_once", "text"];

// ------------------------------------------------------------------ places, nodes and channels (OPT-2)

/** What a place does when full, as the record writes it (`WhenFull`, tagged `then`); else none (the hub refuses it). */
function whenFullOf(v: Json | undefined): Row | undefined {
  const w = obj(v);
  if (w !== v) return undefined;
  if (w.then === "queue" || w.then === "next") return { then: w.then };
  if (w.then === "queue_then_next" && u32(w.minutes)) return { then: "queue_then_next", minutes: w.minutes };
  return undefined;
}
/** How a harness at a place is updated (`Updates`). */
const PLACE_UPDATES = ["itself", "ask_first", "never"];

/** The place that is the hub's own machine (`upkeep::hub_node`): a node's place here. Left out, a place is a node's. */
function hubNodePlace(ctx: Context): [string, Row] | undefined {
  return rowsOf(ctx, "place").find(([, p]) => (p.kind ?? "node") === "node" && p.where === "here");
}

/**
 * A node's state set by the member (`places::set_state`): running, paused or off; one revoked, or so already, draws
 * nothing. The hub's own machine's place follows its node: on while it takes work, off otherwise. The turns turned off
 * cuts are the hub's to end (its rows say so).
 */
function nodeState(ctx: Context, id: string | undefined, state: "running" | "paused" | "off"): Edit[] {
  const row = id ? ctx.get("node", id) : undefined;
  const ws = ctx.get("workspace", "workspace");
  if (!id || !row || !ws || !ctx.member || row.revoked === true || (row.state ?? "running") === state) return [];
  const edits: Edit[] = [{ kind: "node", key: id, row: { ...row, state } }];
  if (ws.local_node === id) {
    const place = hubNodePlace(ctx);
    const want = state === "running" ? "on" : "off";
    if (place && place[1].state !== want) edits.push({ kind: "place", key: place[0], row: { ...place[1], state: want } });
  }
  return edits;
}

/** How the agent writes on a channel (`StylePreset`). */
const STYLE_PRESETS = ["texting", "casual", "direct", "custom"];
/** A channel's style as the record compares it: its preset, and its instructions where it has any. */
function styleOf(v: Json | undefined): Row | null {
  const s = obj(v);
  if (v === undefined || v === null || s !== v) return null;
  return { preset: s.preset ?? null, ...(typeof s.instructions === "string" ? { instructions: s.instructions } : {}) };
}

// ------------------------------------------------------------------ dictation (OPT-2)

/** The one dictation row's key (`DICTATION_KEY`). One not in the copy yet draws nothing: the hub makes it. */
const DICTATION = "dictation";
/** `hub::HOLD_NOTE_CHARS_MOST`: the most characters of an `item.hold` note. */
const HOLD_NOTE_CHARS_MOST = 2_000;

/** `VOCAB_MOST`, `TERM_MOST`, `ALIASES_MOST` (`pill_proto::dictation`); a note is of any length. */
const VOCAB_MOST = 2_000;
const TERM_MOST = 120;
const ALIASES_MOST = 20;

/** A term as the record compares one (`fold`): trimmed, its case folded. */
const foldTerm = (t: string): string => rustTrim(t).toLowerCase();
/** A term as the record keeps one (`term_ok`): trimmed, on one line, 1 to 120 characters; else none (refused). */
function termOk(t: string): string | undefined {
  const term = rustTrim(t);
  return !term || /[\n\r]/.test(term) || [...term].length > TERM_MOST ? undefined : term;
}
/** Spoken forms as the record keeps them (`aliases_ok`): blanks, the term itself and repeats passed over, each a term, at most 20; else none (refused). */
function aliasesOk(term: string, given: Json): string[] | undefined {
  if (!Array.isArray(given) || given.some((x) => typeof x !== "string")) return undefined;
  const kept: string[] = [];
  for (const one of given as string[]) {
    if (!rustTrim(one)) continue;
    const alias = termOk(one);
    if (alias === undefined) return undefined;
    if (foldTerm(alias) === foldTerm(term) || kept.some((k) => foldTerm(k) === foldTerm(alias))) continue;
    kept.push(alias);
  }
  return kept.length > ALIASES_MOST ? undefined : kept;
}
/** A note as the record keeps one (`note_ok`): trimmed, of any length, its line breaks spaces. */
function noteOk(n: string): string | undefined {
  return rustTrim(n).replace(/[\r\n]/g, " ");
}
/** A vocabulary entry as the record writes one (`VocabEntry`): spoken forms and a note left out when none. */
const vocabEntry = (term: string, aliases: string[], note: string): Row => ({ term, ...(aliases.length ? { aliases } : {}), ...(note ? { note } : {}) });
/** Where a term is in the vocabulary, whatever its case (`Dictation::find`); -1: not there. */
const vocabAt = (vocab: Json[], term: string): number => vocab.findIndex((e) => typeof obj(e).term === "string" && foldTerm(obj(e).term as string) === foldTerm(term));
/** ASCII letters lowered alone, as `eq_ignore_ascii_case` compares. */
const asciiLower = (s: string): string => s.replace(/[A-Z]/g, (c) => c.toLowerCase());
/**
 * An effort `model` offers, in its own spelling (`offered_effort`). None where the copy has no such model or it names
 * no efforts (the record then reads its own list), or it offers no such effort: the hub says.
 */
function offeredEffort(ctx: Context, model: string, given: string): string | undefined {
  const efforts = ctx.get("model", model)?.efforts;
  if (!Array.isArray(efforts) || !efforts.length) return undefined;
  const want = asciiLower(rustTrim(given));
  return efforts.find((e): e is string => typeof e === "string" && asciiLower(e) === want);
}

/** Whether a thread holds nothing at all, as the record's `holds_nothing` reads it (`thread.remove`'s `only_if_empty`). */
function holdsNothing(row: Row): boolean {
  const queued = Array.isArray(row.queued) ? row.queued : [];
  return !(Number(row.last_seq) > 0) && queued.length === 0 && (row.turn === undefined || row.turn === null) && (row.state ?? "asleep") === "asleep";
}

/**
 * A member's message just sent (`thread.send`, `thread.send_attached`), as the thread's queue is to hold it: the hub's
 * entry for it once there (marked with `cmd`), else the device's own copy, last (`carries`: sent with what it carries,
 * so the hub's entry is in the hub's words, not these). Unpinned, the thread goes to the top of its list with it; the
 * hub's row, once it holds the message, stands where the hub put it.
 */
function queuedHere(args: Json, ctx: Context, carries = false): Edit[] {
  const a = obj(args);
  const thread = str(a.thread);
  const row = thread ? ctx.get("thread", thread) : undefined;
  const text = a.text ?? "";
  const look = firstLook(ctx.id, row, text, ctx.member, ctx.now);
  if (!thread || !row) return [];
  const queued = Array.isArray(row.queued) ? [...(row.queued as Row[])] : [];
  const hub = hubsCopy(queued, ctx.id, text, ctx.member, ctx.now, look, sentWith(row));
  if (hub >= 0) {
    remember(took, String(queued[hub]!.id), ctx.id);
    queued[hub] = { ...queued[hub]!, cmd: ctx.id };
    return [{ kind: "thread", key: thread, row: { ...row, queued } }];
  }
  // The hub's copy it took has left the queue (handed to a turn, or removed) before the answer came: gone, not drawn
  // again as the device's own.
  if ([...took.values()].includes(ctx.id)) return [];
  // Its tags as sent; the hub's row, which has them as the record checked them, takes its place.
  const message: Row = { id: ctx.id, text, by: { kind: "member", member: ctx.member }, at: ctx.now, local: true, cmd: ctx.id };
  if (Array.isArray(a.mentions) && a.mentions.length) message.mentions = a.mentions;
  // Its target as sent (NH-4): drawn queued for it from the first frame, never as one a Send now could steer.
  if (a.execution_target && typeof a.execution_target === "object" && !Array.isArray(a.execution_target)) message.execution_target = a.execution_target;
  // Sent with what it carries: the hub's copy is in other words (`carries`, read by the page's `pending.ts`).
  if (carries) message.carries = true;
  queued.push(message);
  return [{ kind: "thread", key: thread, row: { ...bumped(row, ctx), queued } }];
}

export const PREDICT: Record<string, Predict> = {
  "thread.create"(args, ctx) {
    const a = obj(args);
    const id = str(a.id);
    if (!id) return []; // the hub makes the id: nothing to draw until it answers
    const row: Row = {
      id,
      project: a.project ?? null,
      title: a.title ?? "",
      role: a.role ?? null,
      model: a.model ?? null,
      harness: a.harness ?? null,
      chosen: Boolean(a.model || a.harness),
      // Its speed as the member picked it, canonical (the hub refuses one the model is not offered at).
      ...(a.model && canonicalSpeed(a.speed) ? { speed: canonicalSpeed(a.speed) } : {}),
      place: a.place ?? null,
      // Where it was sent to run, as the hub keeps it (`reduce/run.rs` `named`): never dropped, or the page would draw
      // the project's (a wrong "Cloud sandbox") until the hub's row comes. A member's discussion with Hive that names
      // none, and is not asked for its tasks' place (`anywhere`), takes the project's discussion target; if the hub
      // finds it cannot take this thread there, its row says so.
      target: a.target ?? discussionTarget(a, ctx),
      node: null,
      state: "asleep",
      account: null,
      origin: a.origin ?? { kind: "member", member: ctx.member },
      parent: a.parent ?? null,
      outcomes: a.outcomes ?? [],
      queued: [],
      context: null,
      pinned: false,
      bumped_rev: nextBumpRev(ctx),
      snoozed_until: null,
      last_seq: 0,
      last_line: "",
      last_at: ctx.now,
      pinned_place: null,
      rev: 0,
      created_rev: 0,
    };
    return [{ kind: "thread", key: id, row }];
  },

  // Queued under the command's id and marked `local` (the device's own copy, whose id changes), with `cmd` naming the
  // command: worked out again from the kept outbox after a reload, so a page knows its own messages without having
  // been told. Once the hub's row holds the message, under the hub's id, while the answer is still on its way, that
  // entry is marked with `cmd` instead and none is added: the queue never lists the message twice.
  "thread.send"(args, ctx) {
    return queuedHere(args, ctx);
  },

  // A message sent with what it carries (uploads, references, files on a node, in place among its words or listed
  // after them), as `thread.send` is: queued under the command's id until the hub's row holds it, which it names by the
  // command (`sent_with`). The hub queues it in its own words (each chip written in as a link, the list after them), so
  // its copy is known only by that name, never by its words. A steer goes to the running turn: nothing is queued; nor
  // is one of no words of the member's (a view's events, comments alone), which the queue would list as a blank row.
  // Either still puts the thread on top of its list.
  "thread.send_attached"(args, ctx) {
    const a = obj(args);
    const blank = !str(a.text)?.trim();
    // Nothing in it at all: the hub refuses it (`SendAttached::check`).
    if (blank && ![a.notes, a.refs, a.events, a.attachments, a.files].some((part) => Array.isArray(part) && part.length > 0)) return [];
    if (a.steer === true) return bumpAlone(str(a.thread), ctx, true);
    if (blank || (Array.isArray(a.events) && a.events.length > 0)) return bumpAlone(str(a.thread), ctx, false);
    return queuedHere(args, ctx, true);
  },

  // Words put into the running turn (`thread_steer`): nothing is queued, but the thread goes to the top of its list.
  "thread.steer"(args, ctx) {
    const a = obj(args);
    return str(a.text)?.trim() ? bumpAlone(str(a.thread), ctx, true) : [];
  },

  // A queued message moved to another place in line, as the hub does it (`queued_move`): taken out, then put back at
  // `to`, or last when `to` is past the end. One the queue no longer holds draws nothing: the hub refuses it.
  "thread.queued_move"(args, ctx) {
    const a = obj(args);
    const thread = str(a.thread);
    const row = thread ? ctx.get("thread", thread) : undefined;
    const message = str(a.message);
    const to = typeof a.to === "number" && Number.isInteger(a.to) && a.to >= 0 ? a.to : -1;
    if (!thread || !message || !row || !Array.isArray(row.queued) || to < 0) return [];
    const queued = [...(row.queued as Row[])];
    const at = queued.findIndex((m) => m.id === message);
    if (at < 0) return [];
    const [moved] = queued.splice(at, 1);
    queued.splice(Math.min(to, queued.length), 0, moved!);
    return [{ kind: "thread", key: thread, row: { ...row, queued } }];
  },

  // Settle (`thread_archive`): settled at once, the turn it was in ended as the hub ends it (`turn_gone`), nothing
  // waited on any more. One settled already draws nothing (the hub skips it).
  "thread.archive"(args, ctx) {
    const t = threadOf(obj(args), ctx);
    if (!t || t[1].state === "archived") return [];
    const [id, row] = t;
    const change: Record<string, Json | undefined> = {
      state: "archived",
      turn: undefined,
      quiet: undefined,
      granted_models: undefined,
      cut_for: undefined,
      helper_of_turn: undefined,
      waiting_on: undefined,
      holds_work: undefined,
      holds_work_drains: undefined,
      helper_wait_indefinite: undefined,
      helper_wait_armed: undefined,
      waits_on_helpers: undefined,
      helper_answers_pending: undefined,
    };
    // A turn running now ends, interrupted, as the hub writes it.
    if (row.state === "running" && typeof row.turn === "string") {
      change.last_turn = { turn: row.turn, how: "interrupted", reason: "its thread was archived", at: ctx.now };
    }
    return [{ kind: "thread", key: id, row: withRow(row, change) }];
  },

  // Restore (`thread_unarchive`): back asleep with a fresh auto-settle window. Only a settled one, and only while its
  // project is live (`settled_project_live`): one of an archived project, or of one not in the copy, draws nothing.
  "thread.unarchive"(args, ctx) {
    const t = threadOf(obj(args), ctx);
    if (!t || t[1].state !== "archived") return [];
    const [id, row] = t;
    const project = str(row.project);
    if (project) {
      const p = ctx.get("project", project);
      if (!p || p.state === "archived") return [];
    }
    return [{ kind: "thread", key: id, row: withRow(row, { state: "asleep", settle_after_at: ctx.now, holds_work: undefined, holds_work_drains: undefined }) }];
  },

  // Snooze, or wake it now (`thread_snooze`): `until` set, or none; woken early, a whole auto-settle window from now.
  "thread.snooze"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    const until = a.until ?? null;
    if (!t || (until !== null && !(typeof until === "number" && Number.isInteger(until)))) return [];
    const [id, row] = t;
    const change: Record<string, Json | undefined> = { snoozed_until: until };
    if (until === null && row.snoozed_until != null) change.settle_after_at = freshWindow(row, ctx.now);
    return [{ kind: "thread", key: id, row: withRow(row, change) }];
  },

  // Pin or unpin (`thread_pin`); unpinned, a whole auto-settle window from now.
  "thread.pin"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    // Left out or `null` is on (`null_as_on`), as the hub reads it.
    const on = a.on === undefined || a.on === null ? true : typeof a.on === "boolean" ? a.on : undefined;
    if (!t || on === undefined) return [];
    const [id, row] = t;
    const change: Record<string, Json | undefined> = { pinned: on };
    if (row.pinned === true && !on) change.settle_after_at = freshWindow(row, ctx.now);
    return [{ kind: "thread", key: id, row: withRow(row, change) }];
  },

  // Don't auto settle, or let it settle again (`thread_set_auto_settle`): `auto_settle` required, a boolean; kept
  // out is `no_auto_settle: true`, false left out as the hub leaves it; let settle again, a whole window from now.
  "thread.set_auto_settle"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    if (!t || typeof a.auto_settle !== "boolean") return [];
    const [id, row] = t;
    const change: Record<string, Json | undefined> = { no_auto_settle: a.auto_settle ? undefined : true };
    if (row.no_auto_settle === true && a.auto_settle) change.settle_after_at = freshWindow(row, ctx.now);
    return [{ kind: "thread", key: id, row: withRow(row, change) }];
  },

  // A project's discussions, or Home's threads, in a new order (`thread_reorder`): the ranks the named ones held,
  // lowest first, handed out again in that order; one unplaced, or a tie, takes a fresh rank after the one before it
  // and below the next rank held there (one left out, or named). Each named once, each one in the copy and in that
  // place (`project`, none for Home), or nothing is drawn: the hub refuses it.
  "thread.reorder"(args, ctx) {
    const a = obj(args);
    const project = a.project ?? null;
    if (project !== null && (typeof project !== "string" || !ctx.get("project", project))) return [];
    const order = Array.isArray(a.order) ? a.order : [];
    if (!order.length || order.some((id) => typeof id !== "string") || new Set(order).size !== order.length) return [];
    const ids = order as string[];
    const rows = ids.map((id) => ctx.get("thread", id));
    if (rows.some((row) => !row || (row.project ?? null) !== project)) return [];
    const named = new Set(ids);
    const omitted: string[] = [];
    for (const [key, row] of rowsOf(ctx, "thread")) if (!named.has(key) && (row.project ?? null) === project && isRank(row.rank)) omitted.push(row.rank);
    const held = [...new Set(rows.map((row) => row!.rank).filter(isRank))].sort();
    const ranks: string[] = [];
    for (let at = 0; at < rows.length; at++) {
      const prev = ranks[ranks.length - 1];
      const mine = held[at];
      if (mine !== undefined && (prev === undefined || mine > prev)) {
        ranks.push(mine);
        continue;
      }
      const next = [...omitted, ...held].filter((r) => prev === undefined || r > prev).sort()[0];
      ranks.push(prev === undefined ? (next === undefined ? rankBetween(undefined, undefined) : rankBetween(undefined, next)) : rankBetween(prev, next));
    }
    return ids.flatMap((id, at): Edit[] => (rows[at]!.rank === ranks[at] ? [] : [{ kind: "thread", key: id, row: { ...rows[at]!, rank: ranks[at]! } }]));
  },

  // Move to another project, or Home (`thread_move`, as a member moves one): a live thread to a live project. Moved
  // away, its outcomes and place among the threads it leaves go (it shows on top where it comes), a discussion with its
  // Hive is a thread with no role, a thread with no role that comes into a project is a discussion with that project's
  // Hive, and it has a whole auto-settle window from now. A thread in a role of the project it leaves draws nothing: the hub refuses it.
  "thread.move"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    const to = a.project ?? null;
    if (!t || t[1].state === "archived" || (to !== null && typeof to !== "string")) return [];
    if (to !== null) {
      const p = ctx.get("project", to);
      if (!p || p.state === "archived") return [];
    }
    const [id, row] = t;
    const from = row.project ?? null;
    if (from === to) return [];
    const change: Record<string, Json | undefined> = { project: to, outcomes: [], rank: undefined, bumped_rev: nextBumpRev(ctx), settle_after_at: freshWindow(row, ctx.now) };
    let role = str(row.role) ?? null;
    if (role) {
      const r = ctx.get("role", role);
      if (!r) return [];
      const scope = obj(r.scope);
      if (r.project_role === "hive") role = null;
      else if (scope.kind !== "workspace") return [];
    }
    if (role === null && to !== null) {
      const hive = rowsOf(ctx, "role").find(([, r]) => r.project_role === "hive" && obj(r.scope).kind === "project" && obj(r.scope).project === to);
      if (hive) role = hive[0];
    }
    change.role = role;
    if (to !== null) change.granted_threads = undefined;
    if (to !== null && row.follows_assistant !== undefined) change.follows_assistant = false;
    return [{ kind: "thread", key: id, row: withRow(row, change) }];
  },

  // Removed for good (`thread_remove`, the member's alone): it leaves the copy at once. Only while it holds nothing
  // (`only_if_empty`, the record's `holds_nothing`): nothing in its transcript, nothing queued, no turn, asleep. One
  // that holds anything, as the copy has it, draws nothing: the hub's word says whether it goes.
  "thread.remove"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    if (!t) return [];
    if (a.only_if_empty === true && !holdsNothing(t[1])) return [];
    return [{ kind: "thread", key: t[0], row: null }];
  },

  // A queued message taken off the queue (`queued_cancel`). One the queue no longer holds draws nothing.
  "thread.queued_cancel"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    const message = str(a.message);
    if (!t || !message || !Array.isArray(t[1].queued)) return [];
    const [id, row] = t;
    const queued = (row.queued as Json[]).filter((m) => obj(m).id !== message);
    if (queued.length === (row.queued as Json[]).length) return [];
    const change: Record<string, Json | undefined> = { queued };
    if (obj(row.cut_for).message === message) change.cut_for = undefined;
    return [{ kind: "thread", key: id, row: withRow(row, change) }];
  },

  // A queued message's words changed (`queued_edit`): words that are not blank, its tags and where it runs as sent
  // (the hub's row, with them checked, takes its place). One the queue no longer holds draws nothing.
  "thread.queued_edit"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    const message = str(a.message);
    const text = str(a.text);
    if (!t || !message || text === undefined || !text.trim() || !Array.isArray(t[1].queued)) return [];
    const [id, row] = t;
    const queued = row.queued as Json[];
    const at = queued.findIndex((m) => obj(m).id === message);
    if (at < 0) return [];
    const m: Row = { ...obj(queued[at]), text };
    if (Array.isArray(a.mentions)) {
      if (a.mentions.length) m.mentions = a.mentions;
      else delete m.mentions;
    }
    if (a.execution_target !== undefined) {
      const target = a.execution_target;
      if (target && typeof target === "object" && !Array.isArray(target) && Object.keys(target).length) m.execution_target = target;
      else delete m.execution_target;
    }
    const next = [...queued];
    next[at] = m;
    return [{ kind: "thread", key: id, row: { ...row, queued: next } }];
  },

  // Where a thread runs (`thread_set_target`): its own target, or none for its project's. A contact's conversation
  // runs where their access says (the hub refuses it), and the same again draws nothing.
  "thread.set_target"(args, ctx) {
    const a = obj(args);
    const t = threadOf(a, ctx);
    const target = a.target ?? null;
    if (!t || (target !== null && (typeof target !== "string" || !target))) return [];
    // A thread moving itself says what it goes on with there (`continue_with`), and the hub queues it: a member never
    // sends one, and one that does is left to the hub.
    if (a.continue_with != null) return [];
    const [id, row] = t;
    const tag = obj(row.assistant);
    if (tag === row.assistant && tag.contact_tier !== undefined && tag.contact_tier !== "owner") return [];
    if ((row.target ?? null) === target) return [];
    return [{ kind: "thread", key: id, row: withRow(row, { target: target ?? undefined }) }];
  },

  // ------------------------------------------------------------------ projects (`reduce/project.rs`, member-direct)

  // A project's place in the sidebar (`project.rank`): the rank as sent, one the record takes.
  "project.rank"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    const rank = isRank(a.rank) ? a.rank : undefined;
    if (!id || !row || !rank || row.rank === rank) return [];
    return [{ kind: "project", key: id, row: { ...row, rank } }];
  },

  // Renamed (`project.rename`): kept as sent, never blank.
  "project.rename"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    const name = str(a.name);
    if (!id || !row || name === undefined || !name.trim()) return [];
    return [{ kind: "project", key: id, row: { ...row, name } }];
  },

  // Its one-line description (`set_description`): trimmed, none when blank, left out of the row when none. One with a
  // control or invisible character, or past 300 characters, draws nothing (the hub refuses it); the same again neither.
  "project.set_description"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    const given = a.description ?? null;
    if (!id || !row || (given !== null && typeof given !== "string")) return [];
    const text = typeof given === "string" ? rustTrim(given) : "";
    if ([...text].some(isUnsafe) || [...text].length > PROJECT_DESCRIPTION_MAX) return [];
    if ((row.description ?? "") === text) return [];
    return [{ kind: "project", key: id, row: withRow(row, { description: text || undefined }) }];
  },

  // Its icon (`set_icon`): a glyph of the record's, or a picture it keeps; none clears it (written `null`).
  "project.set_icon"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    const icon = a.icon ?? null;
    if (!id || !row) return [];
    if (icon !== null) {
      const i = obj(icon);
      const ok = i === icon && ((i.kind === "glyph" && typeof i.glyph === "string" && GLYPHS.includes(i.glyph)) || (i.kind === "picture" && typeof i.at === "string" && /^sha256:[0-9a-f]{64}$/.test(i.at)));
      if (!ok) return [];
    }
    return [{ kind: "project", key: id, row: { ...row, icon } }];
  },

  // Paused by the member (`project.pause`): only an active project, and only with what it keeps going in this project.
  "project.pause"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    const reason = str(a.reason);
    if (!id || !row || row.state !== "active" || !ctx.member || reason === undefined) return [];
    const k = obj(a.keep ?? {});
    const list = (v: Json | undefined): string[] | null => (v === undefined || v === null ? [] : Array.isArray(v) && v.every((x) => typeof x === "string") ? (v as string[]) : null);
    const [outcomes, items, routines] = [list(k.outcomes), list(k.items), list(k.routines)];
    if (!outcomes || !items || !routines) return [];
    for (const [kind, ids] of [["outcome", outcomes], ["item", items]] as const) {
      for (const one of ids) if (ctx.get(kind, one)?.project !== id) return [];
    }
    const pause: Row = { reason, by: { kind: "member", member: ctx.member }, at: ctx.now, keep: { outcomes, items, routines } };
    return [{ kind: "project", key: id, row: { ...row, state: "paused", pause } }];
  },

  // Resumed (`project.resume`): only a paused one.
  "project.resume"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    if (!id || !row || row.state !== "paused") return [];
    return [{ kind: "project", key: id, row: { ...row, state: "active", pause: null } }];
  },

  // Where its threads run (`project_set_target`, the member's): a target, or none for the workspace's; left out of the
  // row when none. The same again draws nothing; one the hub finds it cannot take is refused, and taken back.
  "project.set_target"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    const target = a.target ?? null;
    if (!id || !row || !ctx.member || (target !== null && (typeof target !== "string" || !target))) return [];
    if ((row.target ?? null) === target) return [];
    return [{ kind: "project", key: id, row: withRow(row, { target: target ?? undefined }) }];
  },

  // Where its work may run (`set_places`): the task places, job places and job box named, each as sent. Every place
  // named is in the copy, and each one tasks run on takes threads (a node); else nothing is drawn.
  "project.set_places"(args, ctx) {
    const a = obj(args);
    const id = str(a.project);
    const row = id ? ctx.get("project", id) : undefined;
    if (!id || !row) return [];
    const switches = (v: Json | undefined): Row[] | null | undefined => {
      if (v === undefined || v === null) return undefined;
      if (!Array.isArray(v)) return null;
      const out = v.map(obj);
      return out.every((p, i) => p === v[i] && typeof p.place === "string" && typeof p.on === "boolean" && ctx.get("place", p.place)) ? out.map((p) => ({ place: p.place!, on: p.on! })) : null;
    };
    const threads = switches(a.threads ?? a.tasks);
    const jobs = switches(a.jobs);
    const box = a.job_box ?? null;
    if (threads === null || jobs === null || (box !== null && box !== "own" && box !== "thread")) return [];
    if (threads?.some((p) => ctx.get("place", String(p.place))?.kind !== "node")) return [];
    if (threads === undefined && jobs === undefined && box === null) return [];
    const settings: Row = { ...obj(row.settings) };
    if (threads) settings.task_places = threads;
    if (jobs) settings.job_places = jobs;
    if (box !== null) settings.job_box = box;
    return [{ kind: "project", key: id, row: { ...row, settings } }];
  },

  // ------------------------------------------------------------------ outcomes (`reduce/project.rs`, member-direct)

  // Renamed (`outcome_rename`): kept as sent, never blank.
  "outcome.rename"(args, ctx) {
    const a = obj(args);
    const id = str(a.outcome);
    const row = id ? ctx.get("outcome", id) : undefined;
    const title = str(a.title);
    if (!id || !row || title === undefined || !title.trim()) return [];
    return [{ kind: "outcome", key: id, row: { ...row, title } }];
  },

  // Parked (`outcome_park`): Later, until `wake` (none: `null`). A done one draws nothing.
  "outcome.park"(args, ctx) {
    const a = obj(args);
    const id = str(a.outcome);
    const row = id ? ctx.get("outcome", id) : undefined;
    const wake = a.wake ?? null;
    if (!id || !row || row.state === "done" || (wake !== null && !(typeof wake === "number" && Number.isInteger(wake)))) return [];
    return [{ kind: "outcome", key: id, row: { ...row, state: "later", wake } }];
  },

  // Resumed (`outcome_resume`): only a parked one, open again with no wake.
  "outcome.resume"(args, ctx) {
    const a = obj(args);
    const id = str(a.outcome);
    const row = id ? ctx.get("outcome", id) : undefined;
    if (!id || !row || row.state !== "later") return [];
    return [{ kind: "outcome", key: id, row: { ...row, state: "open", wake: null } }];
  },

  // Closed (`outcome_close`): done, no longer offered, no wake. One done already, or with a task still owed under it
  // (it or an outcome under it, at any depth: every owed task is in the copy), draws nothing.
  "outcome.close"(args, ctx) {
    const a = obj(args);
    const id = str(a.outcome);
    const row = id ? ctx.get("outcome", id) : undefined;
    if (!id || !row || row.state === "done") return [];
    const under = new Set([id]);
    const outcomes = rowsOf(ctx, "outcome");
    for (let grew = true; grew; ) {
      grew = false;
      for (const [key, o] of outcomes) if (!under.has(key) && typeof o.parent === "string" && under.has(o.parent)) (under.add(key), (grew = true));
    }
    if (rowsOf(ctx, "item").some(([, i]) => typeof i.outcome === "string" && under.has(i.outcome) && (i.state === "open" || i.state === "later"))) return [];
    return [{ kind: "outcome", key: id, row: { ...row, state: "done", offered: false, wake: null } }];
  },

  // ------------------------------------------------------------------ tasks (`reduce/item.rs`, member-direct)

  // Held by someone else (`item::hold`): the holder as sent, its claim let go. The state stays; a held-until time
  // brings its wake forward. A member or role the copy does not have, or one of another project, draws nothing.
  "item.hold"(args, ctx) {
    const a = obj(args);
    const t = ownedItem(a, ctx);
    const h = obj(a.holder);
    if (!t || h !== a.holder || (a.target != null && a.clear_target === true)) return [];
    // A note past `hub::HOLD_NOTE_CHARS_MOST`, counted before it is trimmed, is refused.
    if (typeof a.note === "string" && [...a.note].length > HOLD_NOTE_CHARS_MOST) return [];
    const [id, row] = t;
    switch (h.kind) {
      case "member":
        if (typeof h.member !== "string" || !ctx.get("member", h.member)) return [];
        break;
      case "agent": {
        const role = h.role ?? null;
        if (role !== null) {
          const r = typeof role === "string" ? ctx.get("role", role) : undefined;
          const scope = obj(r?.scope);
          if (!r || (scope.kind === "project" && scope.project !== row.project)) return [];
        }
        break;
      }
      case "time":
        if (!(typeof h.until === "number" && Number.isInteger(h.until))) return [];
        break;
      case "outside":
      case "system":
      case "none":
        break;
      default:
        return [];
    }
    const holder: Row = h.kind === "agent" ? { kind: "agent", role: h.role ?? null } : h;
    // The note it was handed on with, as the item keeps it (`hub::note_kept`): trimmed, none when empty.
    const note = typeof a.note === "string" ? rustTrim(a.note) : "";
    const change: Record<string, Json | undefined> = { holder, claim: null, placing: undefined, stuck: undefined, held_note: note || undefined };
    if (typeof a.target === "string" && a.target) change.target = a.target;
    else if (a.clear_target === true) change.target = undefined;
    if (a.auto_dispatch === true) (change.auto_dispatch = true), (change.auto_dispatches = undefined);
    // Off, it is written so (`Item::auto_dispatch`, never skipped), as the hub's row reads back.
    else if (a.auto_dispatch === false) change.auto_dispatch = false;
    if (h.kind === "time") change.wake_due = earliest(row.wake_due, h.until as number);
    return [{ kind: "item", key: id, row: withRow(row, change) }];
  },

  // Parked until a time (`item::park`): Later, its claim let go, its wake due at the park's time or a sooner open time
  // wait or time hold. The park wakes before it go (a re-park replaces them), so an earlier park's time is not kept.
  // One parked for an event alone draws nothing: the hub may bring it back at once.
  "item.park"(args, ctx) {
    const a = obj(args);
    const t = ownedItem(a, ctx);
    const until = typeof a.until === "number" && Number.isInteger(a.until) ? a.until : null;
    if (!t || until === null) return [];
    if (a.event !== undefined && a.event !== null) return [];
    const [id, row] = t;
    return [{ kind: "item", key: id, row: withRow(row, { state: "later", claim: null, placing: undefined, stuck: undefined, wake_due: earliest(nonParkTimeDue(row), until) }) }];
  },

  // Moved under another outcome of its own project (`item::move_`): last among its new siblings unless a rank is
  // given, off its thread. A move to another project (where its holder and target may change) waits for the hub.
  "item.move"(args, ctx) {
    const a = obj(args);
    const id = str(a.item);
    const row = id ? ctx.get("item", id) : undefined;
    const to = str(a.outcome);
    const dest = to ? ctx.get("outcome", to) : undefined;
    if (!id || !row || !to || !dest || dest.project !== row.project) return [];
    if (a.project != null && a.project !== dest.project) return [];
    // Where it goes is a live project whose gates it names (`gates_known`), or the hub refuses it.
    const project = typeof dest.project === "string" ? ctx.get("project", dest.project) : undefined;
    if (!project || project.state === "archived") return [];
    // A project's settings that name no gates hold the four every project has (`default_gates`).
    const held = obj(project.settings).gates;
    const gates = Array.isArray(held) ? held.map((g) => obj(g).name) : ["outside", "spends", "irreversible", "rules"];
    if (Array.isArray(row.gate) && row.gate.some((g) => !gates.includes(g))) return [];
    if (a.rank != null && !isRank(a.rank)) return [];
    let rank = isRank(a.rank) ? a.rank : undefined;
    if (!rank) {
      const last = rowsOf(ctx, "item")
        .filter(([key, i]) => key !== id && i.outcome === to && isRank(i.rank))
        .map(([, i]) => i.rank as string)
        .sort()
        .pop();
      rank = last ? rankBetween(last, undefined) : rankBetween(undefined, undefined);
    }
    return [{ kind: "item", key: id, row: withRow(row, { outcome: to, thread: null, rank, stuck: undefined }) }];
  },

  // Closed by hand (`item::close`, with the member's note as proof): done, so it leaves the copy's open tasks at once.
  // Only a manual proof with words is drawn; one the hub must match against what the task closes on is left to it.
  "item.close"(args, ctx) {
    const a = obj(args);
    const t = ownedItem(a, ctx);
    const proof = obj(a.proof);
    if (!t || proof !== a.proof || proof.kind !== "manual" || typeof proof.note !== "string" || !proof.note.trim()) return [];
    if (obj(t[1].closes_on).kind !== "manual") return [];
    return [{ kind: "item", key: t[0], row: null }];
  },

  // Dropped with a note (`item::drop`): it leaves the copy's open tasks at once.
  "item.drop"(args, ctx) {
    const a = obj(args);
    const t = ownedItem(a, ctx);
    if (!t || typeof a.note !== "string" || !a.note.trim()) return [];
    return [{ kind: "item", key: t[0], row: null }];
  },

  // ------------------------------------------------------------------ Inbox and seen marks

  // A notice dismissed (`notice.dismiss`): kept by the hub as past, so it leaves the copy at once.
  "notice.dismiss"(args, ctx) {
    const id = str(obj(args).notice);
    return id && ctx.get("notice", id) ? [{ kind: "notice", key: id, row: null }] : [];
  },

  // A list read up to a revision (`list_seen`): the member's own mark, only ever forward.
  "member.seen"(args, ctx) {
    const a = obj(args);
    const list = a.list;
    const rev = typeof a.rev === "number" && Number.isInteger(a.rev) && a.rev >= 0 ? a.rev : null;
    if (!ctx.member || (list !== "what_changed" && list !== "needs_you") || rev === null) return [];
    const key = `${ctx.member}:workspace:list:${list}`;
    const old = ctx.get("seen", key);
    if (typeof old?.seen_rev === "number" && old.seen_rev >= rev) return [];
    const row: Row = old
      ? { ...old, seen_rev: rev, at: ctx.now }
      : { member: ctx.member, row: { kind: "workspace", id: `list:${list}` }, seen_rev: rev, at: ctx.now, list, rev: 0, created_rev: 0 };
    return [{ kind: "seen", key, row }];
  },

  // The member's In-app chat read up to `read_at` (`member.mark_in_app_read`): on his own row, only ever forward, and
  // never past this device's clock (the hub keeps one ahead of its own as its now). Every screen of his counts it at
  // once: Home's row, the rail, the dock and the badge.
  "member.mark_in_app_read"(args, ctx) {
    const at = obj(args).read_at;
    const row = ctx.member ? ctx.get("member", ctx.member) : undefined;
    if (!row || typeof at !== "number" || !Number.isInteger(at) || at < 0) return [];
    const read = Math.min(at, Math.max(ctx.now, 0));
    if (typeof row.in_app_read_at === "number" && row.in_app_read_at >= read) return [];
    return [{ kind: "member", key: ctx.member, row: { ...row, in_app_read_at: read } }];
  },

  // What's New of a release dismissed (`whats_new_seen`): on the member's own row, in the record's normal form, and
  // only ever forward by release order.
  "member.whats_new_seen"(args, ctx) {
    const given = str(obj(args).version);
    const row = ctx.member ? ctx.get("member", ctx.member) : undefined;
    if (!row || given === undefined || [...given.trim()].length > 64) return [];
    const version = releaseOf(given);
    if (!version) return [];
    const held = typeof row.whats_new_seen === "string" ? releaseOf(row.whats_new_seen) : undefined;
    if (held && releaseCmp(held, version) >= 0) return [];
    return [{ kind: "member", key: ctx.member, row: { ...row, whats_new_seen: releaseText(version) } }];
  },

  // ------------------------------------------------------------------ Views (`reduce/sidebar_page.rs`, member-direct)

  "sidebar_page.archive"(args, ctx) {
    return viewStatus(args, ctx, "archived");
  },
  "sidebar_page.unarchive"(args, ctx) {
    return viewStatus(args, ctx, "pinned");
  },

  // Deleted for good (`sidebar_page::delete`, the member's): it leaves the copy at once.
  "sidebar_page.delete"(args, ctx) {
    const id = str(obj(args).page);
    return id && ctx.get("sidebar_page", id) ? [{ kind: "sidebar_page", key: id, row: null }] : [];
  },

  // A View's title, icon, layout, scope or place among its scope's Views (`update_meta`). Moved to another scope it
  // goes last there; put `before` or `after` another View of its scope, between that one and its neighbour. Anything
  // the hub would refuse draws nothing (a blank or long title, an unknown icon, a full sidebar, a View not there); a
  // deliverable moved (whose slug the hub may make anew), a wiki doc's pin moved (refused) or a new slug waits for the hub.
  "sidebar_page.update_meta"(args, ctx) {
    const a = obj(args);
    const id = str(a.page);
    const row = id ? ctx.get("sidebar_page", id) : undefined;
    if (!id || !row || a.slug !== undefined) return [];
    const next: Row = { ...row };
    if (a.title !== undefined) {
      const title = typeof a.title === "string" ? viewTitle(a.title) : undefined;
      if (!title) return [];
      next.title = title;
    }
    if (a.icon !== undefined) {
      const icon = typeof a.icon === "string" ? a.icon.trim() : "";
      if (!VIEW_ICONS.includes(icon)) return [];
      next.icon = icon;
    }
    // Its own icon as chosen here; a `file` is the hub's to read, so it waits.
    if (a.custom_icon != null) {
      const own = obj(a.custom_icon);
      if (own.kind === "none") delete next.icon_custom;
      else if (own.kind === "brand" && typeof own.brand === "string") next.icon_custom = { kind: "brand", brand: own.brand };
      else if (own.kind === "picture" && typeof own.at === "string") next.icon_custom = { kind: "picture", at: own.at };
      else if (own.kind === "svg" && typeof own.svg === "string") next.icon_custom = { kind: "svg", svg: own.svg };
      else return [];
    }
    if (a.layout !== undefined) {
      if (a.layout !== "reading" && a.layout !== "wide" && a.layout !== "full") return [];
      next.layout = a.layout;
    }
    const home = a.home === true;
    const project = a.project ?? null;
    if (project !== null && typeof project !== "string") return [];
    if (home && project !== null) return [];
    if (home || project !== null) {
      const to = home ? null : project;
      if (to !== null) {
        const p = ctx.get("project", to);
        if (!p || p.state === "archived") return [];
      }
      if (to !== viewScope(row)) {
        // A pin's new address is the hub's to give; a wiki doc's pin never leaves its own project's sidebar.
        if (row.deliverable != null || row.wiki_page != null) return [];
        const there = viewsIn(ctx, to);
        if (there.length >= VIEWS_MOST || there.some(([, r]) => r.slug === row.slug)) return [];
        if (to === null) delete next.project;
        else next.project = to;
        const last = there[there.length - 1]?.[1].rank as string | undefined;
        next.rank = last ? rankBetween(last, undefined) : rankBetween(undefined, undefined);
      }
    }
    if (a.before != null || a.after != null) {
      if (a.before != null && a.after != null) return [];
      const named = str(a.before ?? a.after);
      const others = viewsIn(ctx, viewScope(next)).filter(([key]) => key !== id);
      const at = others.findIndex(([key]) => key === named);
      if (!named || at < 0) return [];
      const rank = (i: number) => others[i]?.[1].rank as string | undefined;
      next.rank = a.before != null ? rankBetween(at > 0 ? rank(at - 1) : undefined, rank(at)) : rankBetween(rank(at), rank(at + 1));
    }
    if (JSON.stringify(next) === JSON.stringify(row)) return [];
    next.updated_at = ctx.now;
    return [{ kind: "sidebar_page", key: id, row: next }];
  },

  // ------------------------------------------------------------------ wiki docs (`reduce/wiki.rs`, member-direct)

  // Pinned or unpinned (`wiki.pin`, the member's): the project's Rules stay pinned; the same again draws nothing.
  "wiki.pin"(args, ctx) {
    const a = obj(args);
    const p = wikiPageOf(a, ctx);
    const pinned = typeof a.pinned === "boolean" ? a.pinned : undefined;
    if (!p || pinned === undefined || !ctx.member) return [];
    if (a.contact == null && p[1].slug === "rules" && !pinned) return [];
    if ((p[1].pinned === true) === pinned) return [];
    return [{ kind: "wiki_page", key: p[0], row: { ...p[1], pinned } }];
  },

  "wiki.archive"(args, ctx) {
    const a = obj(args);
    const p = wikiPageOf(a, ctx);
    if (!p || !ctx.member || p[1].archived === true || (a.contact == null && p[1].slug === "rules")) return [];
    return [{ kind: "wiki_page", key: p[0], row: { ...p[1], archived: true, updated_at: ctx.now, updated_by: { kind: "member", member: ctx.member } } }];
  },

  "wiki.unarchive"(args, ctx) {
    const p = wikiPageOf(obj(args), ctx);
    if (!p || !ctx.member || p[1].archived !== true) return [];
    return [{ kind: "wiki_page", key: p[0], row: { ...p[1], archived: false, updated_at: ctx.now, updated_by: { kind: "member", member: ctx.member } } }];
  },

  // Checked as current (`wiki.verify`): verified now, no longer stale nor in need of review. One that names a version
  // other than the page's draws nothing (the hub refuses it).
  "wiki.verify"(args, ctx) {
    const a = obj(args);
    const p = wikiPageOf(a, ctx);
    if (!p || (a.version != null && a.version !== p[1].version)) return [];
    return [{ kind: "wiki_page", key: p[0], row: withRow(p[1], { verified_at: ctx.now, stale_reason: undefined, stale_at: undefined, needs_review: false, review_paths: undefined }) }];
  },

  // Flagged stale (`wiki.flag_stale`): the reason trimmed, of any length; the same reason again draws nothing.
  "wiki.flag_stale"(args, ctx) {
    const a = obj(args);
    const p = wikiPageOf(a, ctx);
    const reason = str(a.reason)?.trim();
    if (!p || !reason || p[1].stale_reason === reason) return [];
    return [{ kind: "wiki_page", key: p[0], row: { ...p[1], stale_reason: reason, stale_at: ctx.now } }];
  },

  // ------------------------------------------------------------------ routines and the queue

  // Turned on or to Test (`routine.turn_on`, the member's; `routine.test`) at once, when it runs no program anywhere
  // (`runs_scripts`: a watcher, an integration trigger, a gate or a script): one that does is refused when a place no
  // longer serves it, which only the hub knows, and waits for its answer. When it runs next is the hub's to say.
  "routine.turn_on"(args, ctx) {
    return ctx.member && !runsScripts(args, ctx) ? routineState(args, ctx, "on") : [];
  },
  "routine.test"(args, ctx) {
    return !runsScripts(args, ctx) ? routineState(args, ctx, "test") : [];
  },

  // Turned off (`routine.turn_off`, the member's) at once.
  "routine.turn_off"(args, ctx) {
    return ctx.member ? routineState(args, ctx, "off") : [];
  },

  // Removed (`routine.remove`, the member's): it leaves the copy at once, unless a run is going (the hub refuses it).
  "routine.remove"(args, ctx) {
    const id = str(obj(args).routine);
    const row = id ? ctx.get("routine", id) : undefined;
    if (!id || !row || !ctx.member || row.running != null) return [];
    return [{ kind: "routine", key: id, row: null }];
  },

  // Taken off the queue (`queue.cancel`): the entry leaves the copy at once. (A queued thread goes back to sleep: the
  // hub's row says so, with what else it let go.)
  "queue.cancel"(args, ctx) {
    const key = queueKey(obj(args).who);
    return key && ctx.get("queue_entry", key) ? [{ kind: "queue_entry", key, row: null }] : [];
  },

  // Run next (`queue.run_next`): marked now, at the head of its line.
  "queue.run_next"(args, ctx) {
    const key = queueKey(obj(args).who);
    const row = key ? ctx.get("queue_entry", key) : undefined;
    return key && row ? [{ kind: "queue_entry", key, row: { ...row, run_next: ctx.now } }] : [];
  },

  "thread.rename"(args, ctx) {
    const a = obj(args);
    const thread = str(a.thread);
    const row = thread ? ctx.get("thread", thread) : undefined;
    if (!thread || !row) return [];
    return [{ kind: "thread", key: thread, row: { ...row, title: a.title ?? "" } }];
  },

  // The ranks the outcomes had between them, handed out again in the new
  // order: what the hub does, unless two shared a rank, when it makes new
  // ones (and its answer redraws them).
  "outcome.reorder"(args, ctx) {
    const a = obj(args);
    const order = Array.isArray(a.order) ? a.order.filter((id): id is string => typeof id === "string") : [];
    const rows = order.map((id) => ctx.get("outcome", id));
    if (rows.length === 0 || rows.some((row) => !row || row.project !== a.project)) return [];
    const ranks = rows.map((row) => str(row!.rank) ?? "").sort();
    if (ranks.some((rank, at) => at > 0 && rank === ranks[at - 1])) return [];
    return order.flatMap((id, at): Edit[] => {
      const row = rows[at]!;
      const rank = ranks[at]!;
      return row.rank === rank ? [] : [{ kind: "outcome", key: id, row: { ...row, rank } }];
    });
  },

  "thread.seen"(args, ctx) {
    const a = obj(args);
    const thread = str(a.thread);
    if (!thread) return [];
    const key = `${ctx.member}:thread:${thread}`;
    const old = ctx.get("seen", key);
    const row: Row = {
      member: ctx.member,
      row: { kind: "thread", id: thread },
      seen_rev: a.rev ?? 0,
      rev: old?.rev ?? 0,
      created_rev: old?.created_rev ?? 0,
    };
    return [{ kind: "seen", key, row }];
  },

  "ask.answer"(args, ctx) {
    const a = obj(args);
    const id = str(a.ask);
    const ask = id ? ctx.get("ask", id) : undefined;
    if (!id || !ask || !Array.isArray(ask.parts)) return [];
    if (keepsSecret(ask, a) || leasesSecret(ask, a, vaultLocked(ctx))) return [];
    const row = answerOne(ask, a, ctx);
    // Closed by this answer: the thread that asked is told, and woken (`reduce/ask.rs::told_asker`).
    const woken = row === null ? answeredWakes(ctx, new Map([[id, { ...ask, parts: answeredParts(ask, a, ctx) }]])) : [];
    return [{ kind: "ask", key: id, row }, ...woken];
  },

  // A member dismisses an open ask (`ask.withdraw`): it leaves the copy at once, as an answered one does, and comes
  // back if the hub refuses. An ask already closed, or not in the copy, draws nothing.
  "ask.withdraw"(args, ctx) {
    const a = obj(args);
    const id = str(a.ask);
    const ask = id ? ctx.get("ask", id) : undefined;
    if (!id || !ask || ask.state !== "open") return [];
    const gone: Edit = { kind: "ask", key: id, row: null };
    // A dismissal with a note wakes each thread that asked, with the note (`reduce/ask.rs::dismissed_line`): what to do
    // instead. Files or references alone are a note. With none it goes quietly; a note of any length is told whole.
    const note = typeof a.note === "string" ? rustTrim(a.note) : "";
    const { note_files, note_refs } = noteDrawn(a);
    const attached = !!note_files || !!note_refs;
    if (!note && !attached) return [gone];
    const head = `The member dismissed your ask \u201c${rustTrim(String(ask.title ?? ""))}\u201d (${id}) with${note ? ` a note:\n  ${note.replaceAll("\n", "\n  ")}` : ":"}`;
    const text = `${head}\n  Dismissing is not an answer; do not treat it as approval. Act on ${note ? "the note above" : "what is attached"}, or raise a new ask if you still need a decision.`;
    // Word for word the hub's, naming the ask (dismissed once ever): any told message holding it is the hub's copy. What
    // is attached is the hub's to name (each file's name and size, each reference's title), between the two: its copy is
    // then known by its start.
    const why: Told = { text, heads: [attached ? head : text], once: true };
    return [gone, ...askThreads(ask).flatMap((thread) => wakeEdits(ctx, thread, [{ part: "", things: [why] }], new Set([id])))];
  },

  // Several parts at once, of one ask or of many (`ask.answer_many`): each drawn as `ask.answer` draws it, in order,
  // an ask answered whole leaving the copy.
  "ask.answer_many"(args, ctx) {
    const a = obj(args);
    const answers = Array.isArray(a.answers) ? (a.answers as Json[]).map(obj) : [];
    const drawn = new Map<string, Row | null>();
    // Each ask that was open, with every answer given it here (one after it closed too): those they close wake their
    // threads.
    const opened = new Map<string, Row>();
    for (const one of answers) {
      const id = str(one.ask);
      if (!id) continue;
      const ask = drawn.has(id) ? drawn.get(id) : ctx.get("ask", id);
      const given = { ...one, through: a.through ?? "" };
      const closing = opened.get(id);
      if (!ask && closing) opened.set(id, { ...closing, parts: answeredParts(closing, given, ctx) });
      if (!ask || !Array.isArray(ask.parts)) continue;
      // A secret lease's answer waits for the hub, here as alone (`leasesSecret`): the rest of the batch is drawn.
      if (leasesSecret(ask, one, vaultLocked(ctx))) continue;
      if (ask.state === "open") opened.set(id, keepsSecret(ask, given) ? ask : { ...ask, parts: answeredParts(ask, given, ctx) });
      drawn.set(id, answerOne(ask, given, ctx));
    }
    // Each ask the answers close tells its thread, one wake for each thread (`reduce/ask.rs::tell_each`).
    const closed = new Map([...opened].filter(([id]) => drawn.get(id) === null));
    return [...[...drawn].map(([key, row]) => ({ kind: "ask", key, row })), ...answeredWakes(ctx, closed)];
  },

  // An access request answered (`integration.resolve_access_request`): answered, it is no longer open, and leaves the copy
  // at once, as an ask does. What the answer gives (the place's policy, a grant for the thread, other machines turned on) is
  // the hub's to say: it holds the level to the profile's own and to what the integration offers. One not in the copy, or
  // answered already, draws nothing; refused, it is there again.
  "integration.resolve_access_request"(args, ctx) {
    const id = str(obj(args).request);
    const row = id ? ctx.get("integration_access_request", id) : undefined;
    return id && row && row.state !== "answered" ? [{ kind: "integration_access_request", key: id, row: null }] : [];
  },

  // The member's drafts on a deliverable sent as one batch (`deliverable.note_send_batch`): the thread it names is woken
  // with them at once, as the hub wakes it once the batch is sent (`hub/deliverables.rs::wake_for_notes`). Drawn from
  // the command's own words alone (the copy holds no deliverable or note rows): the notes it names (none named: every
  // draft of the sender's), and the edits it returns (`edits_from`). One that names no thread, names no notes and
  // returns no edits, or a thread the copy does not hold or has settled, draws nothing.
  "deliverable.note_send_batch"(args, ctx) {
    const a = obj(args);
    const deliverable = str(a.deliverable);
    const thread = str(a.thread);
    if (!deliverable || !thread) return [];
    const notes = Array.isArray(a.notes) ? (a.notes as Json[]).filter((n): n is string => typeof n === "string") : a.notes == null ? null : [];
    const things = deliverableThings(deliverable, notes, [], typeof a.edits_from === "string");
    return wakeEdits(ctx, thread, [{ part: "", things, whole: true }]);
  },

  // A note added and sent at once (`deliverable.note_add` with `send`): told as a batch of one, as the tray's batches
  // are, to the thread it names. A draft (`send` left out) wakes nobody.
  "deliverable.note_add"(args, ctx) {
    const a = obj(args);
    if (a.send !== true) return [];
    const deliverable = str(a.deliverable);
    const thread = str(a.thread);
    const body = typeof a.body === "string" ? rustTrim(a.body) : "";
    if (!deliverable || !thread || !body) return [];
    return wakeEdits(ctx, thread, [{ part: "", things: deliverableThings(deliverable, null, [body], false), whole: true }]);
  },

  // The member's own UI preferences (`member.set_ui_prefs`), drawn on his member row at once as the hub keeps them
  // (`set_ui_prefs`, `apply_patch`): a patch over what the row holds, each waiting change over the one before. A
  // revoked or unknown member, a patch the hub would refuse, or one that changes nothing draws nothing; the row the
  // hub sends has the last word. With nothing left set, the row carries no `ui_prefs` (the hub leaves it out).
  "member.set_ui_prefs"(args, ctx) {
    const row = ctx.member ? ctx.get("member", ctx.member) : undefined;
    if (!row || row.revoked === true) return [];
    const kept = applyMemberUiPrefsPatch(row.ui_prefs, args);
    if (kept.refused) return [];
    if (JSON.stringify(kept.prefs) === JSON.stringify(heldMemberUiPrefs(row.ui_prefs))) return [];
    const next: Row = { ...row };
    if (kept.prefs) next.ui_prefs = kept.prefs as unknown as Json;
    else delete next.ui_prefs;
    return [{ kind: "member", key: ctx.member, row: next }];
  },

  // A queued message was delivered. Only the hub says so: from a client it
  // is always refused (`hub_only`), and what it drew is taken back.
  "hub.queued_sent"(args, ctx) {
    const a = obj(args);
    const thread = str(a.thread);
    const row = thread ? ctx.get("thread", thread) : undefined;
    if (!thread || !row || !Array.isArray(row.queued)) return [];
    const queued = (row.queued as Row[]).filter((m) => m.id !== a.message);
    return [{ kind: "thread", key: thread, row: { ...row, queued } }];
  },

  // A project's Hive Review schedule, as the record sets it (`review_schedule_set`): a `cadence`, `skip_when_inactive`
  // or both, the other kept; none yet, it starts Off with the skip on. Only a new cadence (or a first schedule) moves
  // the next run and when it was set; the same again draws nothing (the hub skips it). The skip is written as the hub
  // writes it: left out while on, `false` when off, never added by a change of cadence alone (G35).
  "wiki.review_schedule_set"(args, ctx) {
    const a = obj(args);
    const project = str(a.project);
    const cadence = str(a.cadence);
    const skipGiven = typeof a.skip_when_inactive === "boolean" ? a.skip_when_inactive : undefined;
    if (!project || (cadence === undefined && skipGiven === undefined)) return [];
    if (cadence !== undefined && !Object.prototype.hasOwnProperty.call(REVIEW_EVERY, cadence)) return [];
    const old = ctx.get("wiki_review_schedule", project);
    const was = old && typeof old.cadence === "string" ? old.cadence : "off";
    const wasSkip = old?.skip_when_inactive !== false;
    const next = cadence ?? was;
    const skip = skipGiven ?? wasSkip;
    // None in the copy (nor drawn by an earlier command still waiting): the hub makes it now.
    const fresh = !old;
    if (!fresh && next === was && skip === wasSkip) return [];
    const row: Row = old ? { ...old } : { project, cadence: "off", runs: 0, thread_runs: 0, rev: 0, created_rev: 0 };
    if (fresh || next !== was) {
      const every = REVIEW_EVERY[next] ?? null;
      if (every === null) delete row.next_run_at;
      else row.next_run_at = ctx.now + every;
      row.set_at = ctx.now;
    }
    row.cadence = next;
    onUnlessOff(row, "skip_when_inactive", skip);
    if (ctx.member) row.set_by = { kind: "member", member: ctx.member };
    return [{ kind: "wiki_review_schedule", key: project, row }];
  },

  // Hive check-in, as the record sets it (`set_hive_heartbeat`): `minutes` apart (`0` off; left out, the hub's own,
  // kept out of the row), or with `skip_when_inactive` alone only that switch, the interval kept. A new interval counts
  // again from now. One out of bounds draws nothing: the hub refuses it.
  "project.set_hive_heartbeat"(args, ctx) {
    const a = obj(args);
    const minutes = a.minutes ?? null;
    if (minutes !== null && !(u32(minutes) && (minutes === 0 || (minutes >= HEARTBEAT_MIN && minutes <= HEARTBEAT_MAX)))) return [];
    const skipGiven = typeof a.skip_when_inactive === "boolean" ? a.skip_when_inactive : undefined;
    return projectSettings(ctx, str(a.project), (settings, row) => {
      const was = u32(settings.hive_heartbeat_mins) ? settings.hive_heartbeat_mins : null;
      const wasSkip = settings.hive_check_in_skip_when_inactive !== false;
      const next = minutes === null && skipGiven !== undefined ? was : minutes;
      const skip = skipGiven ?? wasSkip;
      if (next === was && skip === wasSkip) return false;
      if (next === null) delete settings.hive_heartbeat_mins;
      else settings.hive_heartbeat_mins = next;
      onUnlessOff(settings, "hive_check_in_skip_when_inactive", skip);
      if (next !== was) row.hive_beat_at = ctx.now;
      return true;
    });
  },

  // Stuck if silent for, as the record sets it (`set_stuck_if_silent`): the minutes, or none for the hub's own (written
  // `null`, as the hub writes it). `0` draws nothing: the hub refuses it.
  "project.set_stuck_if_silent"(args, ctx) {
    const a = obj(args);
    const minutes = a.minutes ?? null;
    if (minutes !== null && !(u32(minutes) && minutes > 0)) return [];
    return projectSettings(ctx, str(a.project), (settings) => {
      const was = u32(settings.stuck_if_silent) ? settings.stuck_if_silent : u32(settings.quiet_after) ? settings.quiet_after : null;
      if (was === minutes) return false;
      // Kept before as `quiet_after`: the hub writes it back as `stuck_if_silent` only.
      delete settings.quiet_after;
      settings.stuck_if_silent = minutes;
      return true;
    });
  },

  // A project's memory filters, as the record sets them (`memory.rs` `set_filters`): soft defaults, applied at once and
  // never asked. `default_excluded`, `interests` or both, memory on or off left as it is. Interests name other projects
  // only, each once (the project itself is always looked in), each one the hub has: a project not in the copy draws
  // nothing (the hub refuses it). Written as the hub writes `Memory`: `default_excluded` only when on, `interests` left
  // out when `all`, and inside it `projects` left out when none and `projectless` only when on.
  "project.set_memory_filters"(args, ctx) {
    const a = obj(args);
    const excluded = a.default_excluded ?? null;
    if (excluded !== null && typeof excluded !== "boolean") return [];
    const asked = a.interests ?? null;
    if (excluded === null && asked === null) return [];
    let interests: Row | null | undefined;
    const project = str(a.project);
    if (asked !== null) {
      const i = obj(asked);
      if (i !== asked) return [];
      const mode = i.mode ?? "all";
      const named = i.projects ?? [];
      const projectless = i.projectless ?? false;
      if (typeof mode !== "string" || !INTEREST_MODES.includes(mode)) return [];
      if (!Array.isArray(named) || named.some((n) => typeof n !== "string") || typeof projectless !== "boolean") return [];
      const projects: string[] = [];
      for (const n of named as string[]) {
        if (n === project || projects.includes(n)) continue;
        if (!ctx.get("project", n)) return [];
        projects.push(n);
      }
      // `all` is the default, left out of the row; `only` with none named is the project alone, `except` with none all.
      interests = mode === "all" ? null : { mode, ...(projects.length ? { projects } : {}), ...(projectless ? { projectless: true } : {}) };
    }
    return projectSettings(ctx, project, (settings) => {
      const was = memoryOf(settings.memory);
      const next: Row = { ...was };
      if (excluded !== null) {
        if (excluded) next.default_excluded = true;
        else delete next.default_excluded;
      }
      if (interests !== undefined) {
        if (interests === null) delete next.interests;
        else next.interests = interests;
      }
      if (JSON.stringify(sameMemory(next)) === JSON.stringify(sameMemory(was))) return false;
      settings.memory = next;
      return true;
    });
  },

  // The member's own notification choices, as the record patches them (`apply_patch`): a field left out stays as it
  // was; a category back at its default is dropped; quiet hours turned off are let go (never kept as `start == end`,
  // which is all day); an override named `null` or empty is let go. Back at every default, the row holds none.
  "member.set_notification_prefs"(args, ctx) {
    const a = obj(args);
    const old = ctx.member ? ctx.get("member", ctx.member) : undefined;
    if (!old) return [];
    const was = obj(old.notification_prefs);
    const next: Row = {
      enabled: was.enabled !== false,
      categories: { ...obj(was.categories) },
      suppress_when_focused_elsewhere: was.suppress_when_focused_elsewhere !== false,
      ...(was.quiet_hours ? { quiet_hours: was.quiet_hours } : {}),
      device_overrides: { ...obj(was.device_overrides) },
      project_overrides: { ...obj(was.project_overrides) },
      ...(typeof was.badge_source === "string" ? { badge_source: was.badge_source } : {}),
      ...(typeof was.preview_privacy === "string" ? { preview_privacy: was.preview_privacy } : {}),
      ...(typeof was.sound === "string" ? { sound: was.sound } : {}),
      category_sounds: { ...obj(was.category_sounds) },
      ...(was.updates_in_app === false ? { updates_in_app: false } : {}),
      ...(was.in_app ? { in_app: was.in_app } : {}),
      ...(was.push ? { push: was.push } : {}),
    };
    let named = false;
    if (a.enabled !== undefined && a.enabled !== null) {
      if (typeof a.enabled !== "boolean") return [];
      next.enabled = a.enabled;
      named = true;
    }
    if (a.categories !== undefined && a.categories !== null) {
      const cats = categoriesOf(a.categories);
      if (!cats) return [];
      const held = next.categories as Row;
      for (const [k, on] of Object.entries(cats)) {
        // A shared switch reaches both ways: let go only where it is each way's default.
        if (notifyDefaultBothWays(k, on)) delete held[k];
        else held[k] = on;
      }
      named = true;
    }
    if (a.quiet_hours !== undefined && a.quiet_hours !== null) {
      const q = obj(a.quiet_hours);
      if (q !== a.quiet_hours || !u32(q.start_minute) || !u32(q.end_minute) || q.start_minute >= MINUTES_IN_DAY || q.end_minute >= MINUTES_IN_DAY) return [];
      if (q.enabled === false) delete next.quiet_hours;
      else {
        const zone = typeof q.timezone === "string" ? q.timezone.trim() : "";
        next.quiet_hours = { enabled: true, start_minute: q.start_minute, end_minute: q.end_minute, ...(zone ? { timezone: zone } : {}), allow_blocking_asks: q.allow_blocking_asks === true, ...(q.allow_in_app_assistant === true ? { allow_in_app_assistant: true } : {}) };
      }
      named = true;
    }
    if (a.suppress_when_focused_elsewhere !== undefined && a.suppress_when_focused_elsewhere !== null) {
      if (typeof a.suppress_when_focused_elsewhere !== "boolean") return [];
      next.suppress_when_focused_elsewhere = a.suppress_when_focused_elsewhere;
      named = true;
    }
    for (const field of ["device_overrides", "project_overrides"] as const) {
      if (a[field] === undefined || a[field] === null) continue;
      const o = overridesPatch(next[field], a[field], field === "device_overrides");
      if (!o) return [];
      next[field] = o;
      named = true;
    }
    // What the badge counts, what a lock screen shows and the sound: each kept unless it is the default again.
    for (const [field, allowed] of [
      ["badge_source", BADGE_SOURCES],
      ["preview_privacy", PREVIEW_PRIVACIES],
      ["sound", NOTIFY_SOUNDS],
    ] as const) {
      const v = choiceOf(a[field], allowed);
      if (v === null) return [];
      if (v === undefined) continue;
      if (v === allowed[0]) delete next[field];
      else next[field] = v;
      named = true;
    }
    // The app's own word of a new release: on unless turned off, kept only then.
    if (a.updates_in_app !== undefined && a.updates_in_app !== null) {
      if (typeof a.updates_in_app !== "boolean") return [];
      if (a.updates_in_app) delete next.updates_in_app;
      else next.updates_in_app = false;
      named = true;
    }
    // In-app and push apart: merged into what is kept, `null` letting a channel's choices go.
    for (const ch of NOTIFY_CHANNELS) {
      if (a[ch] === undefined) continue;
      const kept = channelPatch(next[ch], a[ch]);
      if (kept === null) return [];
      if (kept) next[ch] = kept;
      else delete next[ch];
      named = true;
    }
    if (a.category_sounds !== undefined && a.category_sounds !== null) {
      const sounds = categorySoundsOf(a.category_sounds, true);
      if (!sounds) return [];
      const held = next.category_sounds as Row;
      for (const [k, v] of Object.entries(sounds)) {
        if (v === null) delete held[k];
        else held[k] = v;
      }
      named = true;
    }
    if (!named) return [];
    // Written as the record writes it: empty maps and absent quiet hours left out; every default, no field at all.
    for (const f of ["categories", "device_overrides", "project_overrides", "category_sounds"]) if (!Object.keys(obj(next[f])).length) delete next[f];
    const isDefault = next.enabled === true && next.suppress_when_focused_elsewhere === true && Object.keys(next).length === 2;
    const row: Row = { ...old };
    if (isDefault) delete row.notification_prefs;
    else row.notification_prefs = next;
    if (JSON.stringify(row.notification_prefs ?? null) === JSON.stringify(old.notification_prefs ?? null)) return [];
    return [{ kind: "member", key: ctx.member, row }];
  },

  // A project's Can notify you and its agents' pings (`project.set_notifications`): only the fields named change; both
  // on again, the settings hold none.
  "project.set_notifications"(args, ctx) {
    const a = obj(args);
    const can = a.can_notify;
    const pings = a.agent_pings_enabled;
    if ((can !== undefined && can !== null && typeof can !== "boolean") || (pings !== undefined && pings !== null && typeof pings !== "boolean")) return [];
    if (typeof can !== "boolean" && typeof pings !== "boolean") return [];
    return projectSettings(ctx, str(a.project), (settings) => {
      const was = obj(settings.notifications);
      const policy = { can_notify: was.can_notify !== false, agent_pings_enabled: was.agent_pings_enabled !== false };
      const before = JSON.stringify(policy);
      if (typeof can === "boolean") policy.can_notify = can;
      if (typeof pings === "boolean") policy.agent_pings_enabled = pings;
      if (JSON.stringify(policy) === before) return false;
      if (policy.can_notify && policy.agent_pings_enabled) delete settings.notifications;
      else settings.notifications = policy;
      return true;
    });
  },

  // A device's pushes switched on or off (`device.set_push_meta` with `enabled`): only a device that has a push
  // registration; `clear` lets it go.
  "device.set_push_meta"(args, ctx) {
    const a = obj(args);
    const id = str(a.device);
    const old = id ? ctx.get("device", id) : undefined;
    if (!id || !old) return [];
    if (a.clear === true) {
      if (!old.push) return [];
      const { push: _gone, ...rest } = old;
      return [{ kind: "device", key: id, row: rest }];
    }
    if (typeof a.enabled !== "boolean") return [];
    const push = obj(old.push);
    if (push !== old.push || (push.enabled !== false) === a.enabled) return [];
    return [{ kind: "device", key: id, row: { ...old, push: { ...push, enabled: a.enabled } } }];
  },

  // A role changed (`role_updated`): its name (never blank; a project's Hive or workhorse and a built-in role keep
  // theirs, and no other takes the name of one its project has), when to use it, auto-dispatch (left out while on),
  // read-only (left out while off) and its limit (a whole number from 1, or `clear` for none; #23779). Drawn at once so
  // the Roles page's stepper read back mid-save shows the member's last word, never the hub's echo of an older save. A
  // change the hub checks against what the copy does not hold (a model, a harness, an effort, fallbacks, where it runs)
  // waits for it, as does one it refuses (a field both set and emptied) or one that changes nothing.
  "role.update"(args, ctx) {
    const a = obj(args);
    const id = str(a.role);
    const old = id ? ctx.get("role", id) : undefined;
    if (!id || !old || !ctx.member || Object.keys(a).some((k) => !ROLE_DRAWN.includes(k))) return [];
    const clear = a.clear ?? [];
    if (!Array.isArray(clear) || clear.some((f) => typeof f !== "string" || !ROLE_CLEARED.includes(f))) return [];
    const atOnce = a.at_once ?? null;
    const text = a.text ?? null;
    const name = a.name ?? null;
    if (atOnce !== null && !(u32(atOnce) && atOnce >= 1)) return [];
    if (text !== null && typeof text !== "string") return [];
    if (name !== null && (typeof name !== "string" || !rustTrim(name))) return [];
    if ((atOnce !== null && clear.includes("at_once")) || (text !== null && clear.includes("text"))) return [];
    const flags = ["auto_dispatch", "reads_only"].map((f) => a[f] ?? null);
    if (flags.some((v) => v !== null && typeof v !== "boolean")) return [];
    const row: Row = { ...old };
    if (clear.includes("at_once")) row.at_once = null;
    if (clear.includes("text")) row.text = "";
    if (typeof name === "string" && name !== old.name) {
      if (old.built_in != null || old.project_role != null) return [];
      const scope = obj(old.scope);
      const taken = (name === "hive" || name === "workhorse") && scope.kind === "project" && rowsOf(ctx, "role").some(([, r]) => r.project_role === name && obj(r.scope).kind === "project" && obj(r.scope).project === scope.project);
      if (taken) return [];
      row.name = name;
    }
    if (typeof text === "string") row.text = text;
    if (typeof a.auto_dispatch === "boolean") onUnlessOff(row, "auto_dispatch", a.auto_dispatch);
    if (typeof a.reads_only === "boolean") {
      if (a.reads_only) row.reads_only = true;
      else delete row.reads_only;
    }
    if (atOnce !== null) row.at_once = atOnce;
    if (JSON.stringify(row) === JSON.stringify(old)) return [];
    return [{ kind: "role", key: id, row }];
  },

  // ------------------------------------------------------------------ workspace and member (`reduce/setup.rs`, `places.rs`, `personal.rs`, member-direct)

  // Time zone (`set_timezone`): Auto, any spelling, kept as `auto`; UTC as it is. A named zone waits for the hub, which
  // checks it against its time zone database; the same again draws nothing.
  "workspace.set_timezone"(args, ctx) {
    const given = str(obj(args).timezone);
    const to = given === undefined ? undefined : isAutoZone(given) ? "auto" : given === "UTC" ? "UTC" : undefined;
    if (!to) return [];
    return workspaceWith(ctx, (row) => {
      if ((str(row.timezone) ?? "UTC") === to) return false;
      row.timezone = to;
      return true;
    });
  },

  // Auto-settle (`set_auto_settle`): a minute to 365 days, or `null` for off (left out of the row). Always said: left
  // out is refused. The same again draws nothing; the settling itself is the hub's tick.
  "workspace.set_auto_settle"(args, ctx) {
    const a = obj(args);
    if (!Object.hasOwn(a, "after_ms")) return [];
    const ms = a.after_ms ?? null;
    if (ms !== null && !(typeof ms === "number" && Number.isSafeInteger(ms) && ms >= AUTO_SETTLE_LEAST && ms <= AUTO_SETTLE_MOST)) return [];
    return workspaceWith(ctx, (row) => {
      const was = typeof row.auto_settle_after_ms === "number" ? row.auto_settle_after_ms : null;
      if (was === ms) return false;
      if (ms === null) delete row.auto_settle_after_ms;
      else row.auto_settle_after_ms = ms;
      return true;
    });
  },

  // Approvals (`set_asks_first`): one of the record's levels.
  "workspace.set_asks_first"(args, ctx) {
    const to = str(obj(args).asks_first);
    if (!to || !ASKS_FIRST.includes(to)) return [];
    return workspaceWith(ctx, (row) => {
      if ((str(row.asks_first) ?? "nothing") === to) return false;
      row.asks_first = to;
      return true;
    });
  },

  // Merge drafts (`set_drafts_window`): 0 (never) to a day, in milliseconds; the same again draws nothing.
  "workspace.set_drafts_window"(args, ctx) {
    const ms = obj(args).window;
    if (!(typeof ms === "number" && Number.isSafeInteger(ms) && ms >= 0 && ms <= DRAFTS_MOST)) return [];
    return workspaceWith(ctx, (row) => {
      if ((typeof row.drafts_window === "number" ? row.drafts_window : DRAFTS_DEFAULT) === ms) return false;
      row.drafts_window = ms;
      return true;
    });
  },

  // Read aloud (`set_read_aloud`): the voice trimmed (blank lets it go; `null` or left out keeps it, as the record reads
  // `None`), a speed from 0.5 to 2, and listening after. The same again draws nothing.
  "workspace.set_read_aloud"(args, ctx) {
    const a = obj(args);
    const rate = a.rate ?? null;
    const listen = a.listen_after ?? null;
    const voice = a.voice ?? null;
    if (rate !== null && !(typeof rate === "number" && rate >= 0.5 && rate <= 2)) return [];
    if ((listen !== null && typeof listen !== "boolean") || (voice !== null && typeof voice !== "string")) return [];
    const named = typeof voice === "string" ? rustTrim(voice) : "";
    if ([...named].length > VOICE_MOST) return [];
    return workspaceWith(ctx, (row) => {
      const held = obj(row.read_aloud);
      const was = { voice: str(held.voice) || undefined, rate: typeof held.rate === "number" ? held.rate : 1, listen_after: held.listen_after !== false };
      const next = {
        voice: typeof voice === "string" ? named || undefined : was.voice,
        rate: typeof rate === "number" ? rate : was.rate,
        listen_after: typeof listen === "boolean" ? listen : was.listen_after,
      };
      if (next.voice === was.voice && next.rate === was.rate && next.listen_after === was.listen_after) return false;
      row.read_aloud = { ...(next.voice ? { voice: next.voice } : {}), rate: next.rate, listen_after: next.listen_after };
      return true;
    });
  },

  // The assistant's one name (`name_assistant`): trimmed, none is Pill-E.
  "workspace.name_assistant"(args, ctx) {
    const given = str(obj(args).name);
    if (given === undefined) return [];
    const name = rustTrim(given) || ASSISTANT_NAME_DEFAULT;
    return workspaceWith(ctx, (row) => {
      if (row.assistant_name === name) return false;
      row.assistant_name = name;
      return true;
    });
  },

  // The assistant's picture (`set_assistant_picture`): where the hub keeps it (`sha256:` and 64 hex digits), or none
  // to clear it, which leaves the field out of the row as the record writes it. The same again draws nothing; what
  // the record would refuse draws nothing either (the hub's own check that it keeps the picture is left to it).
  "workspace.set_assistant_picture"(args, ctx) {
    const given = obj(args).picture ?? null;
    if (given !== null && (typeof given !== "string" || !/^sha256:[0-9a-f]{64}$/.test(given))) return [];
    return workspaceWith(ctx, (row) => {
      if ((str(row.assistant_picture) ?? null) === given) return false;
      if (given === null) delete row.assistant_picture;
      else row.assistant_picture = given;
      return true;
    });
  },

  // Pause the hub (`pause_hub`): only a running one, and never while a move is under way (the record may be frozen for
  // its copy).
  "workspace.pause_hub"(_args, ctx) {
    return workspaceWith(ctx, (row) => {
      if ((str(row.hub_state) ?? "running") !== "running" || row.hub_move != null) return false;
      row.hub_state = "paused";
      return true;
    });
  },

  // Resume the hub (`resume_hub`): only a paused one.
  "workspace.resume_hub"(_args, ctx) {
    return workspaceWith(ctx, (row) => {
      if (row.hub_state !== "paused") return false;
      row.hub_state = "running";
      return true;
    });
  },

  // How screens reach the hub (`set_connection`), its switches alone: an address of the owner's own, or a relay's,
  // waits for the hub's URL check. The relay turns on only once the hub said its key; the local network back at its
  // default is left out of the row. The same again draws nothing.
  "workspace.set_connection"(args, ctx) {
    const a = obj(args);
    if (a.custom != null || a.relay_url != null) return [];
    const said: Record<string, boolean> = {};
    for (const f of ["tailscale", "lan", "prefer_tailnet", "relay"]) {
      const v = a[f] ?? null;
      if (v === null) continue;
      if (typeof v !== "boolean") return [];
      said[f] = v;
    }
    if (!Object.keys(said).length) return [];
    return workspaceWith(ctx, (row) => {
      const held = obj(row.connection);
      if (held !== row.connection) return false;
      const relay: Row = { ...obj(held.relay) };
      if (said.relay === true && (relay.available !== true || relay.hub_id == null || relay.hub_key == null)) return false;
      const was: Record<string, boolean> = {
        tailscale: obj(held.tailscale).on !== false,
        lan: obj(held.lan).on !== false,
        prefer_tailnet: held.prefer_tailnet !== false,
        relay: relay.on === true,
      };
      if (Object.entries(said).every(([k, v]) => was[k] === v)) return false;
      const c: Row = { ...held };
      if (said.tailscale !== undefined) c.tailscale = { ...obj(held.tailscale), on: said.tailscale };
      if (said.lan !== undefined) {
        const lan: Row = { ...obj(held.lan), on: said.lan };
        if (said.lan && lan.found == null && lan.setup == null) delete c.lan;
        else c.lan = lan;
      }
      if (said.prefer_tailnet !== undefined) c.prefer_tailnet = said.prefer_tailnet;
      if (said.relay !== undefined) {
        if (said.relay && relay.on !== true) relay.turns_on = (typeof relay.turns_on === "number" ? relay.turns_on : 0) + 1;
        relay.on = said.relay;
        c.relay = relay;
      }
      row.connection = c;
      return true;
    });
  },

  // Where new runs start (`workspace_set_target`): a target, or none (left out of the row). The same again draws
  // nothing; one the hub finds it cannot take is refused, and taken back (as `project.set_target`).
  "workspace.set_target"(args, ctx) {
    const target = obj(args).target ?? null;
    if (target !== null && (typeof target !== "string" || !target)) return [];
    return workspaceWith(ctx, (row) => {
      if ((row.default_target ?? null) === target) return false;
      if (target === null) delete row.default_target;
      else row.default_target = target;
      return true;
    });
  },

  // A member renamed (`member_rename`): kept as sent, never blank.
  "member.rename"(args, ctx) {
    const a = obj(args);
    const id = str(a.member);
    const row = id ? ctx.get("member", id) : undefined;
    const name = str(a.name);
    if (!id || !row || name === undefined || !rustTrim(name) || row.name === name) return [];
    return [{ kind: "member", key: id, row: { ...row, name } }];
  },

  // ------------------------------------------------------------------ rules (`reduce/rule.rs`, member-direct)

  // A rule's words or privacy changed by the member (`rule::edit`): only an active rule; words never blank, kept as
  // sent. A way of working a thread wrote becomes the member's own words. A change that names whose words they are
  // (`origin`) or a standing approval's limits waits for the hub, which checks them.
  "rule.edit"(args, ctx) {
    const a = obj(args);
    const id = str(a.rule);
    const old = id ? ctx.get("rule", id) : undefined;
    if (!id || !old || !ctx.member || old.state !== "active" || a.origin != null || a.standing != null) return [];
    const given = a.text ?? null;
    const priv = a.private ?? null;
    if (given !== null && (typeof given !== "string" || !rustTrim(given))) return [];
    if (priv !== null && typeof priv !== "boolean") return [];
    const text = typeof given === "string" ? given : (str(old.text) ?? "");
    const row: Row = { ...old, text };
    if (obj(old.origin).thread != null) row.origin = { member: ctx.member, words: text, at: ctx.now, said_in: null };
    if (typeof priv === "boolean") row.private = priv;
    if (JSON.stringify(row) === JSON.stringify(old)) return [];
    return [{ kind: "rule", key: id, row }];
  },

  // A rule removed (`rule::remove`, the member's): kept, marked removed, by him, now. One removed already draws nothing.
  "rule.remove"(args, ctx) {
    const id = str(obj(args).rule);
    const old = id ? ctx.get("rule", id) : undefined;
    if (!id || !old || !ctx.member || old.state !== "active") return [];
    return [{ kind: "rule", key: id, row: { ...old, state: "removed", removed: { by: { kind: "member", member: ctx.member }, at: ctx.now }, replaced_by: null } }];
  },

  // ------------------------------------------------------------------ places and nodes (`reduce/setup.rs`, `places.rs`, member-direct)

  // A place changed (`place_update`): its name (never blank, kept as sent), at once (from 1), when full, on or off,
  // keep idle (set, or emptied for its own way; never 0, never both), updates, and its region (trimmed; none when
  // empty, left out). A change of its kind, which the hub weighs against the threads and projects there, waits for
  // the hub. Its `rev` stays: Places.tsx sends each next write against it (`writeLane.ts`).
  "place.update"(args, ctx) {
    const a = obj(args);
    const id = str(a.place);
    const old = id ? ctx.get("place", id) : undefined;
    if (!id || !old || !ctx.member || a.kind != null) return [];
    const row: Row = { ...old };
    if (a.name != null) {
      if (typeof a.name !== "string" || !rustTrim(a.name)) return [];
      row.name = a.name;
    }
    if (a.at_once != null) {
      if (!(u32(a.at_once) && a.at_once >= 1)) return [];
      row.at_once = a.at_once;
    }
    if (a.when_full != null) {
      const w = whenFullOf(a.when_full);
      if (!w) return [];
      row.when_full = w;
    }
    if (a.state != null) {
      if (a.state !== "on" && a.state !== "off") return [];
      row.state = a.state;
    }
    const clear = a.clear_keeps_idle ?? false;
    const idle = a.keeps_idle ?? null;
    if (typeof clear !== "boolean" || (idle !== null && !(typeof idle === "number" && Number.isSafeInteger(idle)))) return [];
    if ((clear && idle !== null) || idle === 0) return [];
    if (clear) row.keeps_idle = null;
    if (idle !== null) row.keeps_idle = idle;
    if (a.updates != null) {
      if (typeof a.updates !== "string" || !PLACE_UPDATES.includes(a.updates)) return [];
      row.updates = a.updates;
    }
    if (a.region != null) {
      if (typeof a.region !== "string") return [];
      const region = rustTrim(a.region);
      if (region) row.region = region;
      else delete row.region;
    }
    if (JSON.stringify(row) === JSON.stringify(old)) return [];
    return [{ kind: "place", key: id, row }];
  },

  "node.pause"(args, ctx) {
    return nodeState(ctx, str(obj(args).node), "paused");
  },
  "node.resume"(args, ctx) {
    return nodeState(ctx, str(obj(args).node), "running");
  },
  "node.turn_off"(args, ctx) {
    return nodeState(ctx, str(obj(args).node), "off");
  },

  // The hub's own machine stops taking work (`node_disable_on_hub`): its node paused or off, its place with it; not
  // paired yet, its place alone off. Off already, or no such place, draws nothing (the hub skips it).
  "node.disable_on_hub"(args, ctx) {
    const mode = obj(args).mode;
    const ws = ctx.get("workspace", "workspace");
    if ((mode !== "pause" && mode !== "off") || !ws || !ctx.member) return [];
    const local = str(ws.local_node);
    if (local) return nodeState(ctx, local, mode === "pause" ? "paused" : "off");
    const place = hubNodePlace(ctx);
    if (!place || place[1].state === "off") return [];
    return [{ kind: "place", key: place[0], row: { ...place[1], state: "off" } }];
  },

  // ------------------------------------------------------------------ harnesses and accounts (`reduce/account.rs`, member-direct)

  // A harness's settings (`harness_set`): merged into what it has, an empty value taking one away. A blank name draws
  // nothing (the hub refuses it), nor does a change that leaves them as they were (it skips it).
  "harness.set"(args, ctx) {
    const a = obj(args);
    const id = str(a.harness);
    const old = id ? ctx.get("harness", id) : undefined;
    const given = obj(a.settings);
    if (!id || !old || given !== a.settings) return [];
    const said = Object.entries(given);
    if (said.some(([k, v]) => typeof v !== "string" || !rustTrim(k) || k === "__proto__")) return [];
    const settings: Row = { ...obj(old.settings) };
    let changed = false;
    for (const [k, v] of said) {
      if (v === "") {
        if (Object.hasOwn(settings, k)) (delete settings[k], (changed = true));
      } else if (settings[k] !== v) (settings[k] = v), (changed = true);
    }
    return changed ? [{ kind: "harness", key: id, row: { ...old, settings } }] : [];
  },

  // Switched off (`account::turn_off`): off at once, its cause and end let go. Its sign-in ask withdrawn, and what
  // other accounts serve put back in line, are the hub's rows to say.
  "account.turn_off"(args, ctx) {
    const id = str(obj(args).account);
    const row = id ? ctx.get("account", id) : undefined;
    if (!id || !row || row.state === "off") return [];
    return [{ kind: "account", key: id, row: { ...row, state: "off", cause: null, until: null } }];
  },

  // Switched back on (`account::turn_on`, `when_on`): only one that is off; a sign-in with no credential kept (and not
  // leased) waits to be signed in, any other is ok.
  "account.turn_on"(args, ctx) {
    const id = str(obj(args).account);
    const row = id ? ctx.get("account", id) : undefined;
    if (!id || !row || row.state !== "off") return [];
    const unsigned = row.kind === "sign_in" && !rustTrim(typeof row.credential === "string" ? row.credential : "") && row.leased !== true;
    return [{ kind: "account", key: id, row: { ...row, state: unsigned ? "sign_in" : "ok" } }];
  },

  // A saved reset the hub is let spend when best, or not (`spend_when_best`): named by its id, or by the window it
  // clears where it has none. Armed only with one left and not lapsed by now; so already draws nothing.
  "account.spend_when_best"(args, ctx) {
    const a = obj(args);
    const id = str(a.account);
    const row = id ? ctx.get("account", id) : undefined;
    const resetId = a.reset_id ?? null;
    const clears = a.clears ?? "";
    const on = a.on ?? true;
    if (!id || !row || !Array.isArray(row.saved_resets)) return [];
    if ((resetId !== null && typeof resetId !== "string") || typeof clears !== "string" || typeof on !== "boolean") return [];
    if (!resetId && !rustTrim(clears)) return [];
    const resets = row.saved_resets as Json[];
    const at = resets.findIndex((r) => {
      const x = obj(r);
      return x === r && (resetId ? x.id === resetId : clears !== "" && x.clears === clears);
    });
    if (at < 0) return [];
    const reset = obj(resets[at]);
    if (on && !(typeof reset.left === "number" && reset.left > 0)) return [];
    if (on && typeof reset.expires_at === "number" && reset.expires_at <= ctx.now) return [];
    if ((reset.when_best === true) === on) return [];
    const next = [...resets];
    next[at] = { ...reset, when_best: on };
    return [{ kind: "account", key: id, row: { ...row, saved_resets: next } }];
  },

  // ------------------------------------------------------------------ channels and contacts (`reduce/channel.rs`, `setup.rs`, member-direct)

  // How the agent writes on a channel (`channel_style_set`): its preset, its instructions trimmed (none when empty);
  // custom only with words. None is texting, left out of the row. Written so already draws nothing.
  "channel.style_set"(args, ctx) {
    const a = obj(args);
    const id = str(a.channel);
    const old = id ? ctx.get("channel", id) : undefined;
    if (!id || !old) return [];
    const given = a.style ?? null;
    let style: Row | null = null;
    if (given !== null) {
      const s = obj(given);
      const said = s.instructions ?? null;
      if (s !== given || typeof s.preset !== "string" || !STYLE_PRESETS.includes(s.preset) || (said !== null && typeof said !== "string")) return [];
      const words = said === null ? "" : rustTrim(said);
      if (s.preset === "custom" && !words) return [];
      style = { preset: s.preset, ...(words ? { instructions: words } : {}) };
    }
    if (JSON.stringify(styleOf(old.style)) === JSON.stringify(style)) return [];
    return [{ kind: "channel", key: id, row: withRow(old, { style: style ?? undefined }) }];
  },

  // A contact removed (`contact_remove`): it leaves the copy at once. Their wiki (reached only through them) and their
  // routines turned off are the hub's rows to say.
  "contact.remove"(args, ctx) {
    const id = str(obj(args).contact);
    return id && ctx.member && ctx.get("contact", id) ? [{ kind: "contact", key: id, row: null }] : [];
  },

  // ------------------------------------------------------------------ dictation and sources (`reduce/dictation.rs`, `setup.rs`, member-direct)

  // Cleanup turned off, or left off, at once (`set_cleanup`): its harness, model and effort as given, trimmed, the
  // default prompt again on `reset_prompt`, and whether short dictations skip it and under how many words (kept as the
  // hub keeps them, on and 40 for a row from before them). Turning it on waits for the hub (it checks the harness runs the model on an
  // account here), as do new prompt words (the default is kept as none, and only the hub has its words), a new model
  // that leaves a kept effort to be found again, and an effort the copy's model row does not list. The same again draws
  // nothing.
  "dictation.set_cleanup"(args, ctx) {
    const a = obj(args);
    const row = ctx.get("dictation", DICTATION);
    if (!row || a !== args) return [];
    const opt = (v: Json | undefined): string | null | undefined => (v === undefined || v === null ? null : typeof v === "string" ? v : undefined);
    const [harness, model, effort, prompt] = [opt(a.harness), opt(a.model), opt(a.effort), opt(a.prompt)];
    const enabled = a.enabled ?? null;
    if (harness === undefined || model === undefined || effort === undefined || prompt === undefined) return [];
    if ((enabled !== null && typeof enabled !== "boolean") || (a.reset_prompt !== undefined && typeof a.reset_prompt !== "boolean")) return [];
    // Short dictations skip cleanup: a switch, and a threshold of 1 to 500 words (the hub refuses any other).
    const skip = a.skip_short ?? null;
    const words = a.short_max_words ?? null;
    if (skip !== null && typeof skip !== "boolean") return [];
    if (words !== null && !(typeof words === "number" && Number.isInteger(words) && words >= 1 && words <= 500)) return [];
    const reset = a.reset_prompt === true;
    if (!reset && prompt !== null) return [];
    const was = obj(row.cleanup);
    // A row from before the setting has neither: on, at 40 words, as the hub reads it.
    const wasWords = typeof was.short_max_words === "number" ? was.short_max_words : 40;
    const c = { enabled: was.enabled === true, harness: str(was.harness) ?? "", model: str(was.model) ?? "", effort: str(was.effort) ?? null, prompt: str(was.prompt) ?? "", skip_short: was.skip_short !== false, short_max_words: wasWords };
    const before = JSON.stringify(c);
    if (harness !== null) c.harness = rustTrim(harness);
    if (model !== null) {
      const m = rustTrim(model);
      if (m !== c.model && effort === null && c.effort !== null) return [];
      c.model = m;
    }
    if (effort !== null) {
      const e = rustTrim(effort);
      if (!e) c.effort = null;
      else {
        const offered = c.model ? offeredEffort(ctx, c.model, e) : undefined;
        if (offered === undefined) return [];
        c.effort = offered;
      }
    }
    if (typeof enabled === "boolean") c.enabled = enabled;
    if (reset) c.prompt = "";
    if (typeof skip === "boolean") c.skip_short = skip;
    if (typeof words === "number") c.short_max_words = words;
    if (c.enabled || JSON.stringify(c) === before) return [];
    const cleanup: Row = {
      enabled: false,
      ...(c.harness ? { harness: c.harness } : {}),
      ...(c.model ? { model: c.model } : {}),
      ...(c.effort !== null ? { effort: c.effort } : {}),
      prompt: c.prompt,
      // Said where the row already says them or this write does: an older hub's row never has them drawn ahead.
      ...(was.skip_short !== undefined || skip !== null ? { skip_short: c.skip_short } : {}),
      ...(was.short_max_words !== undefined || words !== null ? { short_max_words: c.short_max_words } : {}),
    };
    return [{ kind: "dictation", key: DICTATION, row: { ...row, cleanup } }];
  },

  // A term added, or one kept changed (`vocab_add`): matched whatever its case, or by `was` to change its spelling;
  // spoken forms and a note given replace those kept, else are kept. One the hub refuses (a blank or long term, `was`
  // not there, renamed onto another term kept, a full vocabulary) or one that changes nothing draws nothing.
  "dictation.vocab_add"(args, ctx) {
    const a = obj(args);
    const row = ctx.get("dictation", DICTATION);
    if (!row || typeof a.term !== "string") return [];
    const term = termOk(a.term);
    const was = a.was ?? null;
    if (term === undefined || (was !== null && typeof was !== "string")) return [];
    const vocab = Array.isArray(row.vocab) ? (row.vocab as Json[]) : [];
    const named = typeof was === "string" && rustTrim(was) !== "";
    const at = named ? vocabAt(vocab, was as string) : vocabAt(vocab, term);
    if (named && at < 0) return [];
    const other = vocabAt(vocab, term);
    if (at >= 0 && other >= 0 && at !== other) return [];
    const kept = at >= 0 ? obj(vocab[at]) : undefined;
    const keptAliases = Array.isArray(kept?.aliases) ? (kept!.aliases as Json[]).filter((x): x is string => typeof x === "string") : [];
    const keptNote = str(kept?.note) ?? "";
    const aliases = a.aliases === undefined || a.aliases === null ? keptAliases : aliasesOk(term, a.aliases);
    const note = a.note === undefined || a.note === null ? keptNote : typeof a.note === "string" ? noteOk(a.note) : undefined;
    if (!aliases || note === undefined) return [];
    const entry = vocabEntry(term, aliases, note);
    if (kept && JSON.stringify(vocabEntry(String(kept.term), keptAliases, keptNote)) === JSON.stringify(entry)) return [];
    if (at < 0 && vocab.length >= VOCAB_MOST) return [];
    const next = [...vocab];
    if (at >= 0) next[at] = entry;
    else next.push(entry);
    return [{ kind: "dictation", key: DICTATION, row: { ...row, vocab: next } }];
  },

  // A term taken out (`vocab_remove`), matched whatever its case; one not there draws nothing.
  "dictation.vocab_remove"(args, ctx) {
    const given = obj(args).term;
    const row = ctx.get("dictation", DICTATION);
    if (!row || typeof given !== "string" || !Array.isArray(row.vocab)) return [];
    const at = vocabAt(row.vocab as Json[], given);
    if (at < 0) return [];
    return [{ kind: "dictation", key: DICTATION, row: { ...row, vocab: (row.vocab as Json[]).filter((_, i) => i !== at) } }];
  },

  // A folder of past sessions removed (`source_remove`, the member's): it leaves the copy at once. Its sessions stay
  // where they are.
  "source.remove"(args, ctx) {
    const a = obj(args);
    const node = str(a.node);
    const path = str(a.path);
    if (!node || path === undefined || !ctx.member) return [];
    const key = `${node}:${path}`;
    return ctx.get("source", key) ? [{ kind: "source", key, row: null }] : [];
  },

  // Not drawn ahead, on purpose: `routine.turn_on` and `routine.test` for a routine that runs a program (see above),
  // `item.reopen` (a closed task is not in
  // the copy, and one past its runs asks the member instead), `project.set_memory` (turning memory off, or a project's Hive turning it on, raises a
  // change ask instead of applying), and `project.set_notices` (gap G38: the record has no such command yet, so there
  // is no row it writes to draw).
  //
  // Nor (OPT-2), each for what only the hub knows or does:
  // - The hub acts first or finishes it (`hub_acts_first`, `hub_finishes`): `workspace.set_release_channel`,
  //   `workspace.set_auto_update`, `node.rename`, `node.enable_on_hub`, `device.rename`, `device.set_node`, `device.revoke`, `account.remove`, `skill.set_access`,
  //   `skill.delete`, `sandbox_provider.update`, `sandbox_provider.remove`, `integration.update`, `.disconnect`,
  //   `.profile_update`, `.profile_remove`, `.set_access`, `.revoke_once` and `.plugin_remove`.
  // - Removed commands the record refuses: `workspace.set_routing`, `workspace.set_api_routing`, `account.set_cap`,
  //   `account.set_order` and `integration.set_routing` (built-in routing removed, ask_01MAEVZ66A72XBWT3GDZJCTFD4).
  // - Checked against what the copy does not hold (models, harnesses, provider catalogs, its time zone database):
  //   `workspace.set_default_model`, `workspace.set_assistant_model`, a named time zone, `harness.set_model`,
  //   `account.set_model`, `account.remove_model`, `pill_router.set_model`, and `role.update` naming a model, harness,
  //   effort, fallbacks or where it runs.
  // - Keys, credentials or a sign-in: `harness.set_auth`, `dictation.set_transcription`, `git_account.update`,
  //   `channel.update`, and an address checked by the hub (`workspace.set_connection` with `custom` or `relay_url`).
  // - Refused while work waits on it, or cascading into rows the copy cannot redraw: `role.remove`, `place.remove`,
  //   `harness.remove`, `channel.remove`, `connection.update`, `connection.remove` and `git_account.remove`.
};
