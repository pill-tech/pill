// What a new thread is called from the moment its first message is sent, as the hub will name it (record/src/reduce/
// run.rs `title_from`, attach.rs `title_of`; proto/src/attach.rs `plain_words`): each chip by its title or its name, a
// long paste by its words, then the first line, cut at a word (`titleFrom`, the rule and its cases shared with the hub).
// Empty where the page cannot know what the hub will read (a reference whose title it never saw): it says "New thread".

import { titleFrom } from "@pill/sync";
import { codeSpans, within } from "../attach/entityIds";
import { chipLabel } from "../attach/userText";
import { baseName, tokensIn } from "./composerModel";
import { hidePastes, sentPastes } from "./sentPaste";

/** A chip the hub (or, for a vault entry, the composer) wrote as a link: `![name (id)](pill-att://id)`. */
const CHIP_LINK = /(!?)\[((?:\\.|[^\]\\\n])*)\]\(pill-(ref|att|file|vault):\/\/[^)\n]*\)/g;

const oneLine = (s: string) => s.replace(/\s+/g, " ").trim();

/**
 * A message's words as the hub reads them for a name; null where a chip's title is not known here. A token in code is the
 * writer's own text, and so is one in a long paste, as the hub reads both (`inline_chips`).
 */
export function plainWords(text: string, title: (id: string) => string): string | null {
  const hidden = hidePastes(text);
  const code = codeSpans(hidden);
  let out = "";
  let at = 0;
  // The pastes' marks off, their words in place, and the tokens read, in one pass in the order they stand.
  const pastes = sentPastes(text).map((p) => ({ start: p.start, end: p.end, words: p.text }));
  const chips: { start: number; end: number; words: string }[] = [];
  for (const tok of tokensIn(hidden)) {
    if (within(code, tok.start) || tok.t === "paste") continue;
    const words = tok.t === "ref" ? oneLine(title(tok.id)) : tok.t === "att" ? oneLine(tok.name) : tok.t === "file" ? oneLine(baseName(tok.path)) : tok.label;
    if (!words) return null;
    chips.push({ start: tok.start, end: tok.end, words });
  }
  for (const part of [...pastes, ...chips].sort((a, b) => a.start - b.start)) {
    out += text.slice(at, part.start) + part.words;
    at = part.end;
  }
  out += text.slice(at);
  // A `!` typed right before a vault chip is the sentence's own: only a picture's link takes it.
  return out.replace(CHIP_LINK, (_, bang: string, label: string, scheme: "ref" | "att" | "file" | "vault") => (scheme === "vault" ? bang : "") + chipLabel(label, scheme));
}

/** A first message as it is sent: its words, and how much it carries beside them. */
export interface FirstMessage {
  text: string;
  refs?: readonly { title: string }[];
  notes?: number;
  files?: number;
}

/** What a thread is called by its first message; "" when it is not known here. In English as the hub writes it. */
export function firstTitle(m: FirstMessage, title: (id: string) => string): string {
  if (m.text.trim()) {
    const words = plainWords(m.text, title);
    return words === null ? "" : titleFrom(words);
  }
  // With no words: what it is about (`title_of`).
  if (m.refs?.length) return m.refs[0]!.title ? `About ${m.refs[0]!.title}` : "";
  if (m.notes) return m.notes === 1 ? "A comment" : `${m.notes} comments`;
  if (m.files) return m.files === 1 ? "A file" : `${m.files} files`;
  return "";
}
