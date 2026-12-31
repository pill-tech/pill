// What looks like a secret (Secret ask, "Answer in words and its guard"): one rule for the guard in a secret part's
// answer bar and for the thread's composer while a secret ask is open there. A guess by shape, never a block: the guard
// it raises always leaves "Send as words". It lets through what a member writes about a secret without writing one: a
// saved secret's name (`npm-publish-token`), an environment name, a branch's name, a file's path, an address, a short
// hash, one of Pill's own ids, and the request ids and commit hashes of a pasted log (`withoutLogIds`). Known and
// accepted: a full commit hash anywhere else and a path in mixed case with a digit are held; a short password and a seed
// of 16 characters pass (Open point 12). Accepted for logs too: a secret that is a bare UUID or 40 hex digits passes on a
// log's own line where nothing on it or the line before says so (`INFO using <40 hex>`), for it reads
// as a request id or a commit does; so does one a log names by a word `SAYS_SECRET` and `SAYS_SHORT` lack. In doubt a word
// is added there: an id held for nothing costs a press of "Send as words", a secret passed is kept on the device.

/** Shapes that are a secret wherever they stand in the words. */
const SHAPE: readonly RegExp[] = [
  /-----BEGIN [A-Z ]+-----/, // a key file's first line
  /\bA[KS]IA[A-Z0-9]{16}\b/, // an AWS access key
  /\bAIza[A-Za-z0-9_-]{30,}/, // a Google API key
  /\bya29\.[A-Za-z0-9_-]{12,}/, // a Google OAuth token
  /\beyJ[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{8,}/, // a JWT
  /\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/i, // a UUID
];

/**
 * A service's own start, then what reads as random: 12 or more of `A-Za-z0-9_-` with a digit or a capital among them,
 * which a name made of words lacks (`npm-publish-token` passes).
 */
const START = /\b(?:gh[pousr]|github_pat|sk|pk|rk|xox[abps]|glpat|gldt|npm)[_-]([A-Za-z0-9_-]{12,})/g;

/** One of Pill's own ids (`thr_…`, `ask_…`: three small letters, `_`, 26 of a ULID): never a secret. */
const OWN_ID = /^[a-z]{3}_[0-9A-HJKMNP-TV-Z]{26}$/;

/** 24 or more with a capital, a small letter and a digit. */
const mixed = (w: string): boolean => w.length >= 24 && /[a-z]/.test(w) && /[A-Z]/.test(w) && /\d/.test(w);

/** 32 or more hex digits in a row, a letter and a digit among them. */
const hex = (w: string): boolean => (w.match(/[0-9a-fA-F]{32,}/g) ?? []).some((x) => /[a-f]/i.test(x) && /\d/.test(x));

/** Letters and digits in one case alone (a seed, a token in base 36), random when the two change places four times or more. */
const oneCase = (w: string): boolean => /^(?:[a-z0-9]{24,}|[A-Z0-9]{24,})$/.test(w) && (w.match(/\d(?=\D)|\D(?=\d)/g) ?? []).length >= 4;

/** A log's own line: a date and a time, a time, or a level first. */
const LOG_LINE = /^\s*\[?(?:\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}|\d{2}:\d{2}:\d{2}|(?:TRACE|DEBUG|INFO|WARN|WARNING|ERROR|FATAL)\b)/;
/** This many such lines are a log, not a line or two copied with a secret in them. */
const LOG_LINES = 20;
/** What stands between a name and its id: `=`, or the closing quote and `:` of a JSON key, escaped or not. */
const BEFORE_ID = `(?:\\s*=|\\\\?["']\\s*:)\\s*\\\\?["']?`;
/** Words that say what stands on their line may be a secret: anywhere in a word, then the short ones as a word or a part of
 *  a name (`x_sig`, never `design`), then those that say so only right before an id (`access=<id>` or `"access":"<id>"`,
 *  never `GET /access`, `access: <id>` or `last_access=2026…`; `pin` before a UUID alone, for a commit is pinned so), then
 *  a name and its password (`curl -u admin:…`, `://user:…`). */
const SAYS_SECRET = new RegExp(
  [
    "key|token|secret|pass|pwd|auth|bearer|cred|cookie|sess|signature|private|seed|hmac|csrf|xsrf|nonce|salt|totp|mnemonic|licen[cs]e|hook|api[_-]?id|heroku_api|_api\\s*=",
    "(?<![a-z])(?:sig|signing|pat|otp|sid|jwt|tok)(?![a-z])",
    `(?<![a-z])(?:dd_app\\s*=|access${BEFORE_ID}(?:[0-9a-f]{8}-[0-9a-f]{4}-|[0-9a-f]{40})|pin${BEFORE_ID}[0-9a-f]{8}-[0-9a-f]{4}-)`,
    "\\s(?:-u|--user)(?:\\s+|=)?\\S+:|://[^\\s/@:]*:(?!\\d{1,5}\\b)[^\\s/]",
  ].join("|"),
  "i",
);
/** The short ones as a part of a name in camelCase: a later one (`userOtp`; never `design`, `filePath`, `requestId`), the
 *  first (`otpCode`; never `pathName`), or in capitals (`userOTP`, `JWTValue`; never `filePATH`, `outSIDE`, `SIGNAL`). */
const SAYS_SHORT = new RegExp(
  [
    "(?<=[a-z0-9])(?:Sig|Signing|Pat|Otp|Sid|Jwt|Tok)(?![a-z])",
    "(?<![A-Za-z])(?:[Ss]ig|[Ss]igning|[Pp]at|[Oo]tp|[Ss]id|[Jj]wt|[Tt]ok)(?=[A-Z])",
    "(?<![A-Z])(?:SIG|SIGNING|PAT|OTP|SID|JWT|TOK)(?![a-z]|[A-Z](?:[A-Z]|s?(?![A-Za-z0-9])))",
  ].join("|"),
);
/** A line that ends on a label, its value still to come (`api_key:`, `TOKEN="`, `the token is`). */
const ENDS_ON_LABEL = /(?:[:=]|\bis)\s?["'{[|>]*$/i;
/** A UUID or a full commit hash standing by itself: never a part of more (`x.<hex>`, `<hex>.sig`, `sha256:<hex>`,
 *  `<hex>@host`), though a sentence may end on it. */
const LOG_ID = /(?<![A-Za-z0-9_+:-]|[A-Za-z0-9_]\.)(?:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|[0-9a-f]{40})(?![A-Za-z0-9_+=@-]|[.:][A-Za-z0-9_])/g;

/**
 * The words with an ordinary log's ids left out: a UUID or a full commit hash, on a log's own line that says nothing of a
 * secret, nor follows one that does (`"api_key":` or `the token is`, the value on the next; past a blank line, only a
 * log's own line that ends so, never the words a log is pasted under), among `LOG_LINES` such lines or more. Any other
 * shape on those lines, and an id on any other line, stays.
 */
function withoutLogIds(t: string): string {
  const lines = t.split(/\r\n?|\n/);
  if (lines.length < LOG_LINES || lines.filter((l) => LOG_LINE.test(l)).length < LOG_LINES) return t;
  const says = lines.map((l) => SAYS_SECRET.test(l) || SAYS_SHORT.test(l));
  const labelled = (l: string | undefined) => !!l && LOG_LINE.test(l) && ENDS_ON_LABEL.test(l.trimEnd());
  const named = (i: number) => says[i - 1] || (!lines[i - 1]?.trim() && says[i - 2] && labelled(lines[i - 2]));
  const plain = (l: string, i: number) => LOG_LINE.test(l) && !says[i] && !named(i);
  return lines.map((l, i) => (plain(l, i) ? l.replace(LOG_ID, "") : l)).join("\n");
}

/** An address, passed over whole; not one with a name and its password in it (`https://user:…@host`). */
const ADDRESS = /^https?:(?!\/\/[^/?#@:]*:(?!\d{1,5}(?:[/?#]|$)))/i;

/** Whether words look like they hold a secret. */
export function looksSecret(s: unknown): boolean {
  const said = typeof s === "string" ? s : s === null || s === undefined ? "" : String(s);
  if (!said) return false;
  const t = withoutLogIds(said);
  if (SHAPE.some((re) => re.test(t))) return true;
  for (const m of t.matchAll(START)) if (/[A-Z0-9]/.test(m[1] ?? "")) return true;
  // A run is what stands between spaces; a piece of it is what a secret is written in. An address is passed over.
  return t
    .split(/\s+/)
    .some((run) => !ADDRESS.test(run) && run.split(/[^A-Za-z0-9+/=_-]+/).some((w) => !OWN_ID.test(w) && (mixed(w) || hex(w) || oneCase(w))));
}
