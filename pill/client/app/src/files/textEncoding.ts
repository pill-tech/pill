// The encoding of a text file's bytes, by its byte-order mark: one rule for a file read whole
// (`deliverables/adapters/textEdit.ts` `decodeText`) and one read a window at a time (`stream.ts` `wordsOf`).

export type TextEncoding = "utf-8" | "utf-16le" | "utf-16be";

/** The text encoding a byte-order mark names: UTF-16 (little or big end), else UTF-8. */
export function encodingOf(head: Uint8Array): TextEncoding {
  if (head[0] === 0xff && head[1] === 0xfe) return "utf-16le";
  if (head[0] === 0xfe && head[1] === 0xff) return "utf-16be";
  return "utf-8";
}
