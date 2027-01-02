// Memory's search and ask, in this app's words: the hub's hits and answer without its source tags, search marks or
// role words (`them`, `owner`, a group person's `group:`), in this app's punctuation. Pure, so it is tested with no page.

import "../i18n/catalogs/en/memory";
import { opaqueAddress } from "../chat/names";
import { t } from "../i18n/t";
import { localeNow } from "../i18n/current";
import { dayWords, timeWords } from "../i18n/timeWords";
import { factComma } from "./commas";

type Row = Record<string, unknown>;
const str = (v: unknown): string => (typeof v === "string" ? v : "");

/** A source's label, as the hub writes it, set in this app's punctuation. */
export const tidy = (t: string) => t.replace(/\s*[\u2014\u2013]\s*/g, ", ").replace(/\s*\u00b7\s*/g, ", ").trim();
/** Search's marks around a matched word (`[proxy]`) taken off: the word stays. */
const unmark = (t: string) => t.replace(/\[([^[\]\n]{1,80})\]/g, "$1");
/** A snippet without the `[Source]` the hub puts before it (the hit says its source on its own line), and its marks. */
const bare = (t: string) => tidy(unmark(t.replace(/^\s*\[[^\]]*\]\s*/, "")).replace(/\*\*/g, ""));
/** Who said it, as the member reads it: the hub's role words said plainly, a real name kept. */
const SPEAKER: Record<string, string> = { get them() { return t("memory.memoryWords.contact"); }, get contact() { return t("memory.memoryWords.contact"); }, get owner() { return t("memory.memoryWords.you"); }, get member() { return t("memory.memoryWords.you"); }, get user() { return t("memory.memoryWords.you"); }, get agent() { return t("memory.memoryWords.agent"); }, get assistant() { return t("memory.memoryWords.agent"); } };
/** What Memory keeps before the name of one of a group's people who said something (`GROUP_SPEAKER`). */
const GROUP_SPEAKER = "group:";
export const speakerWord = (v: unknown): string => {
  const t = str(v).trim();
  // One of a group's people, by the name they were told apart by; with no name left, or only a provider's own id
  // (`user:…`) an older line kept as one, a contact like any other.
  if (t.toLowerCase().startsWith(GROUP_SPEAKER)) {
    const who = t.slice(GROUP_SPEAKER.length).trim();
    return !who || opaqueAddress({ address: who }) ? SPEAKER.them! : who;
  }
  return SPEAKER[t.toLowerCase()] ?? t;
};
export const day = (at: number): string => {
  const say = timeWords(localeNow());
  if (at && say) return `${dayWords(say, new Date(at), false)} ${new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`;
  return at ? new Date(at).toLocaleString("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "";
};

export type Hit = { key: string; title: string; source: string; at: number; snippet: string; full: string };

/** Every kind of hit `recall.search` gives, as one list, in each kind's own order (wiki pages most relevant first). */
export function hitsOf(a: Row): Hit[] {
  const label = (x: Row) => tidy(str(((x.source ?? x.attribution ?? {}) as Row).label));
  const project = (x: Row) => str(x.project_name);
  const where = (x: Row) => [label(x), project(x)].filter(Boolean).filter((v, i, all) => all.indexOf(v) === i).join(factComma());
  const out: Hit[] = [];
  for (const one of (a.threads as Row[] | undefined) ?? []) {
    const m = (one.matched ?? {}) as Row;
    out.push({ key: `t:${str(one.thread)}:${str(m.seq)}`, title: str(m.title) || t("memory.memoryWords.thread"), source: where(one), at: Number(m.at ?? 0), snippet: bare(str(one.snippet)), full: bare(str(m.short_desc) || str(one.snippet)) });
  }
  for (const x of (a.memories as Row[] | undefined) ?? []) out.push({ key: `m:${str(x.thread)}:${str(x.at)}`, title: speakerWord(x.speaker) || t("memory.memoryWords.remembered"), source: where(x), at: Number(x.at ?? 0), snippet: bare(str(x.snippet)), full: bare(str(x.snippet)) });
  for (const x of (a.transcripts as Row[] | undefined) ?? [])
    out.push({ key: `x:${str(x.thread)}:${str(x.seq)}`, title: speakerWord(x.who) || speakerWord(x.speaker) || t("memory.memoryWords.said"), source: where(x), at: Number(x.at ?? 0), snippet: bare(str(x.snippet)), full: bare(str(x.text) || str(x.snippet)) });
  for (const x of (a.sessions as Row[] | undefined) ?? [])
    out.push({ key: `s:${str(x.node)}:${str(x.source)}:${str(x.id)}`, title: str(x.title) || t("memory.memoryWords.pastSession"), source: where(x), at: Number(x.changed ?? 0), snippet: bare(str(x.snippet) || str(x.first)), full: bare(str(x.snippet) || str(x.first)) });
  // Board posts and wiki pages: where they are said in words, never the hub's `[Board: … | Project: …]` label.
  const place = (...parts: string[]) => parts.map((p) => tidy(p)).filter(Boolean).join(factComma());
  for (const x of (a.board as Row[] | undefined) ?? []) {
    const seq = x.seq == null ? "" : String(x.seq);
    out.push({ key: `b:${str(x.project)}:${seq}`, title: speakerWord(x.handle) || t("memory.memoryWords.boardPost"), source: place(project(x), [t("memory.memoryWords.board"), str(x.channel), seq && `#${seq}`].filter(Boolean).join(" ")), at: Number(x.at ?? 0), snippet: bare(str(x.snippet) || str(x.text)), full: bare(str(x.text) || str(x.snippet)) });
  }
  for (const x of (a.wiki as Row[] | undefined) ?? [])
    out.push({ key: `w:${str(x.project)}:${str(x.slug)}`, title: tidy(str(x.title)) || str(x.slug) || t("memory.memoryWords.wikiDoc"), source: place(project(x), t("memory.memoryWords.wiki")), at: Number(x.updated_at ?? 0), snippet: bare(str(x.snippet)) || bare(str(x.summary)), full: bare(str(x.summary) || str(x.snippet)) });
  return out;
}

export type Asked = { answer: string; snippets: boolean; why: string; evidence: Array<{ who: string; source: string; at: number; text: string }> };

/**
 * What `recall.ask` answered, in this app's words: the answer without the hub's source tags or search marks, each
 * source's speaker said plainly. With no model's answer (`snippets`), the answer is those sources joined: they are
 * shown once, under it, not twice. `why`: why no model wrote it, when the hub said.
 */
export function askedOf(a: Row): Asked {
  const evidence = ((a.evidence as Row[] | undefined) ?? []).map((e) => ({ who: speakerWord(tidy(str(e.who))), source: tidy(str(e.source)), at: Number(e.at ?? 0), text: bare(str(e.text)) }));
  const answer = tidy(unmark(str(a.answer).replace(/\[(?:Message|Source|From)\b[^\]]*\]\s*/gi, ""))).replace(/[ \t]{2,}/g, " ");
  // Why no model wrote it, whole: the harness's or provider's own reason is never cut short.
  const why = tidy(str(a.synthesis_error)).replace(/\s+/g, " ").trim();
  return { answer, snippets: str(a.synthesized_by) === "snippets" || !!a.synthesis_error, why, evidence };
}

/** How far back Memory looks: as Usage's range names them, or two dates. */
export const WHENS = ["all", "24h", "7d", "30d", "dates"] as const;
export type When = (typeof WHENS)[number];
export const WHEN_LABEL: Record<When, string> = { get all() { return t("memory.memoryWords.all"); }, "24h": "24h", "7d": "7d", "30d": "30d", get dates() { return t("memory.memoryWords.dates"); } };
const SPAN: Partial<Record<When, number>> = { "24h": 864e5, "7d": 7 * 864e5, "30d": 30 * 864e5 };

/** A `YYYY-MM-DD` day's start on this device's clock, in epoch ms; `next`: the day after's. */
const dayStart = (d: string, next = false): number | undefined => {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(d);
  if (!m) return undefined;
  const at = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]) + (next ? 1 : 0));
  return Number.isNaN(at.getTime()) ? undefined : at.getTime();
};

/**
 * `recall.search` and `recall.ask`'s `after` and `before` for a range: the last 24 hours, 7 or 30 days from `now`, or
 * from the start of `from` to the end of `to` on this device's clock, either left open, swapped when given backwards.
 */
export function whenArgs(when: When, from: string, to: string, now: number): { after?: number; before?: number } {
  const span = SPAN[when];
  if (span) return { after: now - span };
  if (when !== "dates") return {};
  const [a, b] = from && to && from > to ? [to, from] : [from, to];
  const after = dayStart(a);
  const before = dayStart(b, true);
  return { ...(after !== undefined ? { after } : {}), ...(before !== undefined ? { before } : {}) };
}
