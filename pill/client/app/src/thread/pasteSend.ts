// How a message's long pastes go to the hub this screen is on: each marked, so the message draws its chip again
// (`sentPaste.ts`), only where the hub says it reads the marks (`feat:sent_paste_chips`). An app may be newer than its hub
// (a phone's comes with its own): a hub from before them would show the marks in a thread's title and last line, so there
// each paste goes as its words alone. Reading a paste asks nothing of the hub: a message marked once is always drawn so.

import { hasFeature } from "../features";
import { expandInlinePastes, pasteId, sendInlinePastes } from "./smartPaste";
import type { SmartPaste } from "./smartPaste";
import { remarkPastes } from "./sentPaste";

/** The words a message goes with, each paste in place of its chip, and the pastes it carried. */
export const pastesToSend = (text: string, pastes: readonly SmartPaste[]): { text: string; used: SmartPaste[] } =>
  hasFeature("sent_paste_chips") ? sendInlinePastes(text, pastes) : expandInlinePastes(text, pastes);

/** The words an edit of a sent message goes with: each paste it left as it was, marked again (`remarkPastes`). */
export const editToSend = (edited: string, sent: string): string => (hasFeature("sent_paste_chips") ? remarkPastes(edited, sent, pasteId) : edited);
