// A PDF editor's bottom sheet (a phone's signature pad, Pages on a narrow surface) pulled down by a finger, by the kit's
// own drag (`kit/sheetDrag.ts`), as every sheet of Pill's is: it follows the finger, and let go past the kit's threshold
// or flicked it goes, else it springs back. Taken only by its grab bar or its head (never a control in it, and never
// the pad a signature is drawn on), and only while it is a sheet: its grab bar shows. The kit reads touch events alone:
// a stylus the browser reports as a touch (an Apple Pencil, an Android stylus) pulls it as a finger does, while a mouse
// or a pen reported only as a pointer never does: those have Cancel and the close button.

import { NOT_DRAG, sheetDrag, type SheetEl } from "../../kit/sheetDrag";

/** What a press there is for, in a PDF sheet's head: never a pull. */
const CONTROLS = `button, a, [role="tab"], [role="radio"], ${NOT_DRAG}`;

/**
 * Whether a press at `target` is not this sheet's pull: the sheet is not a sheet now (`isSheet`), the press is off its
 * grab bar and its `head`, or it lands on a control there.
 */
export function pdfSheetIgnores(target: unknown, head: string, isSheet: boolean): boolean {
  if (!isSheet) return true;
  const el = target as Element | null;
  if (!el || typeof el.closest !== "function") return true;
  return !el.closest(`.pdfe-grab, ${head}`) || !!el.closest(CONTROLS);
}

/** Lets `sheet` be pulled closed from its `.pdfe-grab` and `head`. Returns the remover. */
export function pullToClose(sheet: HTMLElement, head: string, close: () => void): () => void {
  const isSheet = () => (sheet.querySelector(".pdfe-grab")?.getClientRects().length ?? 0) > 0;
  return sheetDrag(sheet as unknown as SheetEl, { onDismiss: close, standing: isSheet, ignore: (t) => pdfSheetIgnores(t, head, isSheet()) });
}
