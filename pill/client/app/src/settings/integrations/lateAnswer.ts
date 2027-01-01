// What a confirm that disconnects or removes does with an answer that comes late: Cancel pressed while it ran, or the
// page left. A refusal then is said in a toast, and once more by the confirm when it is next opened; and what is done
// takes nobody anywhere once they have gone elsewhere. Read by Your Browser's Disconnect (BrowserDetail.tsx), every
// other integration's (Detail.tsx) and a profile's Remove (Profile.tsx).

import { createRoot, onCleanup } from "solid-js";
import { dismissToast, onAddressChange, toast } from "../../kit";
import { noteAfter } from "../../i18n/join";
import { plainWords } from "../../shell/refusals";
import { asSentence } from "./sentence";

/** Longer than a word's: where the page was left, nothing else says it. */
export const REFUSED_MS = 10_000;

/**
 * Why a confirm's press was refused, as every confirm here says it: a sentence, closed as the ones it stands beside
 * are, whether the whole of it was refused or a part. `fallback`: said where the hub gave nothing plain.
 */
export const whySays = (reason: unknown, fallback: string): string => asSentence(plainWords(reason, fallback) || fallback);

/** A late refusal as a toast: how things stand, then the rest (what was left behind, why), each a sentence. */
export interface Refused {
  text: string;
  subtitle?: string;
  heard: string;
}
export function refusedToast(text: string, ...more: string[]): Refused {
  const subtitle = more.map(asSentence).filter(Boolean).join(" ");
  return { text, ...(subtitle ? { subtitle } : {}), heard: [text, subtitle].filter(Boolean).join(" ") };
}

/**
 * What is done, as its toast. `left`: the sign-in it left behind, if any, under it. Nothing else says that again, so it is
 * read whole (its machine comes last) and stays up as long as a refusal.
 */
export function doneToast(text: string, left: string): Refused & { duration?: number; data?: Record<string, string> } {
  const subtitle = left.trim();
  return subtitle ? { text, subtitle, heard: noteAfter(text, subtitle), duration: REFUSED_MS, data: { full: "1" } } : { text, heard: text };
}

/** The toast an integration's or a profile's refusal goes up under, by the row's own id: one page's is known to another's. */
export const refusedId = (of: string): string => `refused:${of}`;

/** One confirm's late answers. `id`: its toast's; `open`: whether it is open. Called where the confirm is made. */
export function lateAnswer(o: { id: () => string; open: () => boolean }) {
  /** A refusal that came with the confirm closed, kept until it is opened once: what that press was over, by id. */
  let unseen: ReadonlySet<string> | null = null;
  /** Its toast's id as it was pressed: by the answer the row may be gone, or the page another's. */
  let id = "";
  let left = false;
  onCleanup(() => (left = true));
  return {
    /**
     * As it is pressed. Answers, once, whether the member is still where they pressed it. Read from the app's place,
     * never from the page's own cleanup: what was disconnected takes its part of the page with it before the answer comes.
     */
    pressed(): () => boolean {
      id = o.id();
      let moved = false;
      const stop = createRoot((dispose) => {
        onAddressChange(() => (moved = true));
        return dispose;
      });
      return () => {
        stop();
        return !moved;
      };
    },
    /**
     * Refused: said in a toast where the confirm is closed, else by the confirm alone. `over`: what it was over, by id.
     * Answers whether the toast went up.
     */
    refused(over: readonly string[], said: Refused): boolean {
      if (!left && o.open()) return false;
      unseen = new Set(over);
      toast({ id, ...said, tone: "fault", duration: REFUSED_MS, data: { full: "1" } });
      return true;
    },
    /**
     * As it is opened, over `now`: whether it still has a refusal to say. Its toast gives way only then: one from before
     * the page was left stays, as nothing here says it again.
     */
    opened(now: readonly string[]): boolean {
      const was = unseen;
      unseen = null;
      if (!was || !now.every((id) => was.has(id))) return false;
      dismissToast(id);
      return true;
    },
    /**
     * Done: an earlier refusal's toast goes, as it no longer holds. `also`: others' that went with it, by toast id. Your
     * Browser's may be all that says what sign-in was left behind, so its own words carry that over (`doneSays`).
     */
    done(...also: string[]): void {
      unseen = null;
      for (const x of [id, ...also]) dismissToast(x);
    },
  };
}
