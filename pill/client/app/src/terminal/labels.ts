// A terminal's words, as tokens: its machine, the program it runs, the folder it is in. Drawn
// side by side, the machine set off by a gap and the rest by a dot (`terminal.css`); said in one line with commas
// (`MacBook Pro, zsh, work`).
// Pure, with no imports, so a test reads it alone.

import type { TerminalSessionInfo } from "@pill/sync";

/** The last part of a folder: `~` for a home (`/home/me`, `/Users/me`, `/root`), `/` for the root. */
export function placeOf(cwd: string): string {
  const c = cwd.replace(/[\\/]+$/, "");
  if (!c) return "/";
  if (/^(\/Users|\/home)\/[^/]+$/.test(c) || c === "/root" || c === "~" || /^[A-Za-z]:\\Users\\[^\\]+$/.test(c)) return "~";
  const parts = c.split(/[\\/]/);
  return parts[parts.length - 1] || "/";
}

/** The program a terminal runs now: its foreground program, else its shell's name. */
export function programOf(t: Pick<TerminalSessionInfo, "program" | "shell">): string {
  const p = (t.program ?? "").trim();
  if (p) return p.replace(/^-/, "").split(/[\\/]/).pop() || p;
  return (t.shell ?? "").split(/[\\/]/).pop()?.replace(/\.exe$/i, "") || "shell";
}

/** A tab's words, as tokens (never a sentence): `["MacBook Pro", "zsh", "work"]`. */
export function wordsOf(t: Pick<TerminalSessionInfo, "program" | "shell" | "cwd">, machine: string): string[] {
  return [machine, programOf(t), placeOf(t.cwd ?? "")].filter(Boolean);
}

/** The same in one line, for a name, a title or a question: `MacBook Pro, zsh, work`. */
export function labelOf(t: Pick<TerminalSessionInfo, "program" | "shell" | "cwd">, machine: string): string {
  return wordsOf(t, machine).join(", ");
}
