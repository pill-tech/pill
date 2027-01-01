// What a hub switch clears (Inbox History's filters and the record's rows read for it): a leaf with no imports, so
// `sync.ts` calls it and any module registers with it at load without an import cycle (the module-init hazard,
// wiki engineering/solid-2-ui-hazards). Called when an engine starts and when a status says another hub, a sign-out,
// or the copy gone back (`sessionWatch`): never on an ordinary reconnect to the same hub.

const forgets = new Set<(wentBack: boolean) => void>();

/**
 * Runs `fn` each time the app's hub changes. Says how to stop. `wentBack`: it is the same hub, its copy settled at an
 * older revision (a hub restored), so the rows held are its own; false for another hub, a sign-out and an engine's start.
 */
export function onHubSwitch(fn: (wentBack: boolean) => void): () => void {
  forgets.add(fn);
  return () => void forgets.delete(fn);
}

/** The hub changed: everything one hub's is forgotten. */
export function hubSwitched(wentBack = false): void {
  for (const fn of [...forgets]) {
    try {
      fn(wentBack);
    } catch {
      // One cache that cannot clear never keeps the others.
    }
  }
}
