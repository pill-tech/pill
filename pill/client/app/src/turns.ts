// The sprite's marks that point somewhere: right to left they point the other way (design/rtl-chevrons.css).

/** Turned everywhere but under a deliverable, whose own sheets turn these. */
const TURNS: ReadonlySet<string> = new Set(["i-chev", "i-back", "i-forward"]);

/**
 * The rest that lie along the line of reading (assets/brand/icon-system/README.md, "Right to left"): turned everywhere.
 * The two arrows are a pair (Previous and Next): both here, or right to left both would point one way in a deliverable.
 * A numbered list never turns: its digits would be read backwards.
 */
const TURNS_ALL: ReadonlySet<string> = new Set([
  "i-go", "i-arrow-l", "i-open", "i-open-app", "i-out", "i-from", "i-fork", "i-pass", "i-reply", "i-undo", "i-redo", "i-sidebar",
  "i-beside", "i-menu", "i-words", "i-wrap", "i-bullets", "i-outline", "i-indent-less", "i-indent-more", "i-bubble",
]);

/** `data-turns` for the `<svg>` that draws the symbol `id`: said by the mark itself, so no rule asks it of every icon. */
export const turns = (id: string): "" | "all" | undefined => (TURNS.has(id) ? "" : TURNS_ALL.has(id) ? "all" : undefined);
