// The words an ask once went into a message with ("Discuss", now gone): a thread it started still holds them, and draws the
// ask itself in their place (`Thread.tsx`). They read, on a paragraph of their own after the member's words,
// `About the ask “<title>” (<id>):` and then its questions and their options.

import { splitAttached } from "../attach/format";
import { hidePastes } from "../thread/sentPaste";

/**
 * Strips the appended ask's words from a user message when the thread renders the ask natively. What the hub lists
 * after the whole message (`splitAttached`: the comments, references and files it carried, and the preview drawn before
 * the hub's copy comes, `previewAttached`) is no part of the ask: it stays, after a blank line, so its chips are drawn.
 */
export function stripAskContext(text: string, askId: string): string {
  const { text: words, block } = splitAttached(text);
  const cut = cutAskContext(words, askId);
  if (cut === null) return text;
  return [cut, block].filter(Boolean).join("\n\n");
}

/** The words before the ask's, or `null` when they carry none. One in a long paste is the paste's own words. */
function cutAskContext(full: string, askId: string): string | null {
  const text = full.includes(askId) ? hidePastes(full) : full;
  // The block begins "About the ask “<title>” (<id>):" on a line of its own; the title may itself run over lines,
  // so the start is the last "About the ask " line before the id, not the line the id is on.
  const needle = `(${askId}):`;
  const idx = text.lastIndexOf(needle);
  if (idx < 0) return null;
  const head = "About the ask “";
  let start = text.lastIndexOf(head, idx);
  while (start > 0 && text[start - 1] !== "\n") start = text.lastIndexOf(head, start - 1);
  if (start < 0) return null;
  return full.slice(0, start).trimEnd();
}
