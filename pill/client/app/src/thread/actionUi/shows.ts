// Whether a drawer shows words as it opens, for Find in a run (Thread.tsx `RunStep`): what is behind Raw or past a list's
// first rows is not on the page to be found. Read from the presentation, so nothing has to be drawn to know.

import { isEntityId } from "../../attach/entityIds";
import { outputClip } from "../blocks";
import type { ActionPresentation, Section } from "./types";

/** How much of each shape is drawn before its "Show all" (`kit/sections.tsx`). */
const first = <T,>(rows: readonly T[], most: number): readonly T[] => (rows.length > most + 2 ? rows.slice(0, most) : rows);
const lines = (text: string, most: number, tail = false): string => outputClip(text, tail, most).text;

function sectionWords(s: Section): string[] {
  switch (s.kind) {
    case "records":
      return first(s.rows, 8).flatMap((r) => [r.id, r.title, r.state, r.code ?? ""]);
    case "results":
      return first(s.rows, 5).flatMap((r) => [r.title, r.host]);
    case "matches":
      return first(s.files, 5).flatMap((f) => [f.path, ...f.lines.map((l) => l.text)]);
    case "table":
      return first(s.rows, 8).flatMap((r) => r.filter((_, i) => !s.cols[i]!.flag && !s.cols[i]!.time));
    case "facts":
      return s.rows.flatMap((f) => [f.k ?? "", f.v]);
    case "console":
      return [lines(s.command, 6), lines(s.output.trimEnd(), 12, true)];
    case "mail":
      return [s.subject, lines(s.body, 14)];
    case "bubble":
      return [s.body];
    case "words":
      return [lines(s.body, 14)];
    case "text":
      return [lines(s.text, 12)];
    case "files":
      return first(s.rows, 8).map((r) => r.path);
    case "card":
      return [s.title, s.state];
    // A change is drawn in a tree of its own, which Find does not read: its file's name, over it, is.
    case "diff":
      return s.head ? [s.path, s.head.note ?? ""] : [];
  }
}

export function shows(view: ActionPresentation, reason: string, failed: boolean, query: string): boolean {
  const said = [
    // An id is drawn as the name of what it is of: only Raw has it to be found.
    ...[view.subject?.own ? "" : (view.subject?.text ?? "")].filter((t) => !isEntityId(t)),
    view.person?.name ?? "",
    view.person?.address ?? "",
    ...view.facts.filter((f) => !isEntityId(f.v)).flatMap((f) => [f.k ?? "", f.v]),
    ...(failed ? [reason] : (view.tally ?? [])),
    ...view.sections.filter((s) => !failed || s.kind === "console").flatMap(sectionWords),
  ];
  const q = query.trim().toLowerCase();
  return !!q && said.some((w) => w.toLowerCase().includes(q));
}
