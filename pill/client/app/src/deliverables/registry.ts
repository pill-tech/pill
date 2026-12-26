// Which adapter draws a deliverable. The Office adapter is registered here; DL-2B2's adapters plug in with one call
// (`registerDeliverableAdapters(...adapters)`), and a type nobody handles gets the fallback card: its name, kind and
// size, and a download.

import { lazy } from "solid-js";
import type { DeliverableAdapter, DeliverableCapabilities } from "./adapterContract";
import { officeAdapter } from "./office/officeAdapter";
import { bareMime, extensionOf } from "./office/officeFormats";

export { extensionOf };

/**
 * The extension `resolveDeliverableAdapter` matches on (`#10801` minor 7): a file name's (`Q3 model.xlsx` → `xlsx`),
 * "" for any name with no extension (`README`, `Plan`, `NOTES`, `pdf`), or a bare extension written with its dot
 * (`.xlsx`). A dot-less word is always a name: the surface always passes the file's name.
 */
export function bareExtension(nameOrExt: string): string {
  const t = nameOrExt.trim();
  if (/^\.[A-Za-z0-9]{1,10}$/.test(t)) return t.slice(1).toLowerCase();
  return extensionOf(t);
}

const NO_CAPABILITIES: DeliverableCapabilities = { view: true, annotate: true, edit: false, search: false, outline: false, compare: false, selectors: ["whole"] };

/** Draws any file: a card with what it is and a download. Never handles anything itself; it is what is left. */
export const fallbackAdapter: DeliverableAdapter = {
  id: "fallback",
  // The contract has no "other" kind; the card is plain markup, and nothing dispatches on a fallback's kind.
  kind: "html",
  canHandle: () => false,
  capabilities: () => NO_CAPABILITIES,
  Component: lazy(() => import("./FallbackCard")),
};

/** Newest registration first, so a later adapter for the same type wins. */
let adapters: DeliverableAdapter[] = [];

/**
 * Registers adapters (an id already registered is replaced). Returns a function that removes exactly these again,
 * for tests and hot reload.
 */
export function registerDeliverableAdapters(...list: DeliverableAdapter[]): () => void {
  for (const a of list) {
    if (!a || typeof a.id !== "string" || a.id === "" || typeof a.canHandle !== "function" || typeof a.Component !== "function") {
      throw new Error("an adapter needs an id, canHandle and a Component");
    }
    if (a.id === fallbackAdapter.id) throw new Error(`"${a.id}" is the fallback's id`);
  }
  const ids = new Set(list.map((a) => a.id));
  adapters = [...[...list].reverse(), ...adapters.filter((a) => !ids.has(a.id))];
  return () => {
    adapters = adapters.filter((a) => !list.includes(a));
  };
}

export function listDeliverableAdapters(): readonly DeliverableAdapter[] {
  return adapters;
}

/**
 * The adapter for a file: the newest registered one whose `canHandle(mime, ext)` holds, else the fallback. `nameOrExt`
 * is a file name (`Q3 model.xlsx`) or a bare extension with its dot (`.xlsx`). An adapter that throws is skipped.
 */
export function resolveDeliverableAdapter(mime: string, nameOrExt = ""): DeliverableAdapter {
  const ext = bareExtension(nameOrExt);
  const m = bareMime(mime);
  for (const a of adapters) {
    try {
      if (a.canHandle(m, ext)) return a;
    } catch {
      // a broken adapter never takes a file from the ones after it
    }
  }
  return fallbackAdapter;
}

registerDeliverableAdapters(officeAdapter);
