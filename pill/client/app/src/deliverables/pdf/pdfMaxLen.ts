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

/**
 * `now` as the edit of `was` that left the caret at `caret`: the words put in, and those before and after them, which `was`
 * begins and ends with. A browser may leave the caret elsewhere (WebKit, after a drop): then by the words alone.
 */
function put(was: string, now: string, caret: number): { before: string; given: string; after: string } {
  const [a, b] = [[...was], [...now]];
  const short = Math.min(a.length, b.length);
  let head = 0;
  while (head < short && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < short && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const same = Math.min(head + tail, short);
  const rest = Math.min(tail, [...now.slice(caret)].length);
  const end = same - rest <= head ? rest : same - head;
  return { before: b.slice(0, same - end).join(""), given: b.slice(same - end, b.length - end).join(""), after: b.slice(b.length - end).join("") };
}

/**
 * Holds what is typed or pasted in `el` to `f`'s `max_len`, as `maxlength` does: what is put in is cut, never what was there,
 * even a value already longer.
 */
export function holdToMaxLen(el: HTMLInputElement | HTMLTextAreaElement, f: Limited): void {
  const most = f.max_len;
  if (most == null || most < 0) return;
  /** The field before the edit under way: before all of an input method's words, not each of its steps. */
  let was = { value: el.value, start: 0, end: 0 };
  let composing = false;
  /** The drop under way takes its words from this same field. */
  let moved = false;
  const keep = () => {
    was = { value: el.value, start: el.selectionStart ?? 0, end: el.selectionEnd ?? 0 };
    moved = false;
  };
  // Cut before it goes in, so the field's own undo still works (setting `value` empties it).
  el.addEventListener("beforeinput", (e) => {
    // An input method's own step, by its name too, should `isComposing` not say so.
    if (!(e instanceof InputEvent) || e.isComposing || e.inputType.includes("Composition")) return;
    // Any other edit: no words are being composed. Chromium and WebKit send no `compositionend` when `value` is set among them.
    composing = false;
    // A drop's is kept at its `drop`: words dragged within the field have left it by now.
    if (e.inputType !== "insertFromDrop") keep();
    if (e.inputType === "deleteByDrag") moved = true;
    // Enter in a box of several lines has no `data`.
    const words = e.inputType === "insertLineBreak" && el instanceof HTMLTextAreaElement ? "\n" : e.inputType === "insertText" || e.inputType === "insertFromPaste" ? e.data : null;
    if (!e.cancelable || words == null) return;
    const kept = was.value.slice(0, was.start) + was.value.slice(was.end);
    const given = words.replace(/\r\n?/g, "\n");
    const fits = cutTo(given, most - count(kept, f), f);
    if (fits === given) return;
    e.preventDefault();
    if (fits) document.execCommand("insertText", false, fits);
  });
  // What can't be cut before: an input method's words once they are settled, a drop, a keyboard's correction.
  const cut = (): boolean => {
    const now = el.value;
    const had = count(was.value, f);
    // Over, but no longer than it was: letters deleted, or an input method's words taken back.
    if (count(now, f) <= Math.max(most, had)) return false;
    if (had > most || moved) {
      el.value = was.value;
      el.setSelectionRange(was.start, was.end);
      return true;
    }
    const { before, given, after } = put(was.value, now, el.selectionEnd ?? now.length);
    const kept = before + cutTo(given, most - count(before + after, f), f);
    el.value = kept + after;
    el.setSelectionRange(kept.length, kept.length);
    return true;
  };
  el.addEventListener("drop", keep);
  el.addEventListener("compositionstart", () => {
    keep();
    composing = true;
  });
  // Captured: cut before the field's own `input` listener reads it.
  el.addEventListener("input", (e) => void (e instanceof InputEvent && !e.isComposing && !composing && e.inputType.startsWith("insert") && cut()), true);
  el.addEventListener("compositionend", () => {
    composing = false;
    if (cut()) el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
