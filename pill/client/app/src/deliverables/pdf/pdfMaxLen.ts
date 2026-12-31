// How much a form's text field takes, counted as the engine counts it (`CONTRACT.md`, `/MaxLen`): a mark that isn't seen
// (a direction mark, a joiner) never costs a letter its place, but in a password. The browser's own `maxlength` counts
// every UTF-16 unit, so a pasted U+200E before eight letters lost the eighth.

import type { PdfFormField } from "./pdfTypes";

/** `unseen` in the engine's `fields.rs`. */
const UNSEEN = /^(?![\t\r\n])[\p{Cc}\u061C\u200B-\u200F\u202A-\u202E\u2060-\u2069\uFE0E\uFE0F\uFEFF]$/u;

type Limited = Pick<PdfFormField, "max_len" | "password">;

const cost = (c: string, f: Limited) => (!f.password && UNSEEN.test(c) ? 0 : 1);
const count = (text: string, f: Limited) => [...text].reduce((n, c) => n + cost(c, f), 0);

/** `text` as far as its first `most` characters that count, with the marks by them. */
export function cutTo(text: string, most: number, f: Limited): string {
  let n = 0;
  let end = 0;
  for (const c of text) {
    n += cost(c, f);
    if (n > most) break;
    end += c.length;
  }
  return text.slice(0, end);
}

/** Holds what is typed or pasted in `el` to `f`'s `max_len`, as `maxlength` does: what is put in is cut, not what follows it. */
export function holdToMaxLen(el: HTMLInputElement | HTMLTextAreaElement, f: Limited): void {
  const most = f.max_len;
  if (most == null || most < 0) return;
  // Cut before it goes in, so the field's own undo still works (setting `value` empties it).
  el.addEventListener("beforeinput", (e) => {
    if (!(e instanceof InputEvent) || !e.cancelable || e.isComposing || e.data == null || (e.inputType !== "insertText" && e.inputType !== "insertFromPaste")) return;
    const kept = el.value.slice(0, el.selectionStart ?? 0) + el.value.slice(el.selectionEnd ?? 0);
    const given = e.data.replace(/\r\n?/g, "\n");
    const fits = cutTo(given, most - count(kept, f), f);
    if (fits === given) return;
    e.preventDefault();
    if (fits) document.execCommand("insertText", false, fits);
  });
  // What can't be cut before: an input method's words once they are settled, a drop, a keyboard's correction.
  const cut = (): boolean => {
    const over = count(el.value, f) > most;
    if (over) {
      const at = el.selectionEnd ?? el.value.length;
      const after = el.value.slice(at);
      const before = cutTo(el.value.slice(0, at), most - count(after, f), f);
      el.value = before + after;
      el.setSelectionRange(before.length, before.length);
    }
    return over;
  };
  // Captured: cut before the field's own `input` listener reads it.
  el.addEventListener("input", (e) => void (e instanceof InputEvent && !e.isComposing && e.inputType.startsWith("insert") && cut()), true);
  el.addEventListener("compositionend", () => void (cut() && el.dispatchEvent(new Event("input", { bubbles: true }))));
}
