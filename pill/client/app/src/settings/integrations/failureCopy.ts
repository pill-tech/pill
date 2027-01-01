// Settings → Integrations: a failure as the member reads it (Wave 2C, itm_01MAC1E0ACFXVD8M65Z8SXX5MB). A CLI's own
// stderr is kept by the hub as a check's reason, and a sign-in step's refusal carries it whole: box-drawn panels, JSON
// dumps, debug and log lines, and the tool's own "run `gh auth login`" hints, which are never the member's to follow in
// Pill (the sheet signs in). The sheet and the profile's page say one short plain line instead, and keep what the tool
// said, cleaned of its terminal escapes and anything secret-shaped, under a "Details" disclosure.

import { EXEC_TOOL_LEAD, plainWords, toolFailureWords } from "../../shell/refusals";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";

/** How much of a reason is read: a sign-in step's comes whole (up to 64 KB), and what says why is at its start. */
export const REASON_MOST = 16 * 1024;
/** How much of one line is weighed as the line to show (it is cut to a sentence's length after). */
const LINE_MOST = 2000;

/**
 * `s` cut to `most`, at the white space before it: never through a word, which would leave a part of a secret unknown
 * (but where that would let most of it go: one run of it is as good as all there is).
 */
const upTo = (s: string, most: number): string => {
  if (s.length <= most) return s;
  const cut = s.slice(0, most);
  const at = Math.max(cut.lastIndexOf(" "), cut.lastIndexOf("\n"), cut.lastIndexOf("\t"));
  return at > most / 2 ? cut.slice(0, at) : cut;
};

const text = (v: unknown): string => upTo(typeof v === "string" ? v : v instanceof Error ? v.message : v === null || v === undefined ? "" : String(v), REASON_MOST);

/** A failure, in two parts: the line to show, and what the tool said (empty where it says no more than the line). */
export interface FailureCopy {
  summary: string;
  details: string;
}

/** A terminal's escapes (colour, cursor): never text. */
// eslint-disable-next-line no-control-regex
const ANSI = /\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07]*\x07|\x1b[()][0-9A-Za-z]/g;
/** Box-drawing, blocks and the geometric marks a CLI frames its panels with (`╭─ Error ─╮`, `│`, `■`). */
const BOX = /[\u2500-\u259F\u25A0-\u25FF\u2700-\u27BF]/g;
const BOX_MARK = /[\u2500-\u259F\u25A0-\u25FF\u2700-\u27BF|]/;
/** A line that is a log's, not a sentence: a level, a timestamp, a logfmt `level=` or `time=`. */
const LOG_LINE = /^\s*(?:\[?\s*(?:DEBUG|TRACE|INFO|NOTICE|WARN(?:ING)?)\s*\]?(?:[\s:]|$)|\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}|\d{2}:\d{2}:\d{2}(?:\.\d+)?\s|(?:level|lvl|time|ts|msg)=)/i;
/**
 * A tool's own hint to sign in from its terminal (`gh auth login`, `cf auth login`, `az login`, `aws configure`,
 * `wrangler login`): the sheet is how a member signs in to it in Pill, so the hint is never shown as what to do. Taken
 * from where it starts ("Run", "To …, run", "Please run", or a quote or backtick around the command) to its sentence's
 * end. A vendor's name before "login" in a sentence of its own ("Shopify login expired") is no hint.
 */
const LOGIN_HINT =
  /(?:\b(?:to [^.\n]{0,60}?,\s*)?(?:please\s+)?(?:try\s+)?(?:run(?:ning)?|use|execute|type|enter)\s*:?\s*[`'"]?|[`'"])\b(?:gh|glab|cf|az|aws|gcloud|wrangler|vercel|fly|flyctl|doctl|heroku|op|bw|firebase|netlify|supabase|railway|shopify|stripe|linear|jira|tea|fj|hcloud|scw|oci|ibmcloud|kubectl|argocd|vault|bao)\s+(?:auth\s+|account\s+|sso\s+|store\s+)?(?:login|log in|configure|signin|sign-in|init)\b[`'"]?[^.\n]*[.!]?/gi;
/** A tool's hint to set a sign-in in its environment (`populate the GH_TOKEN environment variable`): never the member's in Pill. */
const ENV_HINT = /^(?:alternatively,?\s*)?(?:populate|set|export|define|provide)\b[^.\n]*\benvironment variables?\b[^.\n]*[.!]?$/i;
/** A line that says nothing but its frame or a label (`Error`, `Usage:`, `Details`, `Caused by:`). */
const BARE = /^(?:[\s\p{P}\p{S}]*|(?:error|errors|warning|warn|failed|failure|fatal|details?|usage|hint|note|tip|info|debug)\s*:?|\p{L}[\p{L} ]{0,24}:)$/iu;
/** A status list's line that names its host first (`github.com X Failed to log in …`). */
const HOST_FIRST = /^[a-z0-9-]+(?:\.[a-z0-9-]+)+(?:\s|$)/;
/** A status list's field (`Active account: true`, `Token scopes: 'repo'`): a short name, one value. */
const FIELD = /^(?!(?:error|fatal|failed|warning)\b)[A-Za-z][\w ]{0,30}:\s*\S+$/i;
/** Secret-shaped words: a token, a key, Google's approval code (`4/0A…`). Never shown: not in the line, not under Details. */
const SECRET_TOKENS = /\b(?:4\/0[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|gl(?:pat|dt)-[A-Za-z0-9_-]{16,}|sk-[A-Za-z0-9_-]{16,}|xox[abprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|eyJ[A-Za-z0-9_-]{8,4096}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,})\b/g;
/** A secret's name. What comes before it in a compound one (`GITHUB_`TOKEN, `x-`api-key) is no part of the match. */
const NAME = String.raw`(?<![A-Za-z0-9])(?:token|secret|password|passwd|pwd|passphrase|api[_-]?key|access[_-]?key|private[_-]?key|authorization|credential|cookie)s?`;
/** One in a camel-case name (`accessToken`, `clientSecret`, as the Azure and AWS CLIs print their JSON): its capital tells it. */
const CAMEL_NAME = String.raw`(?<=[a-z0-9])(?:Token|Secret|Password|Passphrase|ApiKey|AccessKey|PrivateKey|Credential)s?`;
/** A value: a run of it, to white space, a quote or what ends a list's item. */
const VALUE = String.raw`[^\s"',;}]{4,}`;
/** Words that say how a secret fared, never one: a state, or an OAuth error's code (`invalid_grant`). */
const STATE = String.raw`(?:expired|invalid|missing|required|revoked|denied|unauthorized|not|none|null|undefined|empty|true|false)\b|(?:invalid|unauthorized|expired|unsupported|insufficient)_[a-z_]+\b|(?:access_denied|authorization_pending|slow_down|server_error|temporarily_unavailable)\b`;
/** What a program says after `token: ` that looks like a secret and is none: a library, an HTTP status, an error's code. */
const LABEL = String.raw`(?:oauth2|x509|aadsts\d+|[1-5]\d\d|[a-z]+(?:exception|error)|invalidclienttokenid)[.:]?(?![^\s"',;}])`;
/** What a header names before the credential it carries (`ApiKey`: a hosted MCP server's `auth_scheme: "api_key"`). */
const SCHEME = "(?:bearer|basic|apikey)";
/** What stands after one in a sentence (`invalid bearer token`, `Basic authentication is not supported`). */
const SCHEME_WORD = String.raw`(?:tokens?|auth(?:enticat\w*|oriz\w*)?|credentials?)\b`;
/**
 * A value that looks like a secret: a digit in it, a mark no sentence ends on, a stop with more after it, or 16
 * characters and more. A word (`connection`, `exec:`) is none of them.
 */
const SHAPED = String.raw`(?:[^\s"',;}]{16}|[^\s"',;}\d]*\d|[^\s"',;}]*?(?:[^A-Za-z0-9\s"',;}\-.:!?()[\]<>]|[.:!?](?=[A-Za-z0-9])))`;
/**
 * A value given to a secret's name: with `=` (`GITHUB_TOKEN=…`), a quoted name or value (`"refresh_token":"…"`), or
 * nothing between (`token:…`), whatever it looks like; after a header's scheme (`Authorization: Bearer …`), but for a
 * scheme's own word; and after a colon and a space, where a sentence goes on as often (`Failed to refresh token:
 * connection refused`), only one that looks like a secret (`password: hunter2`). The name is kept, the value gone.
 */
const given = (name: string): string =>
  String.raw`(${name}(?:(?:["']?\s*=\s*["']?|["']\s*:\s*["']?|:["']?|\s*:\s+["'])(?:${SCHEME}\s+)?|\s*:\s+${SCHEME}\s+(?!${SCHEME_WORD})|\s*:\s+(?!${LABEL})(?=${SHAPED})))(?!${STATE}|${SCHEME}\s)${VALUE}`;
const SECRET_NAMED = new RegExp(given(NAME), "gi");
const SECRET_CAMEL = new RegExp(given(CAMEL_NAME), "g");
/** Letters alone after a colon and a space: a word, a name (`GitHub`, `ExpiredToken`), or a secret with no digit in it. */
const LETTERED = new RegExp(String.raw`(${NAME}["']?\s*:\s+)(?!${NAME})([A-Za-z]{4,15})(?![^\s"',;}.:!?])`, "gi");
/** Letters as a word or a name puts them: capitals first, then words of three letters or more, each with its capital. */
const NAMED_SO = /^[A-Z]*[a-z]*(?:[A-Z][a-z]{2,})*[A-Z]*$/;
/** `Bearer …`, `Basic …` or `ApiKey …` on its own, and what follows it. */
const SCHEMED = new RegExp(String.raw`\b(${SCHEME})(\s+)(?!${SCHEME_WORD}|${STATE}|\w+=["'])(${VALUE})`, "gi");
/** What an OAuth return hands over in its address (`GET /?state=…&code=4/0A…`): the name is kept, the value gone. */
const RETURNED = /([?&](?:code|state)=)[^\s"'&#,;]+/gi;
const LOOKS_SECRET = new RegExp(`^${SHAPED}`);

/** `reason` with every secret-shaped word taken out (`•••`). */
export function redact(reason: unknown): string {
  return text(reason)
    .replace(SECRET_TOKENS, "•••")
    .replace(RETURNED, "$1•••")
    .replace(SECRET_NAMED, "$1•••")
    .replace(SECRET_CAMEL, "$1•••")
    .replace(LETTERED, (whole, name: string, value: string) => (NAMED_SO.test(value) ? whole : `${name}•••`))
    // Base64 may hold no digit: a capital inside the word tells it from one a sentence goes on with (`Basic plan`).
    .replace(SCHEMED, (whole, scheme: string, gap: string, value: string) => (LOOKS_SECRET.test(value) || /[a-z][A-Z]/.test(value) ? `${scheme}${gap}•••` : whole));
}
/** How much of what the tool said is kept under Details. */
export const DETAILS_MOST = 4000;

/** The check's own lead-in before what the tool said (`its test failed: …`): the row or the sheet has said it failed. */
const LEAD_IN = /^\s*its (?:test tool \S+|test|check) (?:failed|did not pass)\s*:\s*/i;
/** Where an item of a status list starts, its line ends made spaces by the record (`… - Active account: true - The …`). */
const LIST_ITEM = /\s+-\s+(?=[A-Z])/g;

/** A status list kept on one line, an item a line again; any other text as it is. */
const relisted = (s: string): string => (!s.includes("\n") && (s.match(LIST_ITEM)?.length ?? 0) > 1 ? s.replace(LIST_ITEM, "\n- ") : s);

/** A failure's words as they compare: no lead-in, no white space or full stop that tells two of them apart. */
const bare = (s: string): string => s.replace(LEAD_IN, "").replace(EXEC_TOOL_LEAD, "").replace(/^\s*(?:its test|check)\s+/i, "").replace(/\s+/g, " ").replace(/[\s.!?]+$/, "").trim().toLowerCase();

/** A line without the check's own lead-in, its first word a capital again; a program it starts with (`gh: …`) as written. */
const unled = (line: string): string => {
  const said = line.replace(LEAD_IN, "");
  return !said || said === line ? line : /^[a-z]+(?=[\s,;.!?']|$)/.test(said) ? said[0]!.toUpperCase() + said.slice(1) : said;
};

/** Whether `details` says no more than the line shown over it: then there is nothing to fold. */
export const saysNoMore = (details: string, line: string): boolean => bare(details) === bare(line);

/** What the tool said, as Details shows it: no escapes, nothing secret-shaped, its lines kept, at most `DETAILS_MOST`. */
export function cleanDetails(reason: unknown): string {
  const raw = relisted(redact(reason).replace(ANSI, "").replace(/\r\n?/g, "\n").replace(LEAD_IN, "").trim())
    // A panel's frame (`╭─ Error ─╮`, `│ … │`) is drawn for a terminal's width, never the sheet's: its words are kept,
    // a line each, and the frame left off, so they wrap as words do.
    .split("\n")
    // A line that was frame alone goes with it, never left as a gap; a blank line the tool wrote stays.
    .filter((line) => !(BOX_MARK.test(line) && line.replace(BOX, "").trim() === ""))
    .map((line) => line.replace(BOX, " ").replace(/^\s*\|\s|\s\|\s*$/g, " ").replace(/[ \t]{2,}/g, " ").trim())
    .filter((line, i, all) => line !== "" || (i > 0 && all[i - 1] !== ""))
    .join("\n")
    .trim();
  return raw.length > DETAILS_MOST ? `${raw.slice(0, DETAILS_MOST - 1)}…` : raw;
}

/** The message a JSON answer carries (`{"error":{"message":"…"}}`, `{"message":"…"}`, `{"error":"…"}`), if any. */
function jsonMessage(raw: string): string {
  const at = raw.search(/[{[]/);
  if (at < 0) return "";
  const end = Math.max(raw.lastIndexOf("}"), raw.lastIndexOf("]"));
  if (end <= at) return "";
  let j: unknown;
  try {
    j = JSON.parse(raw.slice(at, end + 1));
  } catch {
    return "";
  }
  const pick = (v: unknown, depth = 0): string => {
    if (depth > 3 || !v || typeof v !== "object") return typeof v === "string" ? v : "";
    if (Array.isArray(v)) return v.map((x) => pick(x, depth + 1)).find(Boolean) ?? "";
    const o = v as Record<string, unknown>;
    for (const k of ["message", "error_description", "detail", "error", "errors", "reason", "msg"]) {
      const got = pick(o[k], depth + 1);
      if (got) return got;
    }
    return "";
  };
  return pick(j).trim();
}

/** A log's level that says why something failed (`level=error`, `ERROR`, `[fatal]`), as against one that only tells. */
const LOG_FAILED = /^(?:err|error|fatal|crit|critical|panic|warn|warning)$/i;
/** Where a log entry starts inside a line the hub kept whole (its words' runs of white space made one). */
const LOG_START = /\s(?=(?:time|ts)=|\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2})/g;

/**
 * What a log line says of a failure: its `msg=` (or `error=`) where its level is a failure's (logfmt: `time=… level=error
 * msg="401 Unauthorized"`), or what follows a timestamp and a failure's level (`2026-… ERROR token expired`); "" for a
 * line that only tells (`DEBUG`, `INFO`, `level=debug`).
 */
export function logReason(line: string): string {
  const level = /\b(?:level|lvl)=("?)(\w+)\1/i.exec(line)?.[2];
  if (level !== undefined) {
    if (!LOG_FAILED.test(level)) return "";
    const said = /\b(?:msg|message|error|err)=(?:"((?:[^"\\]|\\.)*)"|(\S+))/i.exec(line);
    return (said?.[1] ?? said?.[2] ?? "").replace(/\\"/g, '"').trim();
  }
  const m = /^\s*\[?(?:\d{4}-\d{2}-\d{2}[T ][\d:.]+Z?|\d{2}:\d{2}:\d{2}(?:\.\d+)?)\]?\s+\[?(\w+)\]?:?\s+(.*)$/.exec(line) ?? /^\s*\[?(\w+)\]?:?\s+(.*)$/.exec(line);
  return m && LOG_FAILED.test(m[1]!) ? m[2]!.trim() : "";
}

/** A place in a source file: `node:dns:120:26`, `<anonymous>:1:1`, `/app/main.js:12:5`, `Bar.java:42`, `C:\a\b.ts:3:1`. */
const SOURCE_FILE = String.raw`(?:node:[\w./-]{1,200}|<anonymous>|(?:[a-z-]{1,30}:\/{2,3}|[A-Za-z]:(?=[\\/]))?[^\s():"]{0,300}\.(?:[cm]?[jt]sx?|py|rs|go|java|kts?|scala|rb|php|swift|cs|cc|cpp|c|h))`;
const SOURCE_AT = String.raw`${SOURCE_FILE}:\d+(?::\d+)?`;
/** What a frame holds in its brackets after its function's name; a clock's time (`(10:30:15)`) is none. */
const FRAME_IN = String.raw`\((?:[^()]{0,300}[^()\d\s]:\d+:\d+|${SOURCE_AT}|<anonymous>|native|index \d+|Native Method|Unknown Source)\)`;
const FRAME_FN = String.raw`(?:(?:async|new|get|set)\s+){0,2}`;
/**
 * Where a stack trace starts in a line, wherever that is (the record keeps a trace's lines on one): a JavaScript or Java
 * frame (`at f [as g] (node:dns:120:26)`, `at com.foo.Bar.baz(Bar.java:42)`, `at async node:internal/timers:514:7`), or
 * the head of Python's, Go's or Rust's.
 */
const STACK_START = new RegExp(
  String.raw`(?:^|\s)(?:at\s+${FRAME_FN}(?:[^\s(]{1,200}(?:\s+\[as [^\]\n]{1,80}\]|\s*${FRAME_IN})|(?:node:[\w./-]{1,200}:\d+|${SOURCE_FILE}:\d+:\d+)(?=[\s,;)]|$))|Traceback \(most recent call last\)|File "[^"\n]{1,300}", line \d+, in \S|goroutine \d+ \[|stack backtrace:)`,
);
/** A place in a source file and nothing else, as a frame leaves behind (`(node:dns:120:26)`, `/app/main.go:12 +0x1d`). */
const PLACE = new RegExp(String.raw`^(?:\(?${SOURCE_AT}\)?(?:\s+\+0x[0-9a-f]+)?|${FRAME_IN})[,;:]?$`);
/** A line that is a stack trace's own and has no mark `STACK_START` knows: a place or a call alone, or what joins two traces. */
const STACK_LINE = [
  PLACE,
  new RegExp(String.raw`^at\s+${FRAME_FN}${SOURCE_AT}$`),
  /^File "[^"]{1,300}", line \d+/,
  /^created by \S*[./]\S*(?:\s+in goroutine \d+)?$/,
  /^[\w./-]{1,200}(?:\.\(\*?\w{1,100}\))?\.\w{1,100}\((?:\)$|0x|\{0x|\.\.\.)/,
  /^\d+:\s+(?:0x[0-9a-f]+\s|\S{0,300}::)/,
  /^\.\.\. \d+ (?:more|common frames omitted)$/,
  /^(?:The above exception was the direct cause|During handling of the above exception)\b/,
];

/** `line` up to where a stack trace starts in it; "" where it is a trace's own line. */
function beforeStack(line: string): string {
  const t = line.trim();
  if (STACK_LINE.some((re) => re.test(t))) return "";
  const at = t.search(STACK_START);
  if (at < 0) return line;
  const kept = t.slice(0, at).trim();
  // `at eval (eval at f (a.js:1:2), <anonymous>:1:1)`: a frame around a frame.
  return /^at\s/.test(kept) ? "" : kept;
}

/**
 * `lines` with no stack trace in them, before anything splits a line: a frame cut at its brackets (`[as oncomplete]`)
 * would leave a part that reads as a sentence. The source Python quotes under a frame goes with it, as do a Rust
 * backtrace's numbered lines. A log's line is left as it is: its message is read first (`logReason`).
 */
function offStack(lines: readonly string[]): string[] {
  const out: string[] = [];
  let quotedUnder = -1;
  let numbered = false;
  for (const line of lines) {
    const indent = line.length - line.trimStart().length;
    if (quotedUnder >= 0 && line.trim() && indent > quotedUnder) continue;
    quotedUnder = /^\s*File "[^"]{1,300}", line \d+/.test(line) ? indent : -1;
    if (numbered && /^\s*\d+:\s/.test(line)) continue;
    if (/\bstack backtrace:/.test(line)) numbered = true;
    const kept = LOG_LINE.test(line) ? line : beforeStack(line);
    if (kept || !line.trim()) out.push(kept);
  }
  return out;
}

/** Whether a stack trace is in `reason`: then it is read a line at a time, never said whole. */
function traced(reason: unknown): boolean {
  const lines = text(reason).split(/\r?\n/);
  const kept = offStack(lines);
  return kept.length !== lines.length || kept.some((line, i) => line !== lines[i]);
}

/** The lines of a failure that may say why, in order: stack traces, frames, logs, JSON, labels and terminal sign-in hints left out. */
export function sayingLines(reason: unknown): string[] {
  const raw = redact(reason).replace(ANSI, "").replace(/\r\n?/g, "\n");
  const out: string[] = [];
  const fromJson = /^\s*[{[]/.test(raw) ? jsonMessage(raw) : "";
  if (fromJson) out.push(fromJson);
  // A panel's lines (`│ Authorization is required to │`, `│ continue, but … │`) are one sentence wrapped: joined.
  const lines: string[] = [];
  let panel = false;
  for (const line of raw.split("\n")) {
    const framed = /^\s*[\u2502\u2503\u2551|]/.test(line) && BOX_MARK.test(line.trim().slice(-1));
    const inner = line.replace(BOX, " ").trim();
    if (framed && panel && inner && lines.length && lines[lines.length - 1]) lines[lines.length - 1] += ` ${inner}`;
    else lines.push(framed ? inner : line);
    panel = framed && !!inner;
  }
  for (const whole of offStack(lines)) {
    // A log the hub kept on one line (its entries' line ends made spaces) is read an entry at a time.
    for (const line of LOG_LINE.test(whole) ? whole.split(LOG_START) : [whole]) {
      const fromLog = LOG_LINE.test(line) ? logReason(line) : null;
      if (fromLog === "") continue;
      const t = (fromLog === null ? line : beforeStack(fromLog)).replace(BOX, " ").replace(LOGIN_HINT, " ").replace(/\s+/g, " ").trim();
      if (!t || BARE.test(t) || ENV_HINT.test(t)) continue;
      // A line of JSON (or what is left of one) says nothing plain.
      if (/^[{["]/.test(t) || /^[}\],]+$/.test(t)) continue;
      // A short tag in brackets (`[code: 10000]`, `[ERROR]`) ends what came before it, as a sentence's end does. So do a
      // list's dashes (` - Active account: true - …`, a CLI's status kept on one line); in such a list, a part that is
      // its own (a `key: value` field) says nothing alone. A host named first (`github.com X Failed …`) never does.
      const parts = t.split(/\s*\[[^\]\n]{1,40}\]\s*|(?<=[.!?])\s+(?=[A-Z])|\s+[-–•]\s+/);
      const listed = parts.filter((x) => x.trim()).length > 1;
      for (const part of parts) {
        const p = part.replace(/^[-–•*!✓✗xX]\s+/, "").trim();
        if (!p || BARE.test(p) || PLACE.test(p) || HOST_FIRST.test(p) || (listed && FIELD.test(p))) continue;
        out.push(p);
      }
    }
  }
  return out;
}

/**
 * Whether a failure carries a terminal's noise (escapes, a box-drawn panel, JSON, log lines, a terminal sign-in hint):
 * what `failureCopy` is for. A plain sentence, even one wrapped over lines, is not.
 */
export function noisy(reason: unknown): boolean {
  const raw = text(reason);
  LOGIN_HINT.lastIndex = 0;
  const hinted = LOGIN_HINT.test(raw);
  LOGIN_HINT.lastIndex = 0;
  return /\x1b/.test(raw) || BOX_MARK.test(raw.replace(/\|/g, "")) || /^\s*[{[]/.test(raw) || hinted || raw.split(/\r?\n/).some((l) => LOG_LINE.test(l) || ENV_HINT.test(l.trim()));
}

/**
 * Google's answer where the project behind a sign-in or a key has not turned an API on (`403 Google Analytics Admin API
 * has not been used in project 123 before or it is disabled. Enable it by visiting …`), by the API's own name.
 */
const API_OFF = /(?:^|[\s:"'(])((?:[A-Z][\w&-]{0,30} ){1,6}API(?: v\d+(?:\.\d+)?| \(New\))?) has not been used in project\b/;

/** What to do about an API that is off, whatever stands around Google's words; "" for any other failure. */
export const apiOff = (reason: unknown): string => {
  const api = API_OFF.exec(redact(reason).replace(/\s+/g, " "))?.[1];
  return api ? t("settingsInline.failureCopy.offGoogleCloudProjectTurn", { api }) : "";
};

/**
 * A failure as the member reads it, nothing secret-shaped in it (`redact`): plain words whole (`toolFailureWords` for a
 * tool's own check or install, `plainWords` for the hub's sentence); a terminal's noise (`noisy`) by its first plain
 * line, with frames, logs, JSON and terminal sign-in hints left out, as is a failure with a stack trace in it, the trace
 * never said; `fallback` where nothing is plain. A Google API that is off is said as what to do (`apiOff`). `details` is
 * what the tool said, cleaned (`cleanDetails`), where it says more than the line shown (`saysNoMore`).
 */
export function failureCopy(reason: unknown, fallback: string, from: "hub" | "tool" = "tool"): FailureCopy {
  const say = (line: string) => (from === "tool" ? toolFailureWords(upTo(line, LINE_MOST), "") : plainWords(upTo(line, LINE_MOST), ""));
  // Plain words (the hub's own sentences, a tool's one line) are said whole, every sentence of them ("X refused this
  // API key. Check it was copied whole, or make a new one."), as they always were; only a terminal's noise or a
  // stack trace is read a line at a time.
  let summary = apiOff(reason) || (noisy(reason) || traced(reason) ? "" : say(redact(reason)));
  for (const line of summary ? [] : sayingLines(reason).slice(0, 8)) {
    summary = say(line);
    if (summary) break;
  }
  return copyAs(reason, unled(summary) || fallback);
}

/** A failure said as `summary`, words chosen for it already: `details` is what was said in full, as `failureCopy` keeps it. */
export function copyAs(reason: unknown, summary: string): FailureCopy {
  const details = cleanDetails(reason);
  return { summary, details: details && !saysNoMore(details, summary) ? details : "" };
}
