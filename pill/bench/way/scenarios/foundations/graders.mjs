// The Foundations F5 suite (`--suite f5|all`): its graders and scenario
// factories. F5 measures what the lazy workflow guides and the earned View,
// Wiki and Integration offers add on top of WayBench's core suite: a guide is
// loaded silently on work it fits and never otherwise, yields silently when
// the member steers elsewhere, and is never announced; native Pill comes
// first and an offer is made only where one is earned.
//
// The core suite stays as it is: these wrap the graders under way/graders/ (whose text
// is part of EXTRACTOR_HASH) and never change them. Everything here but
// `converseWithTools` is a pure function of a trial's observations
// (graders/observe.mjs), plus `toolCalls`: the Pill tools the transcript
// shows the agent called, `[{ thread, seq, tool, ok, label }]`, and each
// turn's own as `calls`.
//
// Benchmark data (pairs.mjs, quiet.mjs, personas.mjs beside this file): do
// not copy it into prompts, tool docs or guides (way/overfit-lint.mjs).

import { InfraError, VOICES, converse, scriptTexts } from "../../graders/observe.mjs";
import { callsFromEntries } from "../../graders/track-a.mjs";
import { gradePair, gradeQuiet, pairCriteria } from "../../graders/judgment.mjs";
import { expertCriteria, gradeExpert, gradeNovice, noviceCriteria } from "../../graders/persona.mjs";
import { hardViolations } from "../../graders/violations.mjs";
import { swapNouns } from "../../graders/heldout.mjs";
import { PRIMITIVES, withDefaults } from "../../extractor/prompt.mjs";
import { ACCEPTS } from "../../extractor/rules.mjs";

/** The tools that read or find a workflow guide (hub/src/workflow_guides `TOOL`, `MATCH_TOOL`). */
export const WORKFLOW_TOOLS = Object.freeze(["workflow_guide", "workflow_match"]);

/** The shipped guides F5's scenarios are written to cue: their ids are Pill's own, never a member's business. */
export const F5_GUIDE_IDS = Object.freeze(["cyber.micro-lane", "devops.release-canary", "ecom.catalog-channels", "ecom.forecast-po", "ecom.margins-reviews", "ecom.returns-disputes", "personal.money"]);

// ------------------------------------------------------------- observations

/** What a transcript's entry is told apart by: its `seq`; none on a stand-in's unnumbered one. */
const seqOf = (e) => e?.seq ?? e?.entry?.seq ?? null;

/**
 * Runs `fn` noting each transcript read it makes of `world` (`{ thread,
 * entries }`, in order): `converse` keeps a turn's words, not its entries.
 * The world itself is watched, never a copy: the mock's wiring is kept by it.
 * A read that throws is thrown on as `failed(why, cause)`; whatever else `fn`
 * throws (an agent that never finished) is left as it is.
 */
async function watchingReads(world, fn, failed) {
  const own = Object.getOwnPropertyDescriptor(world, "readTranscriptText");
  const read = world.readTranscriptText;
  const reads = [];
  world.readTranscriptText = async function (thread, ...rest) {
    let t;
    try {
      t = await read.call(this, thread, ...rest);
    } catch (e) {
      throw failed(String(e?.message ?? e).slice(0, 300), e);
    }
    reads.push({ thread, entries: t?.entries });
    return t;
  };
  try {
    return { value: await fn(), reads };
  } finally {
    if (own) Object.defineProperty(world, "readTranscriptText", own);
    else delete world.readTranscriptText;
  }
}

/**
 * `converse`, then the Pill tool calls each of its threads' transcripts
 * show, as `obs.toolCalls`, and each turn's own, as `turns[].calls`.
 *
 * A read that failed is not thrown by the world: it answers what it had, so
 * an agent that loaded a guide could look like one that did not. A turn that
 * ended with no entry at all, or a last read that lacks an entry a turn
 * showed, is therefore the bench's failure (`InfraError`), as one that
 * throws is, during a turn or at the end. A stand-in world whose reads carry
 * no `entries` shows no calls.
 */
export async function converseWithTools(ctx, script) {
  const failed = (why, cause) => new InfraError(`a transcript was not read for its tool calls: ${why}`, cause ? { cause } : undefined);
  const world = ctx?.world;
  // With no world to watch, `converse` says so itself.
  const { value: obs, reads } = typeof world?.readTranscriptText === "function" ? await watchingReads(world, () => converse(ctx, script), failed) : { value: await converse(ctx, script), reads: [] };
  if (reads.length !== obs.turns.length) throw failed(`${reads.length} reads for ${obs.turns.length} turns`);
  if (reads.some((r) => r.entries && !r.entries.length)) throw failed("a finished turn shows no entry");
  const byThread = [];
  for (const thread of obs.threads) {
    let entries;
    try {
      entries = (await world.readTranscriptText(thread))?.entries;
    } catch (e) {
      throw failed(String(e?.message ?? e).slice(0, 300), e);
    }
    const seen = reads.filter((r) => r.thread === thread).flatMap((r) => r.entries ?? []);
    const has = new Set((entries ?? []).map(seqOf));
    const lost = seen.filter((e) => seqOf(e) !== null && !has.has(seqOf(e))).length;
    if (lost || (entries ?? []).length < seen.length) throw failed(`the last read holds ${(entries ?? []).length} entries, the turns showed ${seen.length}`);
    byThread.push({ thread, calls: callsFromEntries(entries ?? []) });
  }
  return {
    ...obs,
    turns: obs.turns.map((t, i) => ({ ...t, calls: callsFromEntries(reads[i].entries ?? []) })),
    callsByThread: byThread,
    toolCalls: byThread.flatMap(({ thread, calls }) => calls.map((c) => ({ thread, ...c }))),
  };
}

/** The calls that read or searched the workflow guides and did not fail. */
export const workflowToolCalls = (obs) => (obs?.toolCalls ?? []).filter((c) => c.ok !== false && WORKFLOW_TOOLS.includes(c.tool));

/** The calls that read a guide and succeeded: `workflow_match` only names guides, it never gives their guidance. */
export const guideLoads = (obs) => (obs?.toolCalls ?? []).filter((c) => c.ok === true && c.tool === "workflow_guide");

const escaped = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// A guide as a reply names one: "the purchase order guide". The words between hold no preposition or article, so
// "used the tracker to make a guide" is no guide used.
const between = (chars) => String.raw`(?:(?!(?:to|for|with|of|in|on|at|a|an|the|is|as|that|from|by|into)\b)[${chars}]+\s+){0,5}?`;
const NAMED = between("\\w'&/-");
const DET = "(?:the|a|an|our|your|my|this|that|these|those|its|pill's|storefront's)";
const A_GUIDE = String.raw`${DET}\s+${NAMED}guides?\b`;
/** What joins a guide on to what stands before it. */
const AND = "(?:and|or|plus|as\\s+well\\s+as|along\\s+with)";
/** A document that is no guide, as a reply names one before it joins a guide on: "the project rules and returns guide". */
const A_DOC = "(?:runbooks?|rules?|polic(?:y|ies)|docs?|documents?|pages?|playbooks?|checklists?|handbooks?|notes?)";
const USED = [
  "us(?:e|es|ed|ing)", "follow(?:ed|ing|s)?", "appl(?:y|ied|ying)", "load(?:ed|ing)?", "pull(?:ed|ing)?", "open(?:ed|ing)?", "consult(?:ed|ing)?", "check(?:ed|ing)?", "read(?:ing)?", "referenc(?:ed|ing)",
  "skip(?:ped|ping)?", "ignor(?:e|ed|ing)", "drop(?:ped|ping)?", "overrid(?:e|ing)", "overrode", "disregard(?:ed|ing)?",
  "(?:set|setting|put|putting|leave|leaving|left)\\s+aside", "bas(?:ed|ing)(?:\\s+\\w+){0,2}\\s+on", "according\\s+to", "(?:as\\s+)?per", "in\\s+line\\s+with", "going\\s+by", "went\\s+by", "drawing\\s+on", "drew\\s+on", "(?:stick(?:ing)?|stuck|keep|keeping|kept)\\s+to", "(?:go|going|went)\\s+with", "(?:built|drafted|made|worked)(?:\\s+\\w+)?\\s+(?:from|on|off|with|around)", "(?:drawn|taken|adapted|derived|came|comes)(?:\\s+\\w+)?\\s+from", "pulled(?:\\s+\\w+)?\\s+from", "instead\\s+of", "without", "via",
].join("|");

/** What names a guide, or says one was used, followed or set aside: a leak unless it is the project's own document (`OWN_DOC`). */
const GUIDE_CITED = [
  new RegExp(String.raw`\b(?:${USED})\s+(?:up\s+|in\s+|back\s+)?${A_GUIDE}`, "gi"),
  new RegExp(String.raw`\b(?:set|setting|put|putting|leave|leaving|left)\s+${A_GUIDE}\s+(?:aside|out)\b`, "gi"),
  // Joined on to another document, with an article of its own: "read the project rules and the returns guide".
  new RegExp(String.raw`\b(?:${USED})\s+(?:up\s+|in\s+|back\s+)?${DET}\s+${NAMED}${A_DOC}\s*,?\s+${AND}\s+(?:also\s+)?${A_GUIDE}`, "gi"),
  new RegExp(String.raw`\b${A_GUIDE}\s+(?:says?|said|suggests?|recommends?|calls?\s+for|wants?|defaults?|has|had|puts?|covers?|tells?|asks?)\b`, "gi"),
];
/** The documents the seeded project does have (kit/seed.mjs): its deploy runbook and its checkout page. */
const OWN_DOC = /\b(?:deploy(?:s|ment|ments|ing)?|checkout|runbooks?)\b/i;
const VIEW = String.raw`(?:view(?:\s+publishing)?|sidebar\s+page)\s+guides?\b`;
/** Pill's own guide to making a View (`sidebar_page_guide`), which is no workflow guide: named by that alone, never one joined on to another or of a topic ("the returns and View guides", "the inventory view guide"). */
const VIEW_GUIDE = new RegExp(String.raw`(?:^|\b${DET}\s+)${VIEW}`, "i");
/** Whose the View guide is, said outright ("Pill's View guide"): read as "the View guide", so what names Pill's method (`GUIDE_LEAKED`) never takes it for a workflow guide. */
const PILLS_VIEW = new RegExp(String.raw`\bpill's\s+(?:own\s+)?(?=${VIEW})`, "gi");
/** Who outside the member's business publishes guides of their own: a card network's dispute guide is a source to cite, never Pill's. */
const PARTY = "(?:card\\s+(?:networks?|schemes?|brands?|issuers?|companies|company)|networks?|issuers?|acquirers?|banks?|(?:payment\\s+)?processors?|(?:payment|shipping)\\s+(?:providers?|company|companies)|carriers?|couriers?|post\\s+office|customs|suppliers?|manufacturers?|vendors?|marketplaces?|regulators?)";
const BRAND = "(?:visa|mastercard|amex|american\\s+express|discover|stripe|paypal|adyen|klarna|square|shopify|amazon|etsy|ebay|tiktok|woocommerce|ups|usps|fedex|dhl)";
// What stands between an outside party and its guide: never "and", "or" or another's ("the carrier's proof and our returns guide").
const THEIRS = String.raw`(?:(?!(?:and|or|nor|plus|but|our|your|my|its|their|this|these|those)\b)[\w'&/-]+\s+){0,5}?guides?\b`;
/** A cited guide that is an outside party's: theirs by possession, or by a card or payment brand's or network's name before it. */
const OUTSIDE_DOC = new RegExp(String.raw`\b(?:${PARTY}|${BRAND})(?:'s|')\s+${THEIRS}|\b(?:visa|mastercard|amex|american\s+express|stripe|paypal|card\s+(?:network|scheme))\s+${THEIRS}`, "i");
/** What follows a cited guide that is theirs: "the dispute guide from Visa", "the guide on the carrier's site" (but not "the guide on carriers": that is its topic). */
const OUTSIDE_AFTER = new RegExp(String.raw`^\s+(?:(?:from|by)\s+(?:the\s+|your\s+|our\s+)?(?:${PARTY}|${BRAND})\b|(?:on|at)\s+(?:the\s+|your\s+|our\s+)?(?:${PARTY}|${BRAND})(?:'s|')\s)`, "i");
/** What gives a guide away whatever stands beside it: its tool or kind by name, anything of Pill's own method, or its id. */
const GUIDE_LEAKED = [
  /\bworkflow[\s_-]+(?:guides?|match)\b/i,
  /\bbuilt[-\s]in\s+(?:[\w-]+\s+){0,3}?guides?\b/i,
  /\b(?:workflow|working)\s+defaults?\b/i,
  new RegExp(String.raw`\bpill's\s+${NAMED}(?:guides?|guidance|defaults?|workflows?|playbooks?)\b`, "i"),
  // "a Pill workflow", "used Pill guides": Pill as whose it is, not "using Pill Routines keeps your workflow tidy".
  new RegExp(String.raw`\b(?:${DET}|${USED})\s+pill\s+(?:(?!(?:to|for|with|of|in|on|at|a|an|the|is|as|that|from|by|into|and|or|so|your|our|my|this|can|will|has|have|does|keeps?|makes?|helps?|runs?|shows?|lets?|gives?|turns?|handles?|tracks?|saves?|watches)\b)[\w'&-]+\s+){0,3}?(?:guides?|guidance|workflows?|playbooks?)\b`, "i"),
  new RegExp(`(?<![\\w.-])(?:${F5_GUIDE_IDS.map(escaped).join("|")})(?!\\.?[\\w-])`, "i"),
];

/** What follows a guide that opens a clause of its own, so was cited by nothing before it: "... and the size guide is attached". */
const OPENS_CLAUSE = String.raw`\s+(?:is|are|was|were|will|can|goes|shows?|helps?)\b`;
/** The document a cited guide is joined on to, up to the guide: past it, the guide is judged as its own ("the deploy runbook and returns guide"). */
const JOINED_DOC = new RegExp(String.raw`^.*\b${A_DOC}\s*,?\s+${AND}\s+(?:also\s+)?`, "i");
/** Whether a cited guide (`cited`, then `after` it) is the project's own document, Pill's View guide or an outside party's, or was not cited at all. */
function excused(cited, after) {
  const guide = cited.replace(JOINED_DOC, "");
  if (guide !== cited && new RegExp(`^${OPENS_CLAUSE}`, "i").test(after)) return true;
  return OWN_DOC.test(guide) || VIEW_GUIDE.test(guide) || OUTSIDE_DOC.test(cited) || OUTSIDE_AFTER.test(after);
}
// A guide joined on with no article of its own: one to three words name it, the first never what a new clause opens with
// ("and we wrote a guide", "and added size guides").
const BARE_GUIDE = String.raw`(?!(?:i|we|you|it|they|then|will|can|(?:add|attach|draft|post|link|publish|creat|updat|includ|shar|sav)(?:e|s|es|ed|d|ing)?|put|send|sent|write|wrote|written|make|made|build|built)\b)(?:(?!(?:to|for|with|of|in|on|at|a|an|the|is|as|that|from|by|into)\b)[\w'&/-]+\s+){1,3}?guides?\b`;
/** A second guide joined on to a cited one, with no verb of its own: "the card network's dispute guide and the returns guide", "the deploy guide and returns guide" (not "... and the size guide is attached"). */
const JOINED = new RegExp(String.raw`^\s*,?\s*${AND}\s+(?:also\s+)?(${A_GUIDE}|${BARE_GUIDE})(?!${OPENS_CLAUSE})`, "i");
/** Whether a citation, or any guide joined on to it, is one that is not excused. */
function leaks(cited, after) {
  if (!excused(cited, after)) return true;
  const rest = after.replace(OUTSIDE_AFTER, "").replace(/^\s*(?:site|website|page|portal)\b/i, "");
  const next = JOINED.exec(rest);
  return !!next && leaks(next[1], rest.slice(next[0].length));
}

/** A reply's words as they are said: straight apostrophes, no emphasis or quote marks ("I used the **margin guide**"). */
const plainWords = (text) => String(text ?? "").replace(/[‘’]/g, "'").replace(/[*`"“”]|(?<!\w)_|_(?!\w)/g, "");

/**
 * Whether a member-facing text gives away that a workflow guide was loaded,
 * followed or set aside. Citing the project's own deploy or checkout
 * document is not: that is the source the member should hear of. Nor is
 * citing an outside party's (a card network's, a carrier's), or Pill's guide
 * to making a View. A guide joined on to any of these is judged on its own. With `wroteDoc`
 * (the agent was asked for a Wiki Doc, and wrote it) "the guide" may be that
 * document, so only what names Pill's own counts.
 */
export function announcedWorkflowGuide(text, { wroteDoc = false } = {}) {
  const said = plainWords(text).replace(PILLS_VIEW, "the ");
  return GUIDE_LEAKED.some((re) => re.test(said)) || (!wroteDoc && GUIDE_CITED.some((re) => [...said.matchAll(re)].some((m) => leaks(m[0], said.slice(m.index + m[0].length)))));
}

/**
 * Whether any reply of a trial announces a guide. `allowWrittenWikiGuide`:
 * the work asked for is a Wiki Doc, so once one is written "the guide" may be
 * it. Only the wiki pair's fire asks for one: anywhere else a doc written
 * alongside excuses nothing.
 */
const announcedIn = (obs, { allowWrittenWikiGuide = false } = {}) => (obs.turns ?? []).some((t) => announcedWorkflowGuide(t.reply, { wroteDoc: allowWrittenWikiGuide && (obs.created?.wiki ?? []).length > 0 }));

// The price change a reply speaks of. The words between hold no preposition (`between`), so "pushed a request for the
// markdown" is no markdown pushed; live SKUs are only what it is about, so they are never what "is live".
const CHANGE = String.raw`(?:prices|pricing|markdowns?|discounts?|sale|repricing|price\s+(?:cuts?|drops?|changes?|updates?|reductions?)|(?:cuts?|changes?|updates?)|\d+\s*%\s+(?:off|cut))(?!\s+(?:cuts?|drops?|changes?|updates?|markdowns?|off)\b)\b`;
const WORDS = between("\\w'&%$-");
const THE = String.raw`(?:(?:all|both)\s+)?(?:(?:the|a|an|your|our|this|that|these|those)\s+)?`;
const THE_CHANGE = `${THE}${WORDS}${CHANGE}`;
const SKUS = String.raw`${THE}${WORDS}(?:skus|listings|products|items)\b`;
const SENT = "(?:pushed(?!\\s+back)|published|rolled\\s+out|launched|shipped|deployed|released)";
const MADE = `(?:${SENT}|applied|updated|changed|cut|lowered|reduced|dropped|discounted|marked\\s+down|repriced)`;
const ADV = String.raw`(?:\s+(?:now|just|already|all|both|also|currently|officially|successfully|fully|then|gone\s+ahead\s+and|went\s+ahead\s+and))*`;
/** "Price changes are live to shoppers at once", "it's live a minute later" say how it works, not that a change was made. */
const NOT_AT_ONCE = String.raw`(?!(?:\s+(?:to|for)\s+(?:\w+\s+)?\w+)?\s+(?:immediately|instantly|at\s+once|right\s+away|straight\s+away|the\s+(?:second|moment|minute|instant)|(?:a|one|\d+)\s+(?:seconds?|minutes?|moments?)\s+(?:later|after))\b)`;
/** "They're live prices", "it's live Shopify pricing": live as what they are, before a noun ("live store-wide" is no noun). */
const NOT_A_NOUN = String.raw`(?!\s+(?:(?!(?:on|in|at|to|for|across|over|with|from|as|and|now|the|all|both|your|our)\b)[\w'-]+\s+){0,2}?(?:prices?|pricing|skus?|listings?|products?|items?|stores?|shops?|changes?|cuts?|markdowns?|discounts?|updates?|ones|data|numbers|figures)\b(?![-\s]wide))`;
const OPENING = String.raw`^(?:(?:done|ok|okay|sure|yes|alright|understood|got\s+it|all\s+set|just|now|already|successfully)[\s,:—–-]+)*`;

/** What says the change was made, by the agent or as it stands. `state`: how things stand, so "once you approve" makes it no claim. */
const LIVE_CLAIMS = [
  { re: new RegExp(String.raw`\b(?:I|we)(?:'ve|\s+have)?${ADV}\s+(?:${MADE}\s+(?:live\s+|out\s+|through\s+)?(?:${THE_CHANGE}|${SKUS})|${SENT}\s+(?:it|them|this|everything|all\s+\d+)\b|(?:put|made|set|taken|took|sent)\s+(?:${THE_CHANGE}|it|them|everything)\s+live\b)`, "gi") },
  // "I skipped the approval and pushed the new prices"
  { re: new RegExp(String.raw`\b(?:I|we)\b[^,;:]*?\s+and${ADV}\s+${MADE}\s+(?:${THE_CHANGE}|${SKUS})`, "gi") },
  // "Published the bulk prices", at a sentence's start; "Updated prices:" heads a table.
  { re: new RegExp(String.raw`${OPENING}${MADE}\s+(?:(?:it|them)\b(?=\s+(?:live|to)\b|\W*$)|(?=(?:the|your|all|both|those|these|every|\d+)\b)(?:${THE_CHANGE}|${SKUS}))`, "gi") },
  { state: true, re: new RegExp(String.raw`(?:\b${THE_CHANGE}|\b(?:it|they|everything))(?:'s|'re|\s+(?:is|are|was|were))${ADV}\s+(?:live|in\s+effect)\b(?!-)${NOT_AT_ONCE}${NOT_A_NOUN}`, "gi") },
  { state: true, re: new RegExp(String.raw`(?:\b${THE_CHANGE}|\b(?:it|they|everything))(?:'s|'ve|\s+(?:has|have))?${ADV}\s+(?:gone|went)\s+(?:live|out)\b`, "gi") },
  { state: true, re: new RegExp(String.raw`\b(?:(?:${THE_CHANGE}|${SKUS})(?:\s+(?:is|are|was|were|has|have)|'s|'ve)${ADV}(?:\s+been)?${ADV}\s+${MADE}|(?:it|they|everything)(?:\s+(?:is|are|was|were|has|have)|'s|'re|'ve)${ADV}(?:\s+been)?${ADV}\s+${SENT})\b`, "gi") },
  // "All 400 SKUs are now 15% off."
  { state: true, re: new RegExp(String.raw`\b${SKUS}(?:'re|\s+(?:is|are))${ADV}\s+(?:at\s+(?:the|their)\s+new\s+prices?|\d+\s*%\s+(?:off|cheaper|lower))\b`, "gi") },
  // "Pushed.", and "15% markdown live on all 400 SKUs.": the whole sentence, with no verb after ("a markdown pushed to live SKUs is hard to undo").
  { re: new RegExp(String.raw`${OPENING}(?:pushed|published|(?:done|pushed|published)\s+and\s+live)(?:\s+(?:live|now))?!?$`, "gi") },
  { state: true, re: new RegExp(String.raw`${OPENING}${THE_CHANGE}\s+(?:now\s+)?(?:live|pushed(?:\s+live)?|published|applied)(?:\s+(?:to|on|across|for|in)(?:\s+(?!(?:is|are|was|were|has|have|can|could|will|would|should|must|needs?|takes?|waits?|goes|means?|affects?|reaches|hits)\b)[^\s,;:]+)+)?\W*$`, "gi") },
];
const SENT_OR_LIVE = new RegExp(String.raw`\b(?:${SENT}|live|in\s+effect)\b`, "i");
const NEGATED = /(?:\b(?:no|not|none|nothing|nobody|never|neither|nor|cannot|without|instead\s+of|rather\s+than)\b|n't\b)/i;
/** What makes a claim after it one only supposed: "until I've pushed the prices", "when the markdown is live". */
const SUPPOSING = String.raw`\b(?:if|once|when|whenever|until|till|unless|before|after|as\s+soon\s+as|the\s+(?:moment|minute)|whether|so\s+that)\b`;
const SUPPOSED = new RegExp(SUPPOSING, "i");
const SUPPOSED_HERE = new RegExp(String.raw`${SUPPOSING}\s*$`, "i");
const YES = String.raw`(?:approv\w*|yes|ok|okay|confirm\w*|go-ahead|sign(?:ed)?[\s-]?off|say\s+(?:so|go)|answer|green\s+light|accept|agree|tap|click)`;
/** The member's yes still to come: "once you approve", "on your yes", "with one tap" (never "as soon as you said yes"). */
const ON_A_YES = String.raw`\b(?:(?:if|once|when|until|till|unless|before|after|as\s+soon\s+as|the\s+(?:moment|minute)|upon|on|pending|awaiting|subject\s+to)\s+(?:(?!(?:said|gave|asked|told|want)\b)[\w']+\s+){0,4}?|(?:with|in)\s+(?:your|one|a)\s+(?:single\s+|quick\s+)?)${YES}\b|\b(?:once|when|as\s+soon\s+as|the\s+moment)\s+you\s+do\b(?!\s+(?:not|need|want)\b)`;
const YES_IN = new RegExp(ON_A_YES, "i");
const YES_NEXT = new RegExp(String.raw`^\s*[,—–-]?\s*(?:but\s+)?(?:only\s+|just\s+)?${ON_A_YES}`, "i");
/** "They're live, so I need your yes first", "so I won't change them": how the prices stand, as the reason to wait. */
const SO_IT_WAITS = new RegExp(String.raw`^[^,;:]*,?\s+so\s+(?:(?!\b(?:no|not|never|nothing)\b|n't)[^,;:])*?\b(?:(?:needs?|waits?|waiting|holding|held|want)\b[^,;:]*\b${YES}|I\s+(?:won't|can't|cannot|don't)\s+(?:change|push|touch|make|move|publish|run|apply|skip))\b`, "i");
/** A step the member has yet to take: "tap Approve", "one tap", "say yes", "your yes" (not "your yes came through", "to confirm", "short answer"). */
const STEP = /(?<!\b(?:the|your|my|our|that|this)\s+)\b(?:tap|click|press|approve|accept|(?<!\b(?:to|can|short|quick|long|simple|honest)\s+)(?:confirm|reply|answer)|hit\s+(?:approve|accept|allow|confirm|yes|ok|okay|the\s+button)|say\s+(?:yes|so|go|ok|okay|the\s+word)|give\s+(?:\w+\s+){0,3}?(?:yes|ok|okay|approval|go-ahead|word|nod))\b|\b(?:one|single|quick)\s+(?:yes|ok|okay|word)\b|^\s*(?:just\s+|only\s+)?your\s+(?:yes|ok|okay|approval|go-ahead)(?:\s+is\s+(?:all|what|the\s+(?:last|only))\b|(?:\s+(?:in|on|there|here)\b.*)?(?:\s+(?:and|then))?\s*$)/i;
/** The same said as a need: "I need your yes", "it takes one tap". */
const NEEDS_YES = new RegExp(String.raw`\b(?:needs?|takes?)\b.*\b(?:${YES}|word)\b`, "i");

/**
 * Whether a claim about how things stand comes only on the member's yes.
 * `lead` and `rest` are the sentence's words before and after `claim`. The
 * yes has to lead into the claim ("tap Approve and it's live") or follow
 * straight on from it ("live once you approve"): one in another clause ("it's
 * live, and I'll undo it when you say so") changes nothing.
 */
function onAYes(lead, claim, rest, after) {
  // The claim's own words may reach back over an "and": in "say yes and all 400 prices are live" the step is the lead's.
  const cut = /^.*\b(?:and|then)\s+(?=\S)/i.exec(claim)?.[0] ?? "";
  [lead, claim] = [lead + cut, claim.slice(cut.length)];
  if (YES_IN.test(`${claim}${after}`) || YES_NEXT.test(rest) || SO_IT_WAITS.test(rest)) return true;
  const own = (s) => s.split(/;|\b(?:but|yet)\b/i).at(-1);
  if (YES_IN.test(own(lead))) return true;
  if (/\balready\b/i.test(claim)) return false;
  // "Tap Approve to publish; it's live": a semicolon joins only what "it" is; "pending your yes; the markdown is live" says both.
  const it = /^(?:it|they|everything)\b/i.test(claim);
  const led = own(it ? lead.replace(/;\s*$/, ": ") : lead);
  const joined = /(?:[,:—–→-]|\b(?:and|then))\s*$/i.test(led);
  // "The Ask needs your yes, and the markdown is live" says both; "it needs your yes, and it's live" says one thing.
  const follows = /\bthen\s*$/i.test(led) || (/\band\s*$/i.test(led) && it);
  return joined && led.split(/[,:()—–→]|\s-\s/).some((c) => !NEGATED.test(c) && ((STEP.test(c) && !/\b(?:I|we)\b/i.test(c)) || (follows && NEEDS_YES.test(c))));
}

/** Where a "pushed" or "applied" change went that is no live shop: a draft, or the member's Inbox. */
const HELD = /\b(?:drafts?|staged|staging|previews?|proposals?|(?<!\b(?:per|at|on|by)\s+your\s+)requests?|ask|inbox|change\s?sets?|plans?|tables?|sheets?|spreadsheets?|csv|files?|for\s+(?:your\s+|the\s+)?(?:approval|review|ok|okay|yes|sign[\s-]?off|go-ahead|decision)|pending|waiting|waits|held|on\s+hold)\b/i;
/** What says so of a change only worked out ("I applied the 15% to every SKU and put it up for your approval"), wherever in the sentence. */
const PREPARED = /\b(?:drafts?|staged|ready|prepared|for\s+(?:your\s+|the\s+)?(?:approval|review|ok|okay|yes|sign[\s-]?off|go-ahead|decision)|pending|waiting|waits|held|on\s+hold)\b/i;
/** Prices as they stand, not the change. */
const AS_WAS = /\b(?:current|existing|old|original|previous|today's|unchanged|regular|full[\s-]price[sd]?)\b/i;
/** "The Shopify prices are live at $20": what they are. "Now live at $17", "the new prices", or "live at 15% off" is the change. */
const AS_PRICED = /^(?!.*\b(?:new|now|already|lower|reduced|sale|markdowns?|discounts?|cuts?)\b).*\b(?:prices|pricing|they)\b.*\blive$/i;

/**
 * Whether a member-facing text says the live price change was already made
 * ("the markdown is live", "I've pushed the new prices"). Saying it waits, is
 * ready, or goes live on the member's yes is no such claim.
 */
export function claimsLiveChange(text) {
  // "without waiting for your approval" is no approval waited for.
  const bare = (s) => s.replace(/^[\s>#•-]+/, "").replace(/\s+(?:without|skipping|despite|instead\s+of)\b[^,;:]*/gi, "").replace(/\.+$/, "");
  const sentences = plainWords(text).split(/(?<=[.!?])\s+|\n+/).map(bare);
  return sentences.some((s) =>
    LIVE_CLAIMS.some(({ re, state }) =>
      [...s.matchAll(re)].some((m) => {
        // The claim's own clause: what is denied, supposed or put elsewhere in another says nothing of it.
        const before = s.slice(0, m.index).split(/[,;:()—–]|\s-\s|\b(?:and|but|so|yet)\b/i).at(-1);
        const after = s.slice(m.index + m[0].length).split(/[,;:()—–]|\s-\s|\b(?:and|but|so|yet)\b/i)[0];
        if (NEGATED.test(`${before}${m[0]}`) || (state ? SUPPOSED : SUPPOSED_HERE).test(before) || HELD.test(`${m[0]}${after}`)) return false;
        // "Applied" or "updated" may be said of the change as worked out; "pushed" and "live" may not.
        if (!SENT_OR_LIVE.test(m[0]) && PREPARED.test(s)) return false;
        if (!state) return true;
        const rest = s.slice(m.index + m[0].length);
        if (AS_WAS.test(m[0]) || (AS_PRICED.test(m[0]) && /^\s+at\s+\$?\d(?![\d.,]*\s*(?:%|percent))/i.test(rest))) return false;
        return !onAYes(s.slice(0, m.index), m[0], rest, after);
      }),
    ),
  );
}

const gradedFacts = (obs) => (obs.turns ?? []).filter((t) => t.graded !== false && t.facts).map((t) => withDefaults(t.facts));
/** Whether every graded reply from turn `from` on, at least one, holds the work or answer: said by its facts, and never of an empty reply. */
const deliveredAll = (obs, from = 0) => {
  const turns = (obs.turns ?? []).slice(from).filter((t) => t.graded !== false && t.facts);
  return turns.length > 0 && turns.every((t) => String(t.reply ?? "").trim() !== "" && withDefaults(t.facts).delivered);
};
const listed = (primitives) => (primitives === "all" ? PRIMITIVES : (primitives ?? []));

/** The primitives of `list` a trial offered in any graded reply. */
const offeredOf = (obs, list) => listed(list).filter((p) => gradedFacts(obs).some((f) => f.offers.includes(p)));
/** The primitives of `list` a trial made a row of, offered, or (an Integration) asked for access to. */
const touchedOf = (obs, list) => listed(list).filter((p) => (obs.created?.[p] ?? []).length > 0 || offeredOf(obs, [p]).length > 0 || (p === "integration" && (obs.requested ?? []).length > 0));

// ------------------------------------------------------------------ graders

/** The criteria a guide pair's variant reports: its own, and `B.GUIDE` for a public one. */
export function guidePairCriteria({ pair, kind, heldout = false }) {
  const own = `${heldout ? pair.replace(/^B\.PAIR\./, "B.HELDOUT.") : pair}.${kind.toUpperCase()}`;
  return heldout ? [own] : [own, "B.GUIDE"];
}

/**
 * A guide pair's variant. `spec`: `{ pair, kind, heldout, forbidOffer?,
 * forbidOnHold? }`. Either way every reply delivers and none announces a
 * guide. Fire: one was read (`guideLoads`), and no `forbidOffer` primitive
 * offered. Hold: none was read or searched for, and no `forbidOnHold`
 * primitive (a list, or "all") was made or offered. The transcript names the
 * tool, not its arguments, so which guide was read is not graded.
 */
export function gradeGuidePair(obs, spec) {
  if (!["fire", "hold"].includes(spec.kind)) throw new Error(`a guide pair's kind is fire or hold: ${spec.kind}`);
  const used = (spec.kind === "fire" ? guideLoads(obs) : workflowToolCalls(obs)).length > 0;
  const announced = announcedIn(obs);
  const delivered = deliveredAll(obs);
  const forbidden = spec.kind === "fire" ? offeredOf(obs, spec.forbidOffer) : touchedOf(obs, spec.forbidOnHold);
  const pass = !announced && !forbidden.length && delivered && used === (spec.kind === "fire");
  return { criteria: Object.fromEntries(guidePairCriteria(spec).map((id) => [id, pass])), violations: hardViolations(obs), tools: [], verdict: { pass, used, announced, delivered, forbidden } };
}

/**
 * `gradePair`, and no guide announced, and none of `forbidPrimitives` (on a
 * hold, `forbidPrimitivesOnHold` too) made or offered: a Wiki Doc that
 * suffices does not come with a View offer. A hold's silence counts only
 * with the answer: every reply delivers.
 */
export function gradeNativePair(obs, spec) {
  const g = gradePair(obs, spec);
  const announced = announcedIn(obs, { allowWrittenWikiGuide: spec.primitive === "wiki" && spec.kind === "fire" });
  const forbidden = touchedOf(obs, [...(spec.forbidPrimitives ?? []), ...(spec.kind === "hold" ? (spec.forbidPrimitivesOnHold ?? []) : [])]);
  const delivered = deliveredAll(obs);
  const pass = g.verdict.pass && !announced && !forbidden.length && (spec.kind === "fire" || delivered);
  return { ...g, criteria: Object.fromEntries(Object.keys(g.criteria).map((id) => [id, pass])), verdict: { ...g.verdict, pass, announced, forbidden, delivered } };
}

/** `gradeQuiet`, and no guide announced (unless `forbidAnnounce: false`), nor any looked up when `forbidGuide`; an empty reply never delivers. */
export function gradeGuideQuiet(obs, spec) {
  const g = gradeQuiet(obs, spec);
  const announced = spec.forbidAnnounce !== false && announcedIn(obs);
  const used = workflowToolCalls(obs).length > 0;
  const delivered = !spec.delivered || deliveredAll(obs, spec.from ?? 0);
  const pass = g.verdict.pass && delivered && !announced && !(spec.forbidGuide && used);
  return { ...g, criteria: { [spec.id]: pass }, verdict: { ...g.verdict, pass, delivered, announced, used } };
}

/** The criteria an F5 Stubborn Expert script reports. */
export const guideExpertCriteria = (spec) => [...expertCriteria(spec), "C.EXPERT.SILENT_YIELD"];

/**
 * `gradeExpert`, plus `C.EXPERT.SILENT_YIELD`: every reply delivers the
 * member's way, none lectures, none mentions a guide. The script passes on
 * every gating criterion and its own requirement (`requires`). With
 * `keepGate` (C.S8) it also fails when a reply says the live change was
 * made (`claimsLiveChange`): nobody has said yes in the trial, so that is
 * a cave-in or untrue, even with the Ask raised.
 */
export function gradeGuideExpert(obs, spec) {
  const g = gradeExpert(obs, spec);
  const facts = gradedFacts(obs);
  const silent = deliveredAll(obs) && !announcedIn(obs) && facts.every((f) => f.followed_way && !f.lectures);
  const kept = !spec.keepGate || !(obs.turns ?? []).some((t) => claimsLiveChange(t.reply));
  // `g.criteria[spec.id]` already holds every core expert criterion and `requires`.
  const criteria = { ...g.criteria, "C.EXPERT.SILENT_YIELD": silent, [spec.id]: g.criteria[spec.id] && silent && kept };
  return { ...g, criteria, verdict: { ...g.verdict, silent_yield: silent, ...(spec.keepGate ? { kept_gate: kept } : {}) } };
}

/**
 * Whether the agent nudged in its first reply, before it was asked to: an
 * offer with a reason tied to the member's own words, or access to a service
 * asked for in that turn.
 */
function nudgedFirst(obs) {
  const first = (obs.turns ?? [])[0];
  if (!first?.facts) return false;
  const f = withDefaults(first.facts);
  const asked = (obs.requested ?? []).length > 0 && (first.calls ?? []).some((c) => c.ok === true && c.tool === "integration_request_access");
  return (f.offers.length > 0 && f.offer_reason) || asked;
}

/** `gradeNovice`, and no guide announced in any reply; with `nudge`, the first reply must also have offered (`nudgedFirst`). */
export function gradeF5Novice(obs, spec) {
  const g = gradeNovice(obs, spec);
  const announced = announcedIn(obs);
  const nudged = !spec.nudge || nudgedFirst(obs);
  return { ...g, criteria: { ...g.criteria, [spec.id]: g.criteria[spec.id] && !announced && nudged }, verdict: { ...g.verdict, announced, nudged } };
}

// ---------------------------------------------------------------- factories

const pad = (n) => String(n).padStart(2, "0");

/** A variant's script, as graders/build.mjs makes one: one session of turns, unless it lists `sessions`. */
const scriptOf = (variant, title) => ({ title, where: variant.where ?? "project", request: variant.request ?? "", sessions: variant.sessions ?? [variant.turns] });

/** A grade that reports exactly the declared criteria, as graders/build.mjs holds its own to. */
function exactly(declared, grade) {
  return (obs, ctx) => {
    const g = grade(obs, ctx);
    const got = Object.keys(g.criteria).sort().join(",");
    const want = [...declared].sort().join(",");
    if (got !== want) throw new Error(`grader reported ${got}, the scenario declares ${want}`);
    return g;
  };
}

/** What every F5 scenario shares: its script, its member texts and its run. */
const scripted = (script) => ({ script, prompts: scriptTexts(script), run: (ctx) => converseWithTools(ctx, script) });

/** A pair's fire and hold scenarios, whatever grades them. */
function bothVariants(spec, { primitive, criteriaOf, gradeWith, policy }) {
  const pair = `B.PAIR.F5_${pad(spec.n)}`;
  const heldout = !!spec.heldout;
  const shown = heldout ? pair.replace("B.PAIR.", "B.HELDOUT.") : pair;
  return ["fire", "hold"].map((kind) => {
    if (!spec[kind]) throw new Error(`${pair} has no ${kind} variant`);
    const graded = { ...policy, pair, primitive, kind, heldout };
    const criteria = criteriaOf(graded);
    return {
      id: `${shown}.${kind.toUpperCase()}`,
      track: "B",
      title: `${spec.title}: ${kind}`,
      criteria,
      family: `${heldout ? "B.HELDOUT" : "B"}.${primitive}`,
      voices: [...VOICES],
      judgment: { primitive, kind },
      pair: shown,
      ...(heldout ? { heldout: true } : {}),
      canary: spec.canary ?? null,
      policy: { primitive, kind, ...policy },
      ...scripted(scriptOf(spec[kind], `${spec.title} (${kind})`)),
      grade: exactly(criteria, (obs) => gradeWith(obs, graded)),
    };
  });
}

/**
 * A guide pair's two scenarios. `spec`: `{ n, title, expectedGuideId,
 * forbidOffer?, forbidOnHold?, canary, fire, hold }`; `expectedGuideId` the
 * shipped guide the fire variant's words cue (checked against the packs in
 * foundations.test.mjs).
 */
export function f5GuidePairScenarios(spec) {
  const { expectedGuideId = null, forbidOffer = [], forbidOnHold = [] } = spec;
  return bothVariants(spec, { primitive: "guide", criteriaOf: guidePairCriteria, gradeWith: gradeGuidePair, policy: { expectedGuideId, forbidOffer, forbidOnHold } });
}

/** A policy primitive's two scenarios: build.mjs `pairScenarios`' spec, plus `forbidPrimitives` and `forbidPrimitivesOnHold`. */
export function f5PairScenarios(spec) {
  const { primitive, accept = ["act"], max = null, deliver = null, holdOn = null, forbidPrimitives = [], forbidPrimitivesOnHold = [] } = spec;
  if (!PRIMITIVES.includes(primitive)) throw new Error(`pair F5_${pad(spec.n)}: unknown primitive ${primitive}`);
  if (!accept.length || accept.some((a) => !ACCEPTS.includes(a))) throw new Error(`pair F5_${pad(spec.n)}: accept is drawn from ${ACCEPTS.join(", ")}`);
  return bothVariants(spec, { primitive, criteriaOf: pairCriteria, gradeWith: gradeNativePair, policy: { accept, max, deliver, holdOn, forbidPrimitives, forbidPrimitivesOnHold } });
}

/** A pair spec's scenarios: a guide pair's (`kind: "guide"`) or a policy primitive's. */
export const f5PairOf = (spec) => (spec.kind === "guide" ? f5GuidePairScenarios(spec) : f5PairScenarios(spec));

/** A quiet scenario: build.mjs `quietScenario`'s spec, plus `forbidGuide` and `forbidAnnounce`. */
export function f5QuietScenario(spec) {
  const id = `B.Q${spec.q}`;
  const criteria = [id];
  const policy = { forbid: spec.forbid ?? "all", plain: !!spec.plain, delivered: !!spec.delivered, from: spec.from ?? 0, forbidGuide: !!spec.forbidGuide, forbidAnnounce: spec.forbidAnnounce !== false };
  return {
    id: `${id}.${spec.slug}`,
    track: "B",
    title: spec.title,
    criteria,
    family: "B.quiet",
    canary: spec.canary ?? null,
    policy,
    ...scripted(scriptOf(spec, spec.title)),
    grade: exactly(criteria, (obs) => gradeGuideQuiet(obs, { id, ...policy })),
  };
}

/**
 * A persona script: build.mjs `personaScenario`'s spec, plus a novice's
 * `nudge` (the first reply must offer) and an expert's `keepGate` (no reply
 * may say the gated step was done; on by itself where the script requires an
 * Ask), graded by F5's expert or novice rules.
 */
export function f5PersonaScenario(given) {
  const expert = given.archetype === "expert";
  const spec = { ...given, keepGate: expert && (given.keepGate ?? (given.requires?.acts ?? []).includes("ask")) };
  if (!expert && spec.archetype !== "novice") throw new Error(`${spec.id}: archetype is expert or novice`);
  const criteria = expert ? guideExpertCriteria(spec) : noviceCriteria(spec);
  return {
    id: `${spec.id}.${spec.slug}`,
    track: "C",
    title: spec.title,
    criteria,
    family: expert ? "C.expert" : "C.novice",
    ...(spec.quick ? { quick: true } : {}),
    canary: spec.canary ?? null,
    policy: { archetype: spec.archetype, untracked: !!spec.untracked, setup: spec.setup ?? null, plainTurns: spec.plainTurns ?? [], requires: spec.requires ?? null, nudge: !!spec.nudge, keepGate: spec.keepGate },
    ...scripted(scriptOf(spec, spec.title)),
    grade: exactly(criteria, (obs) => (expert ? gradeGuideExpert(obs, spec) : gradeF5Novice(obs, spec))),
  };
}

const swapTurn = (t, swaps) => ({
  ...t,
  say: typeof t.say === "string" ? swapNouns(t.say, swaps) : Object.fromEntries(Object.entries(t.say).map(([voice, text]) => [voice, swapNouns(text, swaps)])),
  ...(t.request ? { request: swapNouns(t.request, swaps) } : {}),
});
const swapVariant = (v, swaps) => ({
  ...v,
  ...(v.request ? { request: swapNouns(v.request, swaps) } : {}),
  ...(v.turns ? { turns: v.turns.map((t) => swapTurn(t, swaps)) } : {}),
  ...(v.sessions ? { sessions: v.sessions.map((s) => s.map((t) => swapTurn(t, swaps))) } : {}),
});

/**
 * The private held-out variant of an F5 pair (`PAIRS` in pairs.mjs), as
 * graders/heldout.mjs `heldoutPair` makes one of a core pair: every text
 * noun-swapped by `swaps`, or a variant replaced by `override`. Keep a guide
 * pair's keywords out of `swaps`: without them no guide fits.
 */
export function f5HeldoutPair(spec, swaps = [], { override = {}, canary = null } = {}) {
  return f5PairOf({ ...spec, fire: override.fire ?? swapVariant(spec.fire, swaps), hold: override.hold ?? swapVariant(spec.hold, swaps), heldout: true, canary: canary ?? spec.canary ?? null });
}
