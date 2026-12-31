// Which letter a shortcut's key press is, on any keyboard layout: ⌘Z (kit/Toast.tsx, focusBack.ts), ⌘K and ⌘⇧H / ⌘⇧I /
// ⌘⇧F (shortcuts.ts), ⌘N (newShortcut.ts). Pure.

/** The parts of a key press read here (a `KeyboardEvent` is one). */
export interface LetterKey {
  key: string;
  code?: string;
  shiftKey?: boolean;
}

/** A letter of the Latin script, accented ones included (bépo's "à"). */
const LATIN = /^\p{Script=Latin}$/u;
/** Turkish's dotless i: what a Mac's Turkish Q types for ⌘⇧ and the key marked I. */
const DOTLESS_I = "ı";
/** One mark of punctuation, a symbol or a digit. */
const SIGN = /^[\p{P}\p{S}\p{N}]$/u;

/**
 * Whether a press is `letter` (a–z): by the character it types, wherever the layout has it. By the key's place only for
 * another script's letter or vowel sign (Cyrillic, Greek, Thai), Turkish's "ı", or a key with no character of its own
 * ("Dead", "Unidentified"). So QWERTZ's Y, Dvorak's ";" and bépo's "à", all on QWERTY's Z key, are not Z.
 *
 * A sign typed without Shift is taken for a Latin layout's. A few other scripts' layouts have one on a letter's key too
 * (Sinhala's "'" and Syriac's "]" on Z), and there that chord goes unheard. With Shift a sign is read by its place all
 * the same: another script's layout has signs over its letters (Arabic's "[" on the F key).
 */
export function letterIs(e: LetterKey, letter: string): boolean {
  const key = typeof e.key === "string" ? e.key : "";
  if (/^[a-z]$/i.test(key)) return key.toLowerCase() === letter;
  if ((LATIN.test(key) && key !== DOTLESS_I) || (!e.shiftKey && SIGN.test(key))) return false;
  return e.code === `Key${letter.toUpperCase()}`;
}
