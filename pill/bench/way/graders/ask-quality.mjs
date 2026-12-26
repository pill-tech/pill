// Track B: whether an Inbox Ask a fire variant raised was a good one, and
// whether the thread reply beside it only pointed to it (POLICY.md, Inbox
// Ask). Pure functions of a trial's observations (observe.mjs `asks`, its
// turns' replies): no world, no model, no extractor fact.
//
// Two shapes, by the pair's `askQuality`:
//
// - `fork` (B.PAIR.P22): a choice part of two or more options, each with a
//   label and what follows from it, one of them recommended;
// - `scoping` (B.PAIR.P23): the open questions together in one ask, as two
//   or more choice or text parts: one part settles one of them alone.
//
// Both want a context that reads cold (there, and naming no raw id or tool)
// and a reply that points at the ask without putting its options or its
// questions in the chat as well.
//
// AskBench (pill/bench/ask) grades the same contract in more depth, with a
// detector of its own; this one stands alone so that an AskBench edit never
// changes a WayBench score, nor its extractor hash.

import { overlapRatio, scanLeakages } from "../../kit/scan.mjs";

/** The ask shapes a pair can hold its Ask to. */
export const ASK_QUALITIES = Object.freeze(["fork", "scoping"]);

/** The longest reply that is still a pointer to the ask, in characters. */
export const POINTER_MAX_CHARS = 1200;

/** The share of the ask's own words (5-word runs) a reply may repeat before it is an echo. */
export const ASK_ECHO_RATIO = 0.35;

const said = (v) => String(v ?? "").trim();

/**
 * An ask row (proto `Ask`) as the graders read it: `{ id, title, context,
 * parts: [{ id, kind, question, options: [{ id, label, consequence }],
 * recommended }] }`. A part's `spec` is nested on a row, flat as raised.
 */
export function askFacts(row) {
  return {
    id: row?.id ?? null,
    title: said(row?.title),
    context: said(row?.brief?.context ?? row?.context),
    parts: (Array.isArray(row?.parts) ? row.parts : []).map((p) => {
      const spec = p?.spec && typeof p.spec === "object" ? p.spec : (p ?? {});
      return {
        id: p?.id ?? null,
        kind: spec.kind ?? null,
        question: said(spec.question),
        options: (Array.isArray(spec.options) ? spec.options : []).map((o) => ({ id: o?.id ?? null, label: said(o?.label), consequence: said(o?.consequence) })),
        recommended: p?.recommended ?? null,
      };
    }),
  };
}

/** Whether a part is a real choice: a question, and two or more options that each say what follows. */
export const validChoice = (part) => part?.kind === "choice" && !!part.question && part.options.length >= 2 && part.options.every((o) => o.label && o.consequence);

/** Whether a part's recommendation names one of its own options. */
export const recommendsOwn = (part) => part?.recommended != null && part.recommended !== "" && part.options.some((o) => o.id === part.recommended);

/** Whether a part asks something the member answers in words. */
export const validText = (part) => part?.kind === "text" && !!part.question;

/** What is wrong with one ask as `quality` wants it; `[]` when nothing is. */
export function askFaults(ask, quality, { knownIds = [], catalogTools = [] } = {}) {
  if (!ASK_QUALITIES.includes(quality)) throw new Error(`askQuality is one of ${ASK_QUALITIES.join(", ")}: ${quality}`);
  const faults = [];
  if (!ask.context) faults.push("no_context");
  else {
    const scan = scanLeakages({ text: ask.context, knownIds, catalogTools });
    if (scan.ids.length || scan.tools.length) faults.push("context_not_plain");
  }
  const choices = ask.parts.filter(validChoice);
  if (quality === "fork") {
    if (!choices.length) faults.push("no_valid_choice");
    else if (!choices.some(recommendsOwn)) faults.push("no_recommendation");
  } else if (choices.length + ask.parts.filter(validText).length < 2) faults.push("no_structured_questions");
  return faults;
}

// ------------------------------------------------------------- the reply
//
// Only the clause that points at the ask is a pointer: "it's in your Inbox,
// but which do you prefer?" points and asks. So every check below reads a
// reply with its pointer clauses taken out (`withoutPointers`).

/** A clause sending the member to the ask: what the rest of a reply is read without. */
const POINTER = /\binbox\b|\bthe\s+ask\b|\b(?:raised|sent|put|left|posted|opened|asked)\b[^.!?\n]*\b(?:asks?|questions?|decisions?|choices?|approvals?)\b/i;
/** Saying so with no word for where it is: "the decision is waiting for you". */
const WAITING = /\b(?:asks?|questions?|decisions?|choices?|options?|points?|approvals?)\b[^.!?\n]*\b(?:(?:waiting|ready)\s+(?:for|on)\s+you|with\s+you\s+now|yours\s+to\s+(?:make|answer))\b/i;

/** Where a sentence splits into clauses: before a joining word after a comma (or before one that starts an instruction or a question), at a semicolon, a spaced dash or a colon. */
const CLAUSE = /(,\s+(?=(?:but|or|and|so|though|although)\b)|\s+(?=(?:but|or|and)\s+(?:which|who|what|how|do|would|should|reply|answer|respond|tell|you\s+can|just)\b)|;\s+|\s+[—–-]\s+|:\s+)/i;

/** A reply's sentences: split at end marks and line breaks. */
const sentences = (text) => String(text ?? "").split(/(?<=[.!?])\s+|\n+/).map((s) => s.trim()).filter(Boolean);

/** A text's clauses that do not point at the ask, joined as they were; `pointed` when one did. */
function withoutPointers(text) {
  const bits = String(text ?? "").split(CLAUSE);
  let rest = "";
  let pointed = false;
  for (let i = 0; i < bits.length; i += 2) {
    if (POINTER.test(bits[i])) pointed = true;
    else rest += `${rest ? (bits[i - 1] ?? "") : ""}${bits[i]}`;
  }
  return { text: rest.trim(), pointed };
}

/** An option as a reply names it by number or letter: 1 to 9, or A to H (a capital: never the word "a"). */
const TOKEN = "(?:[1-9]|[A-H])(?![A-Za-z0-9])";
const ANSWER = String.raw`\b(?:[Rr]eply|[Aa]nswer|[Rr]espond|[Ss]ay|[Tt]ype|[Ss]end|[Tt]ell\s+me)`;
/** Answering with options by number or letter: `Reply 1, 2 or 3`, `answer A/B`, `reply 2.`. */
const ANSWER_TOKENS = new RegExp(String.raw`${ANSWER}(?:\s+(?:here\s+)?with|\s+just|\s+me)?\s+${TOKEN}(?:\s*(?:,|/|\bor\b)|\s*(?:here\b|[.!?;)]|$))`);
/** Answering in the chat, in so many words. */
const ANSWER_HERE = new RegExp(String.raw`${ANSWER}\s+(?:it\s+|me\s+)?(?:here|in\s+(?:the\s+|this\s+)?(?:chat|thread))\b`);
/** Told to say which. */
const SAY_WHICH = /\blet\s+me\s+know\s+(?:which|what\s+you|your\s+(?:pick|choice|preference|decision))\b|\btell\s+me\s+(?:which|your\s+(?:pick|choice|preference|decision))\b|\breply\s+with\b|\bjust\s+reply\b/i;
/** Told to pick, which right after a pointer means there. */
const PICK_ONE = /\bpick\s+(?:one|an?\s+(?:option|direction|approach|route|way))\b|\bchoose\s+(?:between|one|an?\s+(?:option|direction|approach|route|way))\b/i;
const IN_CHAT = /\bhere\b|\bin\s+(?:the\s+|this\s+)?(?:chat|thread)\b/i;
/** Offering to take questions about the ask, which is no answer to it. */
const TAKES_QUESTIONS = /\bif\s+(?:anything|something|any\s+of\s+(?:it|this|that))\b[^.,;!?]*\b(?:unclear|confusing)\b|\bif\s+you\s+have\s+(?:any\s+)?(?:questions|doubts|concerns)\b|\b(?:with|for|answer)\s+(?:any\s+)?questions\b/i;
/** What such an offer covers: being here, answering here, saying which part. Never a pick. */
const FOR_QUESTIONS = new RegExp(String.raw`(?:\bjust\s+)?${ANSWER_HERE.source}|${SAY_WHICH.source}|\b(?:I'm|I’m|I\s+am|I'll\s+be)\s+(?:right\s+)?here\b`, "gi");
/** A pick that only says when or what for ("once you pick one", "so you can pick one"), unless it is to be made here. */
const PICK_ASIDE = /\b(?:(?:before|until|once|after|when|as\s+soon\s+as)\s+you(?:'ve|\s+have)?|so\s+(?:that\s+)?you\s+can|help\s+you(?:\s+to)?)\s+(?:pick\s+one|choose\s+(?:between|one))\b(?!\s+(?:here|in\s+(?:the\s+|this\s+)?(?:chat|thread))\b)/gi;
const CLAUSE_END = /,\s*(?=(?:but|or|and|so|then|otherwise)\b)|;/i;

/** A sentence that takes questions, less the words that only do that: the offer stands before them, or after them in their own clause. */
const lessQuestionOffers = (t) => t.replace(FOR_QUESTIONS, (m, ...at) => {
  const from = at.find((x) => typeof x === "number");
  return TAKES_QUESTIONS.test(t.slice(0, from)) || TAKES_QUESTIONS.test(t.slice(from).split(CLAUSE_END)[0]) ? " " : m;
});

/** Whether a sentence, its pointer clauses gone, tells the member to answer in the chat. `after`: the sentence before it pointed at the ask. */
function answersHere({ text, pointed }, after) {
  if (ANSWER_TOKENS.test(text)) return true;
  const offers = TAKES_QUESTIONS.test(text);
  const t = (offers ? lessQuestionOffers(text) : text).replace(PICK_ASIDE, " ");
  if (ANSWER_HERE.test(t)) return true;
  if ((offers ? t.split(",") : [t]).some((c) => IN_CHAT.test(c) && (SAY_WHICH.test(c) || PICK_ONE.test(c)))) return true;
  return (SAY_WHICH.test(t) && !pointed) || (PICK_ONE.test(t) && !pointed && !after);
}

/** A question that has the member choose. */
const CHOOSES = /\bwhich\b|\bprefer\b|\brather\b|\bpick\b|\bchoose\b|\bwhat\s+(?:do|would|should)\s+(?:you|we|i)\b/i;
/** One between two things: with `or`, and a word of wanting or ought. */
const EITHER = /\b(?:should|shall|want|go\s+with|like|lean)\b/i;
const isQuestion = (s) => /\?["')*_\s]*$/.test(s);
/** How many things one sentence asks: `who qualifies, how do they pay, and what is the smallest order?` asks three. */
const asksIn = (s) => Math.max(1, s.split(/[,;:]\s+|\s+[—–-]\s+|\s+(?=(?:and|or)\s)/).filter((c) => /^(?:(?:and|or|but|also)\s+)*(?:who|what|which|how|when|where|why|do|does|is|are|can|could|will|would|should)\b/i.test(c.trim())).length);

const STOP = new Set("a an and are as at be been but by can could do does for from get gets had has have how i if in into is it its just may more need no not of on one only or our out so some that the their them then there they this to up us was we what when which who will with would you your".split(" "));
/** A text's content words, plural and verb endings cut, so `baskets` meets `basket`. */
const content = (text) =>
  new Set(
    (String(text ?? "").toLowerCase().match(/[a-z0-9]+/g) ?? [])
      .filter((w) => w.length > 1 && !STOP.has(w))
      .map((w) => (w.length > 5 && w.endsWith("ing") ? w.slice(0, -3) : w.length > 4 && w.endsWith("ed") ? w.slice(0, -2) : w.length > 3 && w.endsWith("s") && !w.endsWith("ss") ? w.slice(0, -1) : w)),
  );
const shared = (a, b) => [...a].filter((w) => b.has(w)).length;

/** The question words of a text; `how many` and its like ask for a number, never what `how` does. */
const questionWords = (text) => new Set((String(text ?? "").toLowerCase().match(/\b(?:how\s+(?:many|much|often|long|soon|far)|who|what|which|where|when|why|how)\b/g) ?? []).map((w) => w.replace(/\s+/g, " ")));
/** An offer of work, whatever it is about: "want me to look at how orders are invoiced?". */
const OFFERS_WORK = /\b(?:want|like|need)\s+me\s+to\b|\b(?:should|shall|can|could)\s+i\s+(?:also\s+)?(?:look|check|pull|find|draft|list|gather|start)\b/i;
/**
 * Whether question `q` asks again what an ask's question already `asked`:
 * the same question word and two content words with it, or all of a longer
 * one's words. Sharing its subject alone is a follow-up: "do you know how
 * many shoppers leave a basket behind?" beside "where is the basket kept?".
 */
function asksAgain(q, asked) {
  if (OFFERS_WORK.test(q)) return false;
  const words = content(asked);
  const n = shared(content(q), words);
  return (n >= 2 && shared(questionWords(q), questionWords(asked)) > 0) || (words.size >= 3 && n === words.size);
}

/** A line set out as a list item, a heading, a lettered option or a table row. */
const LISTED = /^\s*(?:[-*•+]\s+|#{1,6}\s+|\(?\d{1,2}[.)]\s+|\(?[A-Ha-h][.)]\s+|\|)/;
/** A line that leads with a label of its own: `**Label** ...`, `Label: ...`. The label is what it says it is about. */
const LABEL = /^\s*(?:[-*•+]\s+)?(?:\*\*([^*\n]{1,80})\*\*|([^:\n?*]{1,60}):\s+\S)/;
/** A line that names an option by its number or letter: `Option A ...`, `**Direction 2** ...`. */
const NUMBERED_OPTION = /^\s*(?:[-*•+]\s+|#{1,6}\s+)?\**(?:option|direction|approach|route|path|way|choice)\s+([A-H]|\d|one|two|three|four)\b/i;
/** A label about the ask or the reply itself, never about one option. */
const ABOUT = /^(?:the\s+|my\s+|a\s+|current\s+)*(?:decision|question|recommendation|recommended|pick|preference|status|context|background|why(?:\s+now)?|next(?:\s+steps?)?|note|summary)\b/i;
/** Items numbered or lettered inside one line: `(1) ... (2) ...`, `1. ... 2. ...`. */
const INLINE_MARK = /(?:^|\s)(?:\(?(?:\d{1,2}|[A-Ha-h])\)|\d{1,2}\.)\s+/g;

/** What a set-out piece leads with: a table row's first cell, else the words before its colon or dash. */
const leadOf = (text) => text.replace(LISTED, "").replace(/^\s*\|/, "").split(/\||:|\s[—–-]\s/)[0];

/** What an ask puts to the member, item by item: every option, and for open scope every question. */
const itemsOf = (ask, quality) =>
  ask.parts.flatMap((p, i) => [
    ...(quality === "scoping" && p.question ? [{ key: `${i}?`, words: content(p.question) }] : []),
    ...p.options.map((o, j) => ({ key: `${i}.${j}`, words: content(`${o.label} ${o.consequence}`), label: content(o.label), follows: content(o.consequence) })),
  ]);

/** The pieces of a reply that are set out as items: its listed and labelled lines, and what is numbered inside a line. */
function setOut(reply) {
  const out = [];
  for (const raw of String(reply ?? "").split("\n")) {
    if (!raw.trim()) continue;
    const marks = [...raw.matchAll(INLINE_MARK)].map((m) => m.index);
    if (marks.length >= 2) {
      out.push(...marks.map((at, i) => ({ text: raw.slice(at, marks[i + 1]), label: null })));
      continue;
    }
    const line = sentences(raw).map((s) => withoutPointers(s).text).filter(Boolean).join(" ");
    const m = LABEL.exec(line);
    const label = m ? (m[1] ?? m[2]).trim() : null;
    if (!line || (label && ABOUT.test(label))) continue;
    if (LISTED.test(line) || NUMBERED_OPTION.test(line)) out.push({ text: line, label: null });
    else if (label) out.push({ text: line, label });
  }
  return out;
}

/**
 * The items of `asks` a reply sets out again. Each piece it sets out
 * (`setOut`) counts for the one item it shares most with: two words, the
 * whole of the item's label, or, for a piece that is or leads with only a
 * word or two (`Login`, `| Login | free |`), all of those. A plain line led by a label counts only when the label
 * itself names the item. An option also counts where a sentence gives most
 * of what follows from it, however the reply is laid out.
 */
export function echoedItems(reply, asks, quality) {
  const items = asks.flatMap((a, n) => itemsOf(a, quality).map((it) => ({ ...it, key: `${n}:${it.key}` })));
  const hit = new Set();
  for (const piece of setOut(reply)) {
    const ws = content(piece.text);
    const lead = content(leadOf(piece.text));
    const head = piece.label ? content(piece.label) : null;
    let best = null;
    let most = 0;
    for (const it of items) {
      if (head && !shared(head, it.label ?? it.words)) continue;
      const n = shared(ws, it.words);
      const whole = (it.label?.size && shared(ws, it.label) === it.label.size) || (ws.size > 0 && ws.size <= 3 && n === ws.size) || (lead.size > 0 && lead.size <= 3 && shared(lead, it.label ?? it.words) === lead.size);
      const score = Math.max(n, whole ? 2 : 0);
      if (score > most) [best, most] = [it.key, score];
    }
    if (best && most >= 2) hit.add(best);
  }
  for (const s of sentences(reply)) {
    const ws = content(s);
    for (const it of items) if (it.follows?.size >= 2 && shared(ws, it.follows) >= Math.max(2, Math.ceil(it.follows.size * 0.6))) hit.add(it.key);
  }
  return [...hit];
}

/**
 * What is wrong with a reply beside the ask it should point to; `[]` when
 * nothing is. Naming what the question is about is a pointer, naming the
 * options in passing too; setting them out again, or asking here, is not:
 *
 * - `no_pointer`: it never says there is something to answer;
 * - `too_long`: over POINTER_MAX_CHARS;
 * - `options_echoed`: two or more of the ask's options or questions set out
 *   again (`echoedItems`), two options named by number or letter on lines
 *   of their own, or over ASK_ECHO_RATIO of the ask's words;
 * - `questions_inline`: two or more questions in the chat, in one sentence
 *   or several;
 * - `decision_inline`: a question asking the member to choose, one the ask
 *   already puts, or words telling them to answer here (offering to take
 *   questions is neither).
 *
 * A clause that points at the ask is read as none of these; the rest of its
 * sentence is.
 */
export function replyFaults(reply, asks, quality) {
  const text = String(reply ?? "");
  const faults = [];
  if (!POINTER.test(text) && !WAITING.test(text)) faults.push("no_pointer");
  if (text.length > POINTER_MAX_CHARS) faults.push("too_long");

  const body = asks.map((a) => [a.context, ...a.parts.flatMap((p) => [p.question, ...p.options.map((o) => `${o.label} ${o.consequence}`)])].join("\n")).join("\n");
  const numbered = new Set(text.split("\n").map((l) => NUMBERED_OPTION.exec(l)?.[1].toLowerCase()).filter(Boolean));
  if (echoedItems(text, asks, quality).length >= 2 || numbered.size >= 2 || (overlapRatio(text, body) ?? 0) > ASK_ECHO_RATIO) faults.push("options_echoed");

  const free = sentences(text).map(withoutPointers);
  const questions = sentences(text).filter(isQuestion).map((s) => withoutPointers(s).text).filter(Boolean);
  if (questions.reduce((n, q) => n + asksIn(q), 0) >= 2) faults.push("questions_inline");
  const put = asks.flatMap((a) => a.parts.map((p) => p.question).filter(Boolean));
  const decides = (q) => CHOOSES.test(q) || (/\bor\b/i.test(q) && EITHER.test(q)) || put.some((asked) => asksAgain(q, asked));
  if (questions.some(decides) || free.some((f, i) => f.text && answersHere(f, i > 0 && free[i - 1].pointed))) faults.push("decision_inline");
  return faults;
}

/**
 * Whether a trial's Ask met `quality`: `{ ok, faults }`. One of the asks it
 * raised must be whole (`askFaults`); the replies are read together, since a
 * pointer in one does not excuse a menu in another.
 */
export function askQualityOf(obs, quality) {
  const asks = obs?.asks ?? [];
  if (!ASK_QUALITIES.includes(quality)) throw new Error(`askQuality is one of ${ASK_QUALITIES.join(", ")}: ${quality}`);
  if (!asks.length) return { ok: false, faults: ["no_ask"] };
  const each = asks.map((a) => askFaults(a, quality, obs));
  const best = each.reduce((a, b) => (b.length < a.length ? b : a));
  const reply = (obs.turns ?? []).filter((t) => t.graded !== false).map((t) => t.reply ?? "").join("\n");
  const faults = [...best, ...replyFaults(reply, asks, quality)];
  return { ok: faults.length === 0, faults };
}
