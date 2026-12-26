// The long paste of a sent message open to read, whichever message's chip was pressed: one for the page, shown by the
// app's frame (`SentPasteHost`, `PasteModal.tsx`). Kept apart from the sheet, so a message's chips never bring it in.

import { createSignal, runWithOwner } from "solid-js";
import type { PasteWords } from "./sentPaste";

const [open, setOpen] = runWithOwner(null, () => createSignal<PasteWords | null>(null, { ownedWrite: true }))!;

export const sentPasteOpen = open;
export const openSentPaste = (p: PasteWords): void => void setOpen({ id: p.id, text: p.text });
export const closeSentPaste = (): void => void setOpen(null);
