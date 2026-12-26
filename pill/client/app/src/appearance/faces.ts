// The typefaces the Appearance choices offer, by name, each with the stack it is drawn in: the picker writes every
// choice in its own face. The stacks are `appearance.css`'s, held to it by `test/appearance-settings.test.mjs`.

import type { CodeFont, ReadingFont, UiFont } from "./types";

export interface Face<V extends string> {
  value: V;
  name: string;
  /** A `font-family`; the interface's own for `same`. */
  stack: string;
}

const INSTRUMENT = '"Instrument Sans", ui-sans-serif, system-ui, sans-serif';
const SYSTEM = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';
const INTER = '"Pill Inter", ui-sans-serif, system-ui, sans-serif';
const ATKINSON = '"Pill Atkinson Hyperlegible Next", ui-sans-serif, system-ui, sans-serif';

export const UI_FACES: ReadonlyArray<Face<UiFont>> = [
  { value: "instrument_sans", name: "Instrument Sans", stack: INSTRUMENT },
  { value: "system", name: "System", stack: SYSTEM },
  { value: "inter", name: "Inter", stack: INTER },
  { value: "atkinson", name: "Atkinson Hyperlegible Next", stack: ATKINSON },
];
export const READING_FACES: ReadonlyArray<Face<ReadingFont>> = [
  { value: "same", name: "Same as interface", stack: "var(--u-sans)" },
  ...UI_FACES,
  { value: "newsreader", name: "Newsreader", stack: '"Pill Newsreader", ui-serif, Georgia, serif' },
];
export const CODE_FACES: ReadonlyArray<Face<CodeFont>> = [
  { value: "jetbrains_mono", name: "JetBrains Mono", stack: '"JetBrains Mono", ui-monospace, monospace' },
  { value: "system_mono", name: "System Mono", stack: 'ui-monospace, "SF Mono", Menlo, "Cascadia Mono", Consolas, "Roboto Mono", monospace' },
  { value: "ibm_plex_mono", name: "IBM Plex Mono", stack: '"Pill IBM Plex Mono", ui-monospace, monospace' },
  { value: "fira_code", name: "Fira Code", stack: '"Pill Fira Code", ui-monospace, monospace' },
];

/** What a choice is shown with, under its name. */
export const SPECIMEN = { ui: "Aa Bb 0123", read: "Sphinx of black quartz, judge my vow.", code: "{ } => 0O 1lI" } as const;

/** Asks for the files of a list's faces, so each is drawn in its own as soon as it is in. Never rejects. */
export function loadFaces(faces: ReadonlyArray<Face<string>>, set: Pick<FontFaceSet, "load"> | undefined = globalThis.document?.fonts): void {
  for (const f of faces) {
    const own = /^"[^"]+"/.exec(f.stack)?.[0];
    if (own) void set?.load(`15px ${own}`).catch(() => {});
  }
}
