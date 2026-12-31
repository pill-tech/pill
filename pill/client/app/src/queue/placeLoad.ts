// How full a place is, as the record counts it against its `at_once` (`running_on_place`): every thread running at it
// but a top-level assistant main thread, which never waits for a place's room nor takes any of it
// (`is_assistant_main_thread`). Pure and with no runtime imports, so the Queue, a place's page and the thread picker
// all read one count and none pulls another's code into its chunk.

import type { Row } from "@pill/sync";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const obj = (v: unknown): Row => (v && typeof v === "object" ? (v as Row) : {});

/**
 * Whether a thread row is a top-level assistant main thread, as the record says (`is_assistant_main_thread`): the
 * owner's assistant thread as the workspace names it now (`workspace.assistant_thread`), or a contact's own
 * conversation a channel opened, outside any project, with no parent, tagged for a contact who is neither the owner
 * nor blocked. Never a project's thread, a hidden hub thread, a routine's run, or a helper (even the owner's
 * assistant's own helper); an owner's assistant thread since retired is no longer named, so it counts again.
 */
export function isAssistantMainThread(t: Row, ownAssistant: string | null | undefined): boolean {
  const origin = obj(t.origin);
  const parent = t.parent ? obj(t.parent) : null;
  if (str(t.project) || (str(origin.kind) === "hub" && origin.hidden === true) || str(origin.kind) === "routine" || (parent && str(parent.as) === "helper")) return false;
  if (ownAssistant && str(t.id) === ownAssistant) return true;
  const tier = str(obj(t.assistant).contact_tier);
  return !parent && str(origin.kind) === "channel" && !!t.assistant && tier !== "owner" && tier !== "blocked";
}

/** Whether a running thread takes one of its place's slots: every one but a top-level assistant main thread. */
export const takesPlaceRoom = (t: Row, ownAssistant: string | null | undefined): boolean => !isAssistantMainThread(t, ownAssistant);

/**
 * Threads running on a place, as the hub counts its slots (`running_on_place`: `place = ? AND state = 'running'`, less
 * the exempt assistant main threads). A run in a cloud sandbox, its own or a provider's pool, is at no place, so it
 * takes no machine's room, even where there is only one machine. The Queue's Running groups and waits, a machine's row
 * and a place's page in Places, and the thread picker's room all read it.
 */
export const runningOnPlace = (running: readonly Row[], place: string, ownAssistant: string | null): number =>
  running.filter((t) => str(t.place) === place && takesPlaceRoom(t, ownAssistant)).length;

/**
 * Queue entries waiting for a place's room, as the hub says each waits (`waits_for`). Never read from the threads: one
 * in the queue keeps the `place` of its last turn (none if that ran in a cloud sandbox, or it has yet to run), whatever
 * it waits for now: this machine, a cloud sandbox or a role.
 */
export const waitingOnPlace = (entries: readonly Row[], place: string): number =>
  entries.filter((e) => str(obj(e.waits_for).kind) === "place" && str(obj(e.waits_for).place) === place).length;
