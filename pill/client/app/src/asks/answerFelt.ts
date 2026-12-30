// One part's answer sent in an `ask.answer` of its own, felt under the finger as AskCard's are (`answerStart`):
// `success` in the very call that sends it (as the press goes out, never after the hub's round trip), and a `warning`
// once it ends if the hub refused it, the line rejected it, or it never went at all. Used by the parts that answer by
// themselves, outside the ask's own bar: a pre-flight approval, an outward draft and a secret lease (`answerOnce`),
// Not now on computer use and on a connection, Deny on a spend, and a secret's value.

import type { Row } from "@pill/sync";
import { send } from "../sync";
import { hapticNotify } from "../platform/haptics";
import { answering } from "./askRow";
import { refusalWords } from "./refusalWords";

/** The hub's answer to one `ask.answer`. */
export type Answered = Awaited<ReturnType<typeof send>["answer"]>;

/**
 * Sends `value` for one part with `rev` (`expectRev`), felt as it goes: resolves to the hub's answer, or rejects as the
 * send did (a throw before anything went, too). Never throws synchronously.
 */
export function answerFelt(ask: string, part: string, value: Row | Record<string, unknown>, rev: { expect_rev?: number }): Promise<Answered> {
  let going: Promise<Answered>;
  try {
    going = answering([ask], send("ask.answer", { ask, part, value, through: "web", ...rev })).answer;
  } catch (e) {
    hapticNotify("warning");
    return Promise.reject(e);
  }
  hapticNotify("success");
  return going.then(
    (a) => {
      if (!a.ok) hapticNotify("warning");
      return a;
    },
    (e: unknown) => {
      hapticNotify("warning");
      throw e;
    },
  );
}

/** How an answer sent here ends, for the ask's screen (`OwnSent`): null once the hub took it, else why not, in plain words. */
export const whyNot = (going: Promise<Answered>): Promise<string | null> =>
  going.then(
    (a) => (a.ok ? null : refusalWords(a.reason)),
    (e: unknown) => refusalWords(e instanceof Error ? e.message : "connection"),
  );
