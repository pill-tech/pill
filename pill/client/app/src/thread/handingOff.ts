// A thread's handoff to another model or harness on its way to the hub (`thread.handoff`): what is sent to the thread
// meanwhile waits for the hub's word on it, so words written for the harness just picked never run in the one the
// thread was on. Kept by thread, not by composer: the member may leave the thread and come back before the answer.

/** Each thread's latest handoff not answered yet: why it did not happen, or null once it did. Never rejects. */
const waiting = new Map<string, Promise<string | null>>();

/** The thread's handoff is on its way: `answer` says why it did not happen, or null once the thread moved. */
export function handOff(thread: string, answer: Promise<string | null>): void {
  waiting.set(thread, answer);
  void answer.then(() => {
    if (waiting.get(thread) === answer) waiting.delete(thread);
  });
}

/** Whether a handoff of the thread is not answered yet. */
export const handingOff = (thread: string): boolean => waiting.has(thread);

/** The thread's handoff answered, the latest one where another was picked meanwhile: null once it moved, else why not. */
export async function handedOff(thread: string): Promise<string | null> {
  let why: string | null = null;
  for (let on = waiting.get(thread); on; on = waiting.get(thread)) {
    why = await on;
    if (waiting.get(thread) === on) break;
  }
  return why;
}

/** The thread's handoff as it is on its way now, for what is sent behind it: taken as Send is pressed, since a refused one
 *  is no longer on its way by the time the message could go. None on its way: null. */
export const onceHandedOff = (thread: string): Promise<string | null> | null => (handingOff(thread) ? handedOff(thread) : null);
