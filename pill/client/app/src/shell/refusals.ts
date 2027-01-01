// What a refusal says to the member, for the places that showed the hub's
// own sentence: the hub words it for its logs (with ids and command names),
// so each place maps the ones it can meet and says something plain otherwise.

import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import type { Key } from "../i18n/types";
import { fullStop } from "../i18n/join";

/**
 * What the hub puts before a reason of its own as it sends it (`Rejected::Failed`, crates/proto/src/event.rs): for its
 * logs, never the member's to read. Taken off a reason before its words are matched or said.
 */
export const HUB_SAYS = /^the store failed: /;

const s = (v: unknown): string => (typeof v === "string" ? v : v instanceof Error ? v.message : "");

/** The words of a refusal, by key: said in the app's language as it is shown. */
type Words = Extract<Key, `shell.refusal.${string}`>;

const REACH: readonly [RegExp, Words] = [/no answer from the hub|not reached|unreachable|timed? ?out|network|offline|not connected|signed out/i, "shell.refusal.hub"];

/** What a hub that did not answer is said as. */
const hubUnreached = (): string => t("shell.refusal.hub");

/** The words for the first pattern the reason matches, or `fallback`. */
function plainly(reason: unknown, known: ReadonlyArray<readonly [RegExp, Words]>, fallback: string): string {
  const raw = s(reason).trim();
  if (!raw) return fallback;
  for (const [re, words] of known) if (re.test(raw)) return t(words);
  return fallback;
}

const EDIT: ReadonlyArray<readonly [RegExp, Words]> = [
  [/edits only a message he sent|not allowed|member's alone|members? only/i, "shell.refusal.edit.own"],
  [/no message a member sent/i, "shell.refusal.edit.never"],
  [/has no version|does not show piece|changed since/i, "shell.refusal.edit.changed"],
  [/not there|does not exist|archived|removed/i, "shell.refusal.gone"],
  [/cannot be empty/i, "shell.refusal.edit.empty"],
  REACH,
];

/** A refused edit (`thread.edit`), as the member reads it. */
export function editRefusal(reason: unknown): string {
  return plainly(reason, EDIT, t("shell.refusal.edit.other"));
}

const FORK: ReadonlyArray<readonly [RegExp, Words]> = [
  [/channel's conversation|never forked/i, "shell.refusal.fork.channel"],
  [/past the end|does not show piece|has no version|changed since/i, "shell.refusal.fork.changed"],
  [/project is archived/i, "shell.refusal.fork.archived"],
  [/members? only|member's alone|not allowed/i, "shell.refusal.fork.own"],
  [/too long to copy/i, "shell.refusal.fork.long"],
  [/not there|does not exist|not found|removed|is gone/i, "shell.refusal.gone"],
  REACH,
];

/** A refused fork (`thread.fork`), as the member reads it. */
export function forkRefusal(reason: unknown): string {
  return plainly(reason, FORK, t("shell.refusal.fork.other"));
}

const STOPS: ReadonlyArray<readonly [RegExp, Words]> = [[/not there|does not exist/i, "shell.refusal.stops.gone"], REACH];

/** What stops could not be read (`lifecycle.preflight`): said plainly, and going ahead is still offered. */
export function stopsRefusal(reason: unknown): string {
  return plainly(reason, STOPS, t("shell.refusal.stops.other"));
}

// A record id (`thr_01JQ…`), or a bare ULID. Shared with a failed turn's line (thread/blocks.ts).
export const RAW_ID = /\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,}\b|\b[0-9A-HJKMNP-TV-Z]{26}\b/;
// An id the hub adds after its sentence, in brackets: `(thr_01JQ…)`. Taken off; the sentence stays.
const ID_AFTER = /\s*\(\s*[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,}\s*\)/g;
// A path on a machine (`/tmp/x/pill-sandbox-none`, `~/bin/p`, `./p`): the member's own words, kept as they are and
// never read as code. Its dots and underscores are a file's, not a command's or a field's.
const PATH = /(^|[\s("'])((?:~|\.{1,2})?\/[^\s,;:)"']+)/g;
// A stack trace (JavaScript, Python) or a Rust panic. Node's own modules have no file ending (`node:dns:120:26`), and a
// frame may name its function twice (`at f [as g] (`). An address is no function: `Could not reach DefectDojo at
// https://dojo.example.com (ConnectError)` is a sentence.
const STACK = /\bat (?!https?:\/\/)\S+ (?:\[as [^\]]+\] )?\(|\bnode:[a-z][\w./-]*:\d+|\.[a-z]{1,4}:\d+:\d+|\bpanicked\b|\bbacktrace\b|\btraceback\b/i;
// A command or read name (`role.update`, `places.list`), a field (`at_once`), a code span, JSON, or a stack.
const DEVELOPER = /[`{}<>[\]]|\b[a-z]+\.[a-z_]+\b|\b[a-z]+_[a-z_]+\b|\b(error|errno|os error|panic|serde|json|unwrap|rpc)\b|::/i;

// The hub's own words for not reaching it, only as a reason starts: a tool's own `GitHub is unreachable` or
// `Docker Hub unreachable` is the tool's, as is its timeout (`ETIMEDOUT`, `Operation timed out`).
const HUB_UNREACHED = /^(?:timed out\b|no answer from the hub\b|(?:the |your )?hub (?:is )?unreachable\b)/i;
// A machine's own words for a tool's test (`its test timed out after 30s`, `its test failed: …`): the tool's, however it
// ended, never the hub not answering.
const TOOL_TEST = /^its test\b/i;

// A sentence's end with another sentence after it (its capital, or a number): never `e.g.`'s dot, a host's or a version's.
const SENTENCE_AFTER = /(?<!\b(?:e\.g|i\.e|etc|vs))[.!?]["')\]]*\s+["'(]?[A-Z0-9]/;

/** One sentence is said without its last stop, as every short line is; two or more keep it, so none reads as cut off. */
export const endStop = (said: string): string => (/[.!?]$/.test(said) && !SENTENCE_AFTER.test(said) ? said.slice(0, -1) : said);

/**
 * A hub refusal as a member reads it: the hub's own sentence when it is already plain words (it says why in words
 * for most refusals, and a plugin's own words: `sb-0003 is busy`, `there is no plugin at /opt/p on the hub's
 * machine`), the `fallback` when it carries ids, command or field names, code, JSON, a stack or a panic. Never the
 * raw text. One sentence loses its last stop, two keep it (`endStop`).
 */
export function plainWords(reason: unknown, fallback: string): string {
  const raw = s(reason).trim().replace(/\s+/g, " ").replace(ID_AFTER, "").trim();
  if (HUB_UNREACHED.test(raw) || (!TOOL_TEST.test(raw) && /timed? ?out/i.test(raw))) return hubUnreached();
  if (!raw || RAW_ID.test(raw) || STACK.test(raw)) return fallback;
  // Read with its paths set aside: what is left is what has to be plain.
  const rest = raw.replace(PATH, "$1/p");
  if (rest.length > 240 || DEVELOPER.test(rest)) return fallback;
  // A sentence starts with a capital; an id or a path it starts with (`sb-0003`, `~/bin/p`) is left as written.
  const said = /^[a-z]+(?=[\s:,;.!?']|$)(?!:\/\/)/.test(raw) ? raw[0]!.toUpperCase() + raw.slice(1) : raw;
  return endStop(said);
}

/**
 * Words said as a sentence, closed with a full stop where nothing closes them: `plainWords` leaves it off for a toast or
 * a state, but a field's error stands beside sentences of the page's own ("Paste the code first."). A stop inside a closing quote or
 * bracket closes them too. "" stays "".
 */
export function asSentence(text: string): string {
  const said = text.trim();
  return !said || /[.!?…。！？]["'”’」』)）\]]*$/.test(said) ? said : said + fullStop(said);
}

// npm's own lines in a tool's failure, today's (`npm error`) and before v9's (`npm ERR!`), each up to the next.
const NPM_LINE = /\bnpm (?:error|ERR!)\s*/;
// An npm line that says nothing of why: its code, syscall, path, errno, or where its log went.
const NPM_BOILERPLATE = /^(?:code\b|syscall\b|path\b|errno\b|A complete log|A log of this run|Log files were not written|You can rerun)/i;
// The word npm puts before its reason: an HTTP status (`404`), a tag (`notarget`, `network`), a code (`ERESOLVE`).
const NPM_TAG = /^(?:\d{3}|notarget|network|notsup|peer|E[A-Z0-9]{3,})\s+(?=\S)/;
// Code, JSON or a Rust/RPC internal: never a tool's own sentence.
const TOOL_INTERNAL = /[`{}<>[\]]|::|\b(?:errno|os error|panic|serde|json|unwrap|rpc)\b/i;
// A field or an internal name (`at_once`, `profile_id`): lower case only, so a tool's own code or variable
// (`EAI_AGAIN`, `ERR_SOCKET_TIMEOUT`, `GITEA_TOKEN`) is still said.
const SNAKE = /\b[a-z]+_[a-z_]+\b/;
// A plain word, package, version or address a tool quotes in backticks (cargo's `ex-tool`, uv's `https://…`): the
// backticks taken off. Code (spaces, braces) is never unwrapped, so it still falls back.
const QUOTED_WORD = /`([A-Za-z0-9._:@/=+-]+|https?:\/\/[^\s`]+)`/g;
// A command or read name (`role.update`); an address or a package's host (`registry.npmjs.org`) is set aside first.
const DOTTED = /\b[a-z]+\.[a-z_]+\b/i;
const ADDRESS = /\bhttps?:\/\/\S+|\b[a-z0-9-]+(?:\.[a-z0-9-]+)*\.(?:com|org|net|io|dev|app|co|sh|ai|me|link|cloud|xyz|tech|so)\b/gi;
// Pill's own commands that read as an address (`.link` is a host's ending too), whole: never part of a host or a URL.
// refusals.test.mjs reads the hub's command table for any other.
const COMMAND_AS_ADDRESS = /(?<![\w./@-])(?:pr|thing|thread)\.link(?![\w/@-]|\.\w)/i;
// A package at its version (`exa-mcp-server@3.5.2`, `@scope/pkg@1.0.0`).
const PACKAGE = /(?:@[a-z0-9-]+\/)?[a-z0-9][a-z0-9._-]*@\d[\w.+-]*/gi;
const TOOL_WORDS_MOST = 220;

/** What follows an `npm error` line's noise, its first line that says why; the text as it is with no npm lines. */
function npmReason(text: string): string {
  if (!NPM_LINE.test(text)) return text;
  const lines = text.split(NPM_LINE).map((line) => line.trim());
  const lead = lines.shift() ?? "";
  const said = lines.find((line) => /[a-z0-9]/i.test(line) && !NPM_BOILERPLATE.test(line)) ?? "";
  const reason = said.replace(NPM_TAG, "");
  return lead ? (reason ? `${lead} ${reason}` : lead) : reason;
}

/**
 * A tool's own install or check failure as a member reads it (`the install failed: No matching version found for
 * exa-mcp-server@3.5.2 …`, `Error: Calendar access denied`): `plainWords` where it takes it, else the tool's sentence
 * with npm's noise and an `Error:` prefix left off, a package, an address or a path in it kept. Never ids, a stack,
 * code, JSON or a Rust or RPC internal: then `fallback`. At most 220 characters.
 */
export function toolFailureWords(reason: unknown, fallback: string): string {
  const raw = s(reason).trim().replace(/\s+/g, " ").replace(ID_AFTER, "").trim();
  if (HUB_UNREACHED.test(raw)) return hubUnreached();
  // `plainWords` reads any timeout as the hub's; a tool's own timeout keeps its words on the path below.
  if (!/timed? ?out/i.test(raw)) {
    const plain = plainWords(reason, "");
    if (plain) return plain;
  }
  if (!raw || RAW_ID.test(raw) || STACK.test(raw)) return fallback;
  // `the install failed: <what the tool said>`: the lead-in kept, the tool's words cleaned.
  const colon = raw.match(/^([A-Za-z][A-Za-z ']{2,60}):\s+(.*)$/);
  const lead = colon && !/^(?:npm|error)\b/i.test(colon[1]!) ? colon[1]! : "";
  const said = npmReason(lead ? colon![2]! : raw)
    .replace(/^error\s*:\s*/i, "")
    .replace(QUOTED_WORD, "$1")
    .trim();
  const whole = lead ? (said ? `${lead}: ${said}` : lead) : said;
  if (!whole) return fallback;
  if (COMMAND_AS_ADDRESS.test(whole)) return fallback;
  // Read with its addresses, packages and paths set aside: what is left is what has to be plain.
  const rest = whole.replace(ADDRESS, "host").replace(PACKAGE, "pkg").replace(PATH, "$1/p");
  if (TOOL_INTERNAL.test(rest) || SNAKE.test(rest) || DOTTED.test(rest)) return fallback;
  let out = whole.length > TOOL_WORDS_MOST ? `${whole.slice(0, TOOL_WORDS_MOST - 1).replace(/\s+\S*$/, "")}…` : whole;
  // A sentence starts with a capital; a package, a path or a host (`api.example.com`) it starts with is left as written.
  if (/^[a-z]+(?=[\s:,;.!?']|$)(?!:\/\/|\.\w)/.test(out)) out = out[0]!.toUpperCase() + out.slice(1);
  return endStop(out);
}

// An HTTP answer's body a tool prints after its sentence (`gh: Bad credentials (HTTP 401) {"message": …,
// "documentation_url": …}`) or straight after its colon (`its test failed:{"code":401}`): JSON the member never reads,
// taken off so the sentence before it can still be said: from the first `{` after a space or a colon, where the text
// ends on `}`. One search, read once however long the body (a 422's or a GraphQL answer's runs past any cap).
const BODY_START = /(?<=\s|:)\{/;

/** `text` with the JSON body it ends on taken off (`… (HTTP 401) {"message": …}` reads `… (HTTP 401)`). */
function bodyOff(text: string): string {
  if (!text.trimEnd().endsWith("}")) return text;
  const at = text.search(BODY_START);
  return at < 0 ? text : text.slice(0, at).trimEnd();
}
// A documentation page's address (`https://docs.github.com/rest`): a page to read, never the reason. Its sentence's own
// full stop or comma after it is not the address's.
const DOCS_URL = /\bhttps?:\/\/docs\.[^\s()]*[^\s().,;:!?]/i;
// The words a tool puts before one (`see`, `docs:`, `more info at`, `for details, see`, `check the docs:`, `learn
// more at`), whole words only: `oversee` is not `see`, nor a scope's or a path's last part (`repo:read`, `/docs`).
const DOCS_INTRO =
  /(?<![\w:/.@-])(?:(?:for (?:more )?(?:details|info(?:rmation)?),?\s*)?(?:see|visit|check|read|refer to)(?:\s+(?:the|our)\s+(?:docs|documentation|guide))?|docs|documentation|(?:(?:learn|read)\s+)?more(?:\s+info(?:rmation)?)?)(?:\s+(?:at|on|in|here))?\s*:?\s*$/i;
// A sentence's end: `.`, `!` or `?` before the next one's capital or the text's end, never a host's, a version's or
// `e.g.`'s dot; or `;` before a space.
const SENTENCE_END = /[.!?](?=\s+[A-Z0-9"'`(]|\s*$)|;(?=\s|$)/;
const SENTENCE_ENDS = new RegExp(`(?:${SENTENCE_END.source})\\s*`, "g");
// What a sentence says before a link it then points at nothing with, once the link is gone (`Learn more at`, `Visit`,
// `Check the`, `the docs:`, `Please`, `You can find`), prose words only: a scope's or a path's last part is the reason's
// own (`Missing scope repo:read`).
const DANGLING =
  /(?:(?<![\w:/.@-])(?:at|in|on|to|via|from|under|the|a|an|our|here|visit|see|check|read|refer|find|please|kindly|docs|documentation|guide|more|info|information)|:)\s*$/i;

// A clause's end inside a sentence: `,` or `;` before a space, or a dash between spaces (`Token expired - please see …`).
const CLAUSE_BREAK = /[,;]\s|\s[-–—]+\s/g;
// A clause that only points at a page (`for details`, `for more information`): nothing once the link is gone.
const POINTER_CLAUSE = /^(?:for\s+)?(?:more\s+)?(?:details|info(?:rmation)?|more)$/i;
// A conjunction before a link (`Retry in 30s, or see https://docs.…`, `please retry later or see …`, `and/or see …`):
// joins nothing once the link is gone, so it goes alone and the words before it stay. Prose's, lower case or a
// sentence's capital, `AND` in any case: `OR` in capitals is a name (`Region OR`, `PORTLAND, OR`), kept.
const CONJ_END = /\s*\b(?:[Aa][Nn][Dd](?:\/[Oo][Rr])?|[Oo]r)\s*$/;
// A clause that only leads in to what the page says (`If this persists`, `When in doubt`, `Should it fail again`):
// never the reason, so it goes with the link. Never a header's name (`If-Match precondition failed`) or a rule a value
// breaks (`Should be a valid API key`): `should` only as it inverts an `if` (`Should this persist`, `Should you need`).
const CONDITIONAL =
  /^(?:(?:if|when|unless)\b(?!-)|should\s+(?:this|it|you|the|that|there|any|these|those)\b)/i;

// The separator a cut leaves at the end of what is before it (`Bad key - see https://docs.…` reads `Bad key`), a colon
// never: what ends on one is a lead-in with nothing after it.
const TRAILING_SEP = /[\s,;\-–—]+$/;

/** Where the last bracket `text` opens and leaves open is, or -1. */
function openBracket(text: string): number {
  const open: number[] = [];
  for (let i = 0; i < text.length; i++) {
    if (text[i] === "(") open.push(i);
    else if (text[i] === ")") open.pop();
  }
  return open.length ? open[open.length - 1]! : -1;
}

/** Where the last sentence in `text` starts: after the last sentence end, or 0. */
function sentenceStart(text: string): number {
  let start = 0;
  for (const end of text.matchAll(SENTENCE_ENDS)) start = end.index + end[0].length;
  return start;
}

/** The last clause of `sentence`, its separator off (`Invalid token, if this persists, ` reads `if this persists`). */
function lastClause(sentence: string): string {
  const text = sentence.replace(TRAILING_SEP, "");
  let start = 0;
  for (const b of text.matchAll(CLAUSE_BREAK)) start = b.index + b[0].length;
  return text.slice(start).trim();
}

/**
 * What of `sentence` is left once the clauses at its end that point at nothing are cut off, one by one (`Invalid API
 * key, please` reads `Invalid API key`; `Unauthorized, for details, please` reads `Unauthorized`; `Invalid token, if this
 * persists,` reads `Invalid token`), or "" where none is left that has a word, does not dangle, is more than a pointer
 * and is no conditional lead-in (`For more information, please`, `If this persists, please`).
 */
function keptClauses(sentence: string): string {
  const breaks = [...sentence.matchAll(CLAUSE_BREAK)];
  for (let i = breaks.length - 1; i >= 0; i--) {
    const kept = sentence.slice(0, breaks[i]!.index).replace(CONJ_END, "").replace(TRAILING_SEP, "");
    const prev = i > 0 ? breaks[i - 1]!.index + breaks[i - 1]![0].length : 0;
    const clause = kept.slice(prev).trim();
    if (/\w/.test(clause) && !DANGLING.test(kept) && !POINTER_CLAUSE.test(clause) && !CONDITIONAL.test(clause)) return kept;
  }
  return "";
}

/**
 * Every documentation link taken off, with no prose left broken. In brackets: the link and its separator up to the
 * bracket's end (`Bad credentials (HTTP 401, https://docs.…)` reads `Bad credentials (HTTP 401)`, one left open is
 * closed), its clause too where that points at nothing (`(HTTP 401, more at https://docs.…)`); empty brackets go too.
 * After its `see`, the rest of its sentence or `;` clause goes with it (`Unauthorized. See https://docs.… for details`
 * reads `Unauthorized.`), the stop that ends it kept where the sentence before had none (`Access denied; see
 * https://docs.… for more. Retry` reads `Access denied. Retry`). Its whole sentence where words follow it in the
 * sentence or what is before it points at nothing (`Unauthorized. Learn more at https://docs.…`, `Visit https://docs.…
 * to create a key`), its clauses back to one that does not kept (`Invalid API key, please see https://docs.…` reads
 * `Invalid API key`); a conjunction before it goes alone (`Retry in 30s, or see https://docs.…` reads `Retry in 30s`).
 * A link with brackets of its own or with brackets inside its bracket: nothing (the fallback).
 */
function dropDocsLinks(text: string): string {
  let out = text;
  for (let found = DOCS_URL.exec(out); found; found = DOCS_URL.exec(out)) {
    let before = out.slice(0, found.index);
    let after = out.slice(found.index + found[0].length);
    // `…/x?q=(a)`: where the link ends is a guess.
    if (after.startsWith("(")) return "";
    const intro = before.match(DOCS_INTRO);
    if (intro) before = before.slice(0, intro.index);
    before = before.replace(CONJ_END, "");
    const open = openBracket(before);
    if (open >= 0) {
      const close = after.indexOf(")");
      // Brackets in its bracket (`(see https://docs.…/a (section 2))`): which one closes it is a guess.
      if (after.slice(0, close < 0 ? undefined : close).includes("(")) return "";
      after = close >= 0 ? after.slice(close) : ")";
      const inside = before.slice(open + 1);
      const clause = Math.max(inside.lastIndexOf(","), inside.lastIndexOf(";")) + 1;
      if (DANGLING.test(inside.slice(clause))) before = before.slice(0, open + 1 + clause);
      before = before.replace(TRAILING_SEP, "");
      // A conditional lead-in left last in it (`(HTTP 401, if this persists, see https://docs.…)`) goes too.
      const kept = before.slice(open + 1);
      const lead = Math.max(kept.lastIndexOf(","), kept.lastIndexOf(";")) + 1;
      if (CONDITIONAL.test(kept.slice(lead).trim())) before = before.slice(0, open + 1 + lead).replace(TRAILING_SEP, "");
      if (before.length === open + 1) {
        before = before.slice(0, open).trimEnd();
        after = after.slice(1);
      }
    } else {
      const start = sentenceStart(before);
      const end = after.search(SENTENCE_END);
      const tail = end >= 0 ? after.slice(0, end) : after;
      // From its `see` to its sentence's end; its whole sentence where what is before it points at nothing, or words
      // follow it with no `see` to cut from (the sentence was about the page); else the link alone.
      // Of a sentence that does, the clauses before the one that points at nothing (`Invalid API key, please see
      // https://docs.…` reads `Invalid API key`).
      // A conditional lead-in right before it (`Request failed. If this persists, see https://docs.…`) is the page's too.
      const sentence = before.slice(start);
      if (DANGLING.test(sentence) || CONDITIONAL.test(lastClause(sentence)) || (!intro && /\w/.test(tail))) {
        before = before.slice(0, start) + keptClauses(sentence);
      }
      if (intro || /\w/.test(tail) || before.length <= start) after = after.slice(tail.length);
      before = before.replace(TRAILING_SEP, "");
      if (!before || /[.!?]$/.test(before)) after = after.replace(/^[.!?;]\s*/, "");
      else after = after.replace(/^;/, ".");
    }
    after = after.trimStart();
    // A sentence it now starts starts with a capital (`Unauthorized. See https://docs.… for details; retry later`); a
    // program it starts with keeps its own first letter (`…; gh auth login` reads `Unauthorized. gh auth login`).
    const program = PROGRAM_FIRST.test(after.replace(/^[.!?]\s+/, ""));
    after = after.replace(/^([.!?]\s+)?([a-z])/, (all, stop: string | undefined, c: string) =>
      !program && (stop || /[.!?]$/.test(before)) ? (stop ?? "") + c.toUpperCase() : all,
    );
    out = before && after && !/^[.,;:!?)]/.test(after) ? `${before} ${after}` : before + after;
  }
  return out.trim();
}

// A bare link after a sentence or clause that has ended (`… (HTTP 401) https://…`, `… denied. https://…`): the same.
// A link the sentence is about (`https://api.example.com answered 503`, `could not reach https://…`) is kept.
const LINK_AFTER = /(?<=[.!?)])\s+https?:\/\/\S+\s*$/i;
// The node's lead-in for a failed test (`its test failed: <what the tool said>`): the row is already "Last error".
// An MCP server's test tool's (`its test tool dia_profiles failed: <what the server said>`, `… did not pass: …`): the
// same, the tool's name an internal one the row never shows.
const TEST_FAILED = /^its test (?:tool \S+ (?:failed|did not pass)|failed):\s*/i;
// What FastMCP puts before a tool's own failure (`Error executing tool get_current_user: Could not reach …`): the
// tool's name again, an internal one. Taken off so what the tool said can be.
export const EXEC_TOOL_LEAD = /^error executing tool \S+:\s*/i;
// The node's other words for its test (`its test timed out after 30s`, `its test tool search answered with no
// result`): "its" names nothing on the row, the check does.
const TEST_LEAD = /^its test(?: tool \S+(?= (?:answered|failed|did not pass)\b)|\b(?! tool\b))/i;
// Its test tool's own (`its test tool search is listed as destructive: …`, `… is not listed as read-only: …`): the
// tool's, never the check's, its name an internal one the row never shows.
const TEST_TOOL_LEAD = /^its test tool \S+(?=\s)/i;
// The hub's own lead-in where the machine never answered the check (`its machine did not answer the check: Mac is
// away`): "its" names nothing on the row, the machine does.
const MACHINE_LEAD = /^its machine\b/i;
// The node's note after a test that its cleanup did not finish (`…; its test's cleanup did not finish in time`): never
// why the check failed.
const CLEANUP_AFTER = /;\s*its test's cleanup did not finish\b.*$/i;
// A program the tool's sentence starts with, kept as it is written: its own lead-in (`gh: not found`, `curl: (7) …`)
// or a command's name with no vowel in it (`gh auth login`, `npx …`). Plain words start with a capital.
const PROGRAM_FIRST = /^(?:[^\s:]+:(?=\s|$)|[^\saeiouy:]+(?=\s|$))/i;
// How much of a check's failure is read: past any sentence the row says, and short enough that a huge one (a log, an
// adversarial `please, please, …`) is read as fast as any.
const CHECK_RAW_MOST = 4096;

/**
 * A tool's check failure as its "Last error" row says it (`its test failed: gh: Bad credentials (HTTP 401) {…}` reads
 * `gh: Bad credentials (HTTP 401)`; `its test timed out after 30s` reads `Check timed out after 30s`): the tool's
 * sentence with the node's lead-in, the JSON body and documentation link it printed taken off, then `toolFailureWords`
 * (never ids, code or JSON), a sentence's first letter a capital and a program's as the tool wrote it. `fallback`
 * where nothing plain is left, or only a lead-in to it (`its test failed:`, `gh:`).
 */
export function checkFailureWords(reason: unknown, fallback: string): string {
  // Its JSON body off first, however long; then read from its start only, cut where a word ends: the row says at most
  // `TOOL_WORDS_MOST`, and a huge one never slows the reading.
  const given = bodyOff(s(reason).trim().replace(/\s+/g, " ").replace(CLEANUP_AFTER, ""));
  let raw = (given.length > CHECK_RAW_MOST ? given.slice(0, CHECK_RAW_MOST).replace(/\s+\S*$/, "") : given).trim();
  const tool = TEST_FAILED.test(raw) || EXEC_TOOL_LEAD.test(raw);
  raw = tool ? raw.replace(TEST_FAILED, "").replace(EXEC_TOOL_LEAD, "") : raw.replace(TEST_LEAD, "Check").replace(TEST_TOOL_LEAD, "Test tool").replace(MACHINE_LEAD, "Machine");
  raw = dropDocsLinks(raw).replace(LINK_AFTER, "").trim();
  if (!raw || raw.endsWith(":")) return fallback;
  const said = toolFailureWords(raw, fallback) || fallback;
  // What follows `its test failed:` is the tool's, a `timed out …` it printed too: never the hub out of reach.
  if (tool && said === hubUnreached()) return toolFailureWords(`Check failed: ${raw}`, fallback) || fallback;
  if (said === fallback || said === hubUnreached()) return said;
  // A program's own first letter (`gh: not found`, `gh auth login`) is never capitalised.
  const first = raw.match(PROGRAM_FIRST)?.[0] ?? "";
  return first && said[0] !== raw[0] && said[0] === raw[0]!.toUpperCase() && said.slice(1).startsWith(first.slice(1)) ? raw[0] + said.slice(1) : said;
}
