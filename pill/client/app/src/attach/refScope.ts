// What the reference picker offers a thread, close to what the hub lets it carry (`reduce/attach.rs`), which still
// decides: the picker reads only the rows this device has, so a rare pick may yet be refused (a helper of the owner's
// assistant outside projects, a thread straddling two compartments, a task one of the assistant's conversations owes).
// One of the assistant's conversations is offered to a Home thread (the owner's call: attaching it lets that thread read
// it), named by whose it is: never to a project's thread, a routine's run or a contact's conversation, nor on an ask's
// note, which grants no reading (`resolve_noted`), but to the owner's own assistant, which reads them. Across a sealed
// compartment, nothing: a thread in one is offered that compartment's work alone, and an open thread none of any
// sealed one.

import type { Row } from "@pill/sync";
import { isAssistantThread } from "./format";

const s = (v: unknown): string => (typeof v === "string" ? v : "");

/** How far up its parents a thread's sealed work is looked for, as the hub does (`PARENTS_MOST`). */
const PARENTS_MOST = 16;

export interface RefScopeRows {
  projects: readonly Row[];
  compartments: readonly Row[];
  /** Every thread the picker read, to follow a helper up to the work it came from. */
  threads?: readonly Row[];
  /** The owner's assistant thread (`workspace.assistant_thread`). */
  ownAssistant?: string | null;
}

export interface RefScope {
  /** The thread written to is a project's (a discussion, or a new one started in a project). */
  inProject: boolean;
  thread: (t: Row) => boolean;
  project: (p: Row) => boolean;
  outcome: (o: Row) => boolean;
  item: (i: Row) => boolean;
  /** Where a thread is, under its title: one of the assistant's by whose it is, else its project's name, else Home. */
  where: (t: Row, projectName: ReadonlyMap<string, string>) => string;
}

/** The owner's own: his assistant thread, one following the Assistant's model, one tagged his. */
const ownerTierOf = (t: Row, own: string | null): boolean =>
  s(t.id) === own || s((t.assistant as Row | null | undefined)?.contact_tier) === "owner" || (t.follows_assistant !== undefined && t.follows_assistant !== null && !t.assistant);

/**
 * Whether the hub refuses thread `t` on the note of an ask `asker` raised (none: no thread did) as one of the
 * assistant's conversations: always, but where the asker is the owner's own assistant.
 */
export function heldFromNote(t: Row | null | undefined, asker: Row | null | undefined, own: string | null, id?: string): boolean {
  return isAssistantThread(t, own, id) && !(asker && ownerTierOf(asker, own));
}

/**
 * What a thread may be handed: `project` where a new thread is started (or the thread's own), `threadRow` the thread
 * written to, when there is one. `note`: on the note of an ask it raised, which lets it read nothing new.
 */
export function refScope(target: { project?: string | null; threadRow?: Row | null; note?: boolean }, rows: RefScopeRows): RefScope {
  const sealed = new Set(rows.compartments.filter((c) => c.sealed === true).map((c) => s(c.id)));
  const compartmentOf = new Map(rows.projects.map((p) => [s(p.id), s(p.compartment)]));
  const threads = new Map((rows.threads ?? []).map((t) => [s(t.id), t]));
  const own = rows.ownAssistant ?? null;
  const sealedOfProject = (project: string | null): string | null => {
    const c = project ? compartmentOf.get(project) : "";
    return c && sealed.has(c) ? c : null;
  };
  // A thread's sealed compartment: its own project's, else its nearest parent's that has one.
  const sealedOfThread = (t: Row | null | undefined): string | null => {
    let at: Row | null | undefined = t;
    for (let n = 0; at && n <= PARENTS_MOST; n++) {
      const c = sealedOfProject(s(at.project) || null);
      if (c) return c;
      at = threads.get(s((at.parent as Row | null | undefined)?.thread));
    }
    return null;
  };
  const targetProject = target.project || s(target.threadRow?.project) || null;
  const ownerTier = (t: Row): boolean => ownerTierOf(t, own);
  // A receiver the hub never lets carry one of the assistant's conversations: a routine's run, a contact's conversation.
  const receiver = target.threadRow ?? null;
  const noAssistant =
    (!!target.note && !(receiver && ownerTier(receiver))) ||
    (!!receiver && (s((receiver.origin as Row | null | undefined)?.kind) === "routine" || (isAssistantThread(receiver, own) && !ownerTier(receiver))));
  const targetSealed = target.threadRow ? sealedOfThread(target.threadRow) : sealedOfProject(targetProject);
  const fits = (c: string | null) => (targetSealed ? c === targetSealed : c === null);
  const inProject = !!targetProject;
  return {
    inProject,
    thread: (t) => ((!inProject && !noAssistant) || !isAssistantThread(t, own)) && fits(sealedOfThread(t)),
    project: (p) => fits(sealedOfProject(s(p.id))),
    outcome: (o) => fits(sealedOfProject(s(o.project) || null)),
    item: (i) => fits(sealedOfProject(s(i.project) || null)),
    where: (t, projectName) => {
      if (isAssistantThread(t, own)) return ownerTier(t) ? "Assistant" : s((t.assistant as Row | null | undefined)?.contact_name) || "Assistant";
      return projectName.get(s(t.project)) ?? "Home";
    },
  };
}
