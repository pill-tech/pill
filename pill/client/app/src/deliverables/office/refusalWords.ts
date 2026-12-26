// The engine's refusals and failures in the words a person reads: short, no codes, no part names, no hashes.

import type { OfficeKind, RefusalCode } from "./officeTypes";
import { isEngineUnavailable, isRefusal, isWasmCrash } from "./wasmClient";

export const REFUSAL_WORDS: Readonly<Record<RefusalCode, string>> = {
  stale_hash: "This part changed meanwhile. Try the edit again.",
  precondition_failed: "This part no longer reads as it did. Try the edit again.",
  target_not_found: "That change or comment isn't there anymore.",
  unsupported: "This part can't be edited here. It's kept as it is.",
  invalid: "That edit isn't possible here.",
  protected: "This file is protected, so it opens read-only.",
  kind_mismatch: "That edit doesn't fit this file.",
  preservation_failed: "That edit would change more than it should, so it wasn't made.",
  unreadable: "This file can't be read.",
  write_failed: "That edit couldn't be written.",
  limit_exceeded: "That edit goes past what Pill Office can open again.",
};

export const SESSION_WORDS = {
  crashed: "That edit couldn't be applied. Your other edits are kept.",
  restored: "Edits restored.",
  tooMany: "Give it a moment to finish saving before adding more edits.",
  conflict: "A newer version was saved meanwhile. Your edits are kept here until you discard them.",
  saveFailed: "Couldn't save.",
  editFailed: "That edit couldn't be applied.",
  openFailed: "This file could not be opened",
  openCrashed: "The Office engine stopped while opening this file. Try again.",
  held: "Your edits are kept, but couldn't be applied just now.",
  notKept: "Edits here aren't kept if the page reloads.",
} as const;

/**
 * Why a file itself never opens here: locked with a password, something else inside, past the engine's limits, or
 * nothing the engine can read.
 */
export type UnopenedWhy = "password" | "foreign" | "large" | "unreadable";

/** The program each kind of file is made in, and what a person calls one. */
const PROGRAM: Readonly<Record<Exclude<OfficeKind, "unknown">, { name: string; file: string }>> = {
  xlsx: { name: "Excel", file: "an Excel file" },
  docx: { name: "Word", file: "a Word file" },
  pptx: { name: "PowerPoint", file: "a PowerPoint file" },
};

/**
 * The engine's own limits (`crates/office` `PackageLimits`, `OfficeError`), by its words: it refuses a file past one
 * with the code it gives a damaged file. They bound what a file unpacks to (a crafted one would fill the page's memory),
 * never how many bytes it is. Nothing is wrong with such a file, so saving it again never helps.
 * `office-built-in.test.mjs` opens a file past each limit with the real engine, so new words there fail here.
 */
const PAST_LIMIT = [
  /^too many ZIP entries: /,
  /^entry [\s\S]* is too large: \d+ bytes uncompressed /,
  /^package is too large: /,
  /^entry [\s\S]* has a suspicious compression ratio /,
  /^XML part [\s\S]* holds more than \d+ nodes$/,
  /^an element of XML part [\s\S]* has more than \d+ attributes$/,
  /^XML part [\s\S]* nests deeper than \d+ elements$/,
];

/** What opening's failure says of the file itself; null when it says nothing of it (the engine, the network, the address). */
export function unopenedBy(e: unknown): "large" | "unreadable" | null {
  if (!isRefusal(e) || e.code !== "unreadable") return null;
  return PAST_LIMIT.some((words) => words.test(e.message)) ? "large" : "unreadable";
}

/**
 * What a file that never opens says in the editor's place: what is wrong, then the way back in. It ends at More's own
 * "Upload revised file" only where the surface offers it (`upload`: never on a card, for an older version, in Compare, or
 * for a file in Files that is no deliverable). A file past the engine's limits has no way back in and nothing wrong with
 * it: `next` is empty, and the card says its kind and size there. `kind` is what the file claims to be, `ext` the
 * extension it is saved with.
 */
export function unopenedWords(why: UnopenedWhy, kind: Exclude<OfficeKind, "unknown">, ext: string, upload: boolean): { why: string; next: string } {
  const { name, file } = PROGRAM[kind];
  const as = `.${ext || kind}`;
  const then = (step: string) => (upload ? `${step}, then upload the revised file.` : `${step}.`);
  switch (why) {
    case "password":
      return { why: "Locked with a password", next: then(`Remove the password in ${name}`) };
    case "foreign":
      return { why: `This isn't ${file}`, next: then(`Export it as ${as} from the app that made it`) };
    case "large":
      return { why: `Opens in ${name}`, next: "" };
    case "unreadable":
      return { why: "This file can't be read", next: then(`Open it in ${name} and save it as ${as}`) };
  }
}

/** Text that names the file's insides (a part, a hash, an id) and is not for people. */
const INNARDS = /[0-9a-f]{16,}|\.xml|\.rels|\/|\bpatch \d+|\b(?:rId|w14|r:id)\b/i;

/** A reason the engine gave in plain words, kept when it says something people can use ("anchors a comment"). */
function reasonOf(message: string): string | null {
  const m = /unsupported: (.+)$/i.exec(message);
  const reason = (m?.[1] ?? "").trim();
  if (!reason || reason.length > 140 || INNARDS.test(reason)) return null;
  return reason;
}

/** What to say about a failure, by what was being done: an edit (or undo), a save, or opening the file. */
export function failureWords(e: unknown, doing: "edit" | "save" | "open" = "edit"): string {
  if (isEngineUnavailable(e)) return e.message;
  if (isWasmCrash(e)) return doing === "open" ? SESSION_WORDS.openCrashed : SESSION_WORDS.crashed;
  if (isRefusal(e)) {
    const base = REFUSAL_WORDS[e.code] ?? REFUSAL_WORDS.write_failed;
    if (e.code === "unsupported") {
      const reason = reasonOf(e.message);
      if (reason) {
        const r = reason.replace(/^the (paragraph|cell|shape|slide|target|table) /i, "").replace(/\.$/, "");
        // "holds tracked changes" reads after "it"; "the deck has no notes master" stands on its own.
        return `This part can't be edited here: ${/^(holds|anchors|is|has|contains|carries|sits|belongs|spans)\b/i.test(r) ? `it ${r}` : r}.`;
      }
    }
    return base;
  }
  return doing === "save" ? SESSION_WORDS.saveFailed : doing === "open" ? SESSION_WORDS.openFailed : SESSION_WORDS.editFailed;
}
