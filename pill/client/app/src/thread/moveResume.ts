// After Move to (waves/active #30792): a thread stopped before it finished, moved into another place, is asked whether to
// go on there ("Continue in Shop?"): its last message sent again as it was, or a word to pick up where it stopped. Pure,
// so the tests read it with no page; drawn by `MoveTo.tsx`.

import type { Json, Row } from "@pill/sync";
import { mayCarryAttached, readAttached } from "../attach/format";
import type { SentFile } from "../attach/format";
import { withoutNoticeRefs } from "../attach/noticeRef";
import { withoutViewRefs } from "../attach/viewRef";
import { plainOf } from "../attach/userText";
import { withoutDictationSignature } from "../dictation/signature";
import { mayCarryBrief, splitBrief, stripBriefContext } from "./brief";
import { linksAsTokens } from "./composerModel";
import { messageWords } from "./copyAndFork";
import type { Turn } from "./blocks";

/** What Resume sends: the agent picks up where it stopped. */
export const RESUME_PROMPT = "Resume where you left off.";

/** The member's last message, as it can be sent again. */
export interface LastMessage {
  /** Its words as sent, whatever they carry unseen (a brief's tail, the block of what it carries). */
  rawText: string;
  /** Its words as a person reads them (`previewOf`): never a link's address, an id, a brief's body or the dictation note. */
  preview: string;
  /** The files it was sent with, by the ids the hub keeps them under. */
  files: SentFile[];
  /** How many it carries: its own files, else those its words' block lists. */
  fileCount: number;
  /** Its tags (`@` a role or a model), as sent. */
  mentions: Row[];
  /**
   * Whether its `pill-attached` block is the hub's (`mayCarryAttached`): false for the member's plain `thread.send`
   * (#44299 N6), whose block, if any, is words they typed, sent again as they are, never files staged again. Unset: true.
   */
  allowAttached?: boolean;
}

export interface MoveResume {
  /** None: no message of the member's to send again (Resume alone is offered). */
  lastMessage: LastMessage | null;
}

export interface MoveResumeInput {
  row: Row | null | undefined;
  turns: readonly Turn[];
  /** Stop pressed and its interrupt still on the way. */
  stopping: boolean;
  running: boolean;
  queued: boolean;
  messageable: boolean;
  settled: boolean;
}

type Me = Extract<Turn, { kind: "me" }>;

/**
 * A message's words as a person reads them, for the preview alone (what is sent again is its `rawText`, untouched): a
 * brief's own words (else its head), never its body; no block of what it carries, no dictation note; and every link the
 * hub wrote (`pill-ref://`, `pill-att://`, `pill-file://`) or chip the composer made (a long paste's too) read as its
 * name, never its id.
 * `allowAttached` false (`mayCarryAttached`): a block in it is its words, kept in the preview.
 */
export function previewOf(rawText: string, allowAttached = true): string {
  const brief = splitBrief(rawText);
  const words = brief ? brief.own || brief.head : messageWords(stripBriefContext(rawText).shown, { stripAttached: allowAttached, stripPastes: false });
  return plainOf(withoutDictationSignature(words)).trim();
}

/**
 * The last message the member sent in the app (never a channel's: sent again it would be the member's own words). Nor
 * one from any other sender with no channel named (`mayCarryBrief`: a contact's from an older node, an outside
 * caller's `thread.send`). The member's own plain `thread.send` (`attached: false`, #44299 N6) is still theirs to send
 * again: only its block, if any, is read as their words (`mayCarryAttached`), never the files it lists.
 */
export function lastMessageOf(turns: readonly Turn[]): LastMessage | null {
  for (let i = turns.length - 1; i >= 0; i--) {
    const t = turns[i]!;
    if (t.kind !== "me") continue;
    const me = t as Me;
    if (!mayCarryBrief(me)) return null;
    const allowAttached = mayCarryAttached(me);
    const rawText = typeof me.text === "string" ? me.text : "";
    const files = (me.files ?? []).filter((f) => !!f && typeof f.id === "string" && f.id !== "");
    if (!rawText.trim() && !files.length) continue;
    // Files its words list in their block (uploads and a node's files) count too, when it was sent with none of its own.
    const block = allowAttached ? readAttached(rawText) : null;
    const fileCount = files.length || (block ? block.attachments.length + block.files.length : 0);
    return { rawText, preview: previewOf(rawText, allowAttached), files, fileCount, mentions: me.mentions ?? [], ...(allowAttached ? {} : { allowAttached: false }) };
  }
  return null;
}

/** What stands between turns and is no message (`isSeam`). A kind not named here is taken for one: nothing is sent past it. */
const SEAMS: readonly Turn["kind"][] = ["divider", "handoff", "fresh"];

/**
 * The member's own message that opened `turn`, as `lastMessageOf` reads one: the one right before its first part, seams
 * aside. Null where something else opened it (another agent, a wake, the hub) or its start is not on this device: never
 * one from further back, which a turn before has answered already.
 */
export function messageThatOpened(turns: readonly Turn[], turn: Pick<Extract<Turn, { kind: "ag" }>, "head">): LastMessage | null {
  let i = turns.findIndex((t) => t.kind === "ag" && t.head === turn.head) - 1;
  while (i >= 0 && SEAMS.includes(turns[i]!.kind)) i--;
  const by = turns[i];
  return by?.kind === "me" ? lastMessageOf([by]) : null;
}

/**
 * Whether the thread, as it is when it is moved, was stopped before it finished, and what can be sent again: `null` for
 * one that cannot take a message here, is settled, waits in the queue or runs on (not being stopped), and for one whose
 * last turn ended any other way.
 */
export function interruptedMoveContext(input: MoveResumeInput): MoveResume | null {
  const { row, turns, stopping, running, queued, messageable, settled } = input;
  if (!messageable || settled || queued || (running && !stopping)) return null;
  const how = (row?.last_turn as Row | null | undefined)?.how;
  let interrupted = stopping || how === "interrupted";
  if (!interrupted && !how) {
    // An older hub's row says nothing of its last turn: the last turn that ended, as the transcript has it.
    for (let i = turns.length - 1; i >= 0; i--) {
      const t = turns[i]!;
      if (t.kind !== "ag" || t.live) continue;
      interrupted = t.how === "interrupted";
      break;
    }
  }
  return interrupted ? { lastMessage: lastMessageOf(turns) } : null;
}

/**
 * The tags a message keeps in `project` (null for Home): every model's, and in a project a role's only when the role
 * reaches there (the workspace's, or that project's) and is not built in. A tag the hub would refuse would have it
 * refuse the whole message.
 */
export function filterMentionsForProject(mentions: readonly Row[], project: string | null, roleOf: (id: string) => Row | null | undefined): Row[] {
  return mentions.filter((m) => {
    if (m.kind === "model") return true;
    // Home takes no role's tag at all, not even a workspace role's (the record's `run.rs`), nor anywhere a built-in's.
    if (m.kind !== "role" || typeof m.role !== "string" || !project) return false;
    const role = roleOf(m.role);
    if (!role || role.built_in) return false;
    const scope = (role.scope ?? null) as Row | null;
    return !!scope && (scope.kind === "workspace" || (scope.kind === "project" && scope.project === project));
  });
}

export interface ResendCommand {
  name: "thread.send" | "thread.send_attached";
  args: Record<string, Json>;
}

/** What a send answers with, as `sendResume` reads it. */
interface Sent {
  id: string;
  answer: Promise<{ ok: boolean }>;
}

/**
 * Sends what the question asked for. Refused, its copy in the device's queue (drawn as sent from the moment it goes) is
 * let go of by the command's id (`droppedHere`), so it is never taken for one handed to a turn and left as a ghost
 * bubble: whatever became of the question meanwhile. Answers whether it was taken and, if not, what was said.
 */
export async function sendResume(cmd: ResendCommand, io: { send: (name: string, args: Record<string, Json>) => Sent; droppedHere: (id: string) => void }): Promise<{ ok: boolean; reason: unknown }> {
  const sent = io.send(cmd.name, cmd.args);
  try {
    const a = await sent.answer;
    if (a.ok) return { ok: true, reason: "" };
    io.droppedHere(sent.id);
    return { ok: false, reason: (a as { reason?: unknown }).reason };
  } catch (e) {
    io.droppedHere(sent.id);
    return { ok: false, reason: e };
  }
}

/** A reference's kind as the hub resolved it (`render_with`), as `thread.send_attached` names it again. */
const WIRE_REF_KIND: Record<string, string> = { task: "item", discussion: "thread" };

/**
 * How the last message goes again into `thread`, now in `project`, with what it carried:
 * - a block `thread.send_attached` wrote: everything it says goes again the same way (`thread.send_attached`), its
 *   words with their chips as the composer's tokens, its comments, references, a View's events, uploads and a node's
 *   files, the block left for the hub to write anew. Sent as words (`thread.send`) it would come back plain
 *   (`attached: false`), and all it carried drawn as words;
 * - files of its own and no block: its words with them;
 * - else (or a block that says nothing, as an old malformed one): its words as they were (`thread.send`).
 */
export function buildResendCommand(thread: string, msg: LastMessage, project: string | null, roleOf: (id: string) => Row | null | undefined): ResendCommand {
  const tags = filterMentionsForProject(msg.mentions, project, roleOf);
  const tagged: Record<string, Json> = tags.length ? { mentions: tags as unknown as Json } : {};
  const att = msg.allowAttached !== false ? readAttached(msg.rawText) : null;
  if (att) {
    const notes = att.notes.map(({ anchor, text, voice }) => ({ anchor, text, ...(voice ? { voice: true } : {}) }));
    // Those named in place come again by their tokens in the words; the hub reads each once.
    const refs = att.refs.filter((r) => !(r as { inline?: unknown }).inline).map((r) => ({ kind: WIRE_REF_KIND[r.kind] ?? r.kind, id: r.id }));
    const attIds = [...new Set([...att.attachments.map((a) => a.id), ...msg.files.map((f) => f.id)])];
    // The hub on the line now may be one from before a notice or a View could be named: there it goes as its ID
    // (`noticeRef.ts`, `viewRef.ts`).
    const plain = withoutNoticeRefs(linksAsTokens(att.words), refs);
    const said = withoutViewRefs(plain.text, plain.refs);
    const nodeFiles = att.files.filter((f) => !f.inline).map((f) => ({ ...(f.node ? { node: f.node } : {}), path: f.path, ...(f.name ? { name: f.name } : {}) }));
    if (notes.length || att.refs.length || att.events.length || attIds.length || att.files.length) {
      return {
        name: "thread.send_attached",
        args: {
          thread,
          text: said.text,
          ...tagged,
          ...(notes.length ? { notes: notes as unknown as Json } : {}),
          ...(said.refs.length ? { refs: said.refs as unknown as Json } : {}),
          ...(att.events.length ? { events: att.events as unknown as Json } : {}),
          ...(attIds.length ? { attachments: attIds } : {}),
          ...(nodeFiles.length ? { files: nodeFiles as unknown as Json } : {}),
        },
      };
    }
    return { name: "thread.send", args: { thread, text: att.words || msg.rawText, ...tagged } };
  }
  if (msg.files.length > 0) return { name: "thread.send_attached", args: { thread, text: msg.rawText, ...tagged, attachments: msg.files.map((f) => f.id) } };
  return { name: "thread.send", args: { thread, text: msg.rawText, ...tagged } };
}
