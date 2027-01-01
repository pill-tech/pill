// The names of the shared Deliverable Surface's two boxes, as `sharedSurface.tsx` draws them and `sharedSurface.css` lays
// them out: for what looks for one in the page (the focus beside a thread, a file carried between two places). A module of
// its own, so those read a name without importing the surface that wears it.

/** The surface's own box, moved between its hosts. */
export const SHARED_BOX = "dlv-shared";
/** A host's empty slot, which the box is moved into. */
export const HOST_SLOT = "dlv-host-slot";
