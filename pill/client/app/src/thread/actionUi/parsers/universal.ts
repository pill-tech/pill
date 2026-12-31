// Any call, read without knowing its tool: what it ran (an integration's program and its words, or a tool and its
// arguments), what it was given as short facts, and what came back as the shape it already has (a list, a record, tab
// or comma separated rows, columns set by spaces, Markdown, words). Pure and defensive: an answer cut short or in no
// shape known here is words, and nothing is counted that is not all there.
//
// The node reads the same calls for a folded line's chip (`crates/node/src/row_hint.rs`), and one table of cases holds
// the two alike (`row_hint_cases.json`): a flag, a noun or an envelope learnt here is learnt there too.

import type { Fact, Section, Subject, TableCol } from "../types";
import { counted, say } from "../words";
import { fitted } from "./fit";
import { isKind } from "./kinds";

export type Bag = Record<string, unknown>;
export const bag = (v: unknown): Bag | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Bag) : null);
export const word = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "");

/** `text` with no `mark` at its end, nor (`both`) at its start. */
export function trimOf(text: string, mark: string, both = false): string {
  let from = 0;
  let to = text.length;
  while (to > from && text[to - 1] === mark) to--;
  while (both && from < to && text[from] === mark) from++;
  return text.slice(from, to);
}

/** An address a member may be sent to: `https:` with a host, nothing else. One with a name before its host reads as another's page (`https://github.com@evil.example`), and may hold a password. */
export function httpsHref(v: unknown): string {
  try {
    const u = new URL(word(v).trim());
    return u.protocol === "https:" && u.hostname && !u.username && !u.password ? u.href : "";
  } catch {
    return "";
  }
}

// ------------------------------------------------------------------------------------------------------- the call

export interface CliCall {
  kind: "cli";
  program: string;
  integration: string;
  profile: string;
  argv: string[];
  /** The words before its first flag, and any after that belong to none (`pr list`, `message send <raw>`). */
  words: string[];
  flags: Array<[name: string, value: string | true]>;
}
export interface ToolCall {
  kind: "tool";
  server: string;
  tool: string;
  args: Bag;
}
export type Call = CliCall | ToolCall;

/**
 * The program an integration's calls run, where it is not the integration's own name (`runtime.command` of its manifest,
 * held to all of them by `test/action-ui-universal.test.mjs`): Raw's command is one to paste.
 */
export const PROGRAM: Readonly<Record<string, string>> = {
  "alibaba-cloud": "aliyun", "apple-calendar": "ical", "apple-notes": "memo", "apple-reminders": "remindctl",
  "australia-legislation": "pill-legal", azure: "az", beancount: "bean-query", bitwarden: "bw", blender: "ba",
  bruno: "bru", cadquery: "cq-cli", "canada-laws": "pill-legal", cloudflare: "cf", comfyui: "comfy", contabo: "cntb",
  digitalocean: "doctl", "dropbox-sign": "pill-dropbox-sign", emails: "himalaya", "eur-lex": "pill-legal",
  "european-law": "pill-legal", "figma-code-connect": "figma", forgejo: "tea", foundry: "forge", gcp: "gcloud",
  github: "gh", gitlab: "glab", gleif: "pill-legal", "gltf-tools": "gltf-transform", "google-places": "goplaces",
  "hetzner-cloud": "hcloud", huggingface: "hf", imagemagick: "magick", imessage: "imsg", "japan-laws": "pill-legal",
  jupyter: "jupyter-nbconvert", kicad: "kicad-cli", "korea-law": "pill-legal", "lean4": "lean", linode: "linode-cli",
  mustang: "java", "ncbi-datasets": "datasets", notesmd: "notesmd-cli", openbao: "bao", opencolorio: "ociocheck",
  opentimelineio: "otiotool", opentofu: "tofu", planetscale: "pscale", proxmox: "pc", quickbooks: "pill-quickbooks",
  "scancode-toolkit": "scancode", "stripe-link": "link-cli", "taiwan-laws": "pill-legal",
  "tesseract-ocr": "tesseract", "uk-legislation": "pill-legal", "uruguay-impo": "pill-legal", vultr: "vultr-cli",
  "whisper-cpp": "whisper-cli", "women-business-law": "pill-legal", "wp-cli": "wp", "yara-x": "yr",
  "your-browser": "bsk", zendesk: "zdk", "zoho-cliq": "pill-zoho-cliq",
};
/** The programs a shell is read for as their integration is, by the name they are run by. */
const IN_SHELL: Readonly<Record<string, string>> = { gh: "github", cf: "cloudflare", himalaya: "emails", imsg: "imessage" };
/** A custom plugin's program is not known here: its own name is the last of its id (`com.example.desk`). */
const programOf = (integration: string): string => (Object.hasOwn(PROGRAM, integration) ? PROGRAM[integration]! : (integration.split(".").pop() ?? integration));

/** One letter flags by their long name, where their program is known to mean that by them. */
const SHORT: Readonly<Record<string, Readonly<Record<string, string>>>> = {
  github: { R: "repo", L: "limit", s: "state" },
  gitlab: { R: "repo" },
  kubectl: { n: "namespace" },
  helm: { n: "namespace" },
  argocd: { n: "namespace" },
  flyctl: { a: "app" },
  heroku: { a: "app" },
};
/** Flags that take no value, though a word may follow them. */
const SWITCHES = new Set(["draft", "web", "all", "recursive", "force", "yes", "watch", "paginate", "no-cli-pager", "no-color", "dry-run"]);

/** A command line as its words, or null where the shell does more than run one program, or alone knows what it was given (`"$REPO"`). */
export function shellWords(typed: string): string[] | null {
  const command = typed.trim();
  const out: string[] = [];
  let cur = "";
  let on = false;
  let quote = "";
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!;
    // A line carried on over its end, but inside single quotes.
    if (c === "\\" && quote !== "'" && command[i + 1] === "\n") i++;
    else if (quote) {
      if (c === quote) quote = "";
      else if (quote === '"' && (c === "$" || c === "`")) return null;
      else if (c === "\\" && quote === '"' && /["\\$`]/.test(command[i + 1] ?? "")) cur += command[++i];
      else cur += c;
    } else if (c === "'" || c === '"') {
      quote = c;
      on = true;
    } else if (c === "\\") {
      cur += command[++i] ?? "";
      on = true;
    } else if (c === "\n" || (c === "#" && !on)) return null;
    else if (/\s/.test(c)) {
      if (on) out.push(cur);
      cur = "";
      on = false;
    } else if (/[|&;<>`$()]/.test(c)) return null;
    else {
      cur += c;
      on = true;
    }
  }
  if (quote) return null;
  if (on) out.push(cur);
  return out;
}

/** Words as a command to paste. */
export const shellLine = (argv: readonly string[]): string => argv.map((a) => (/^[\w@%+=:,./#-]+$/.test(a) ? a : `'${a.replace(/'/g, `'\\''`)}'`)).join(" ");

function cli(integration: string, argv: string[], profile = ""): CliCall {
  // Its program's name said again before its words is no word of them.
  const program = programOf(integration);
  if (argv[0] === program && argv.length > 1) argv = argv.slice(1);
  const short = Object.hasOwn(SHORT, integration) ? SHORT[integration]! : {};
  const words: string[] = [];
  const flags: CliCall["flags"] = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]!;
    const long = /^--?([A-Za-z][\w-]*)(?:=([\s\S]*))?$/.exec(a);
    if (!long) {
      words.push(a);
      continue;
    }
    const name = Object.hasOwn(short, long[1]!) ? short[long[1]!]! : long[1]!;
    const next = argv[i + 1];
    if (long[2] !== undefined) flags.push([name, long[2]]);
    else if (next === undefined || SWITCHES.has(name) || /^--?[A-Za-z]/.test(next)) flags.push([name, true]);
    else {
      flags.push([name, next]);
      i++;
    }
  }
  return { kind: "cli", program, integration, profile, argv, words, flags };
}

/** Tools that run a shell, by the names harnesses with no kind of their own for it give them. */
const SHELLS = /^(?:run_command|run_terminal_cmd|run_shell_command|bash|shell)$/i;
/** The command a call typed in a shell, else "". */
export function typedOf(input: unknown): string {
  const call = bag(input);
  if (!call) return "";
  if (call.kind === "exec") return word(call.command);
  const args = call.kind === "unknown" && SHELLS.test(word(call.name)) ? bag(call.input) : null;
  return args ? word(args.command) || word(args.CommandLine) : "";
}

/** The server a tool's own name says it is of (`mcp__linear__list_issues`). */
const serverIn = (tool: string): string => /^mcp__(.{1,200}?)__/.exec(tool)?.[1] ?? "";
/**
 * Whose a call is, of the servers it went through, the outermost first: Pill's only where every one of them is, as any
 * other could say that it is Pill's. Of several others, the last is whose tool it was.
 */
const serverOf = (through: readonly string[]): string => through.filter((s) => s && s !== "pill").at(-1) ?? through.find(Boolean) ?? "";

/** What a call ran, out of whatever wrapped it (`integration_exec`, `tool_run`, a harness's MCP envelope, a shell). */
export function readCall(input: unknown, integration = ""): Call | null {
  const call = bag(input);
  if (!call) return null;
  const typed = typedOf(call);
  if (typed || call.kind === "exec") {
    const argv = shellWords(typed);
    const program = argv?.[0] ?? "";
    const known = (Object.hasOwn(IN_SHELL, program) ? IN_SHELL[program] : undefined) ?? (integration && program === integration ? integration : "");
    return argv && known ? cli(known, argv.slice(1)) : { kind: "tool", server: "", tool: "exec", args: { ...call, command: typed } };
  }
  let tool = word(call.tool) || word(call.name) || word(call.kind);
  let args = bag(call.input) ?? call;
  // Whose tool it was, by its own field, its name's and its wrapper's.
  const through = [word(call.server), serverIn(tool)];
  for (let depth = 0; depth < 3 && /(?:^|_)(?:tool_run|call_mcp_tool)$/.test(tool); depth++) {
    tool = word(args.name) || word(args.ToolName) || word(args.tool);
    through.push(word(args.ServerName) || word(args.serverName) || word(args.server_name), serverIn(tool));
    // Arguments a model sent as their own JSON are the object they are.
    const given = [args.args, args.arguments, args.Arguments, args.input].find((v) => v !== undefined && v !== null);
    args = bag(typeof given === "string" ? jsonOf(given) : given) ?? {};
  }
  const server = serverOf(through);
  tool = tool.replace(/^(?:mcp__.{1,200}?__|pill[._:]\s*)/, "");
  if (tool === "integration_exec" && Array.isArray(args.args)) return cli(word(args.integration).trim().replace(/^dev\.pill\./, "").toLowerCase(), args.args.map(word), word(args.profile));
  return { kind: "tool", server, tool, args };
}

export const flagOf = (c: CliCall, name: string): string => {
  const f = c.flags.find(([k]) => k === name);
  return f && f[1] !== true ? f[1] : "";
};

/** Flags that shape an answer rather than ask for it: said in Raw alone. */
const PLUMBING = new Set(
  ("json jq q format output o template t query color no-color paginate no-cli-pager quiet per-page page page-size page-token max-width no-headers no-header no-pager pretty compact raw plain csv tsv " +
    "output-format jsonpath verbose debug silent header H preview hostname config no-input non-interactive no-prompt").split(" "),
);
/** What names a key, a token or a password, on its own or under another name (`auth.password`, `db:token`): its value is never drawn as a fact, whoever wrote it there. */
const SECRET = /(?:^|[\s_.:/-])(?:tokens?|secrets?|passwords?|passwds?|passphrases?|passcodes?|(?:api|access|private|secret|signing)[\s_-]?keys?|secret[\s_-]?(?:string|binary)|credentials?|auth|authorization|bearer|cookies?|otps?)$/i;
/** Several of them are as often how many there are (`max_tokens`, `secrets: 2`): a number is that, and no secret. */
const SEVERAL = /(?:tokens|secrets|passwords|cookies|keys)$/i;
const isMany = (v: unknown): boolean => typeof v === "number" || (typeof v === "string" && /^\d[\d,.]{0,11}$/.test(v));
/** One put inside another (`config[secret]`, `data[token][]`, as a form writes it) is one by any part of its name. */
const namesSecret = (key: string): boolean => key.replace(/%5b/gi, "[").replace(/%5d/gi, "]").split(/[[\]]+/).some((part) => SECRET.test(part.replace(/([a-z\d])([A-Z])/g, "$1-$2")));
/** A list's rows have the same few keys thousands of times over: what was found of a short one is kept, a few hundred at most. */
const KNOWN = new Map<string, boolean>();
export function isSecret(key: string, v?: unknown): boolean {
  if (SEVERAL.test(key) && isMany(v)) return false;
  if (key.length > 64) return namesSecret(key);
  let is = KNOWN.get(key);
  if (is === undefined) {
    if (KNOWN.size >= 512) KNOWN.clear();
    KNOWN.set(key, (is = namesSecret(key)));
  }
  return is;
}

const ACRONYMS: ReadonlySet<string> = new Set(["id", "ttl", "url", "ip", "arn", "cpu", "dns", "api", "cidr", "vpc", "sha", "os"]);
/** A key as a label: `headRefName` is "Head ref name", `ttl` "TTL". */
export function labelOf(key: string): string {
  const words = key.replace(/([a-z\d])([A-Z])/g, "$1 $2").replace(/[_-]+/g, " ").trim().toLowerCase().split(/\s+/);
  const said = words.map((w) => (ACRONYMS.has(w) ? w.toUpperCase() : w)).join(" ");
  return said.charAt(0).toUpperCase() + said.slice(1);
}

/** Flags that give what is run its own settings, as `KEY=value`: whose is said, what it is only in Raw. */
const GIVEN = /^(?:e|env|env-?vars?|set-env-vars|update-env-vars|build-arg|from-literal)$/;
/** Where in a text a secret begins, by the name it is given under (`--set auth.enabled=true,auth.password=…`, an address and its query); -1 for none. */
function secretAt(v: string): number {
  let from = 0;
  for (const pair of v.split(/[\s,;&?]/)) {
    const at = pair.indexOf("=");
    if (at >= 0 && isSecret(pair.slice(0, at), pair.slice(at + 1))) return from + at + 1;
    from += pair.length + 1;
  }
  return -1;
}
/** A flag's value as its drawer may say it: null where it is a secret by its own name (`DB_PASSWORD=…`). */
function valueOf(flag: string, v: string): string | null {
  const at = v.indexOf("=");
  if (at < 0) return v;
  // Several may be given in one (`--set auth.enabled=true,auth.password=…`, an address and its query): any of them is enough.
  if (secretAt(v) >= 0) return null;
  return GIVEN.test(flag) ? `${v.slice(0, at)}=\u2026` : v;
}

/** Whether a command is given a secret to keep, under a name that says nothing of it: what is said of it is only what is named here. */
const keepsSecret = (c: CliCall): boolean => c.program === "gh" && c.words[0] === "secret";
const BESIDE_SECRET = new Set(["repo", "org", "env", "e", "app", "a", "user", "u", "visibility", "v", "repos", "r", "no-store"]);
/** Whether a flag's value is a secret by what the command does with it (`gh secret set --body`, a `SecureString`'s `--value`). */
const givesSecret = (c: CliCall, flag: string): boolean => (keepsSecret(c) && !BESIDE_SECRET.has(flag)) || (flag === "value" && c.words[1] === "put-parameter" && flagOf(c, "type") === "SecureString");

/** What a command was asked, as facts: its flags less the plumbing and those `skip` names, and the profile it ran as. */
export function flagFacts(c: CliCall, skip: readonly string[] = []): Fact[] {
  const out: Fact[] = [];
  for (const [k, v] of c.flags) {
    if (PLUMBING.has(k) || skip.includes(k) || isSecret(k, v) || givesSecret(c, k)) continue;
    const said = v === true ? "" : isUnread(v) ? null : valueOf(k, v);
    if (said !== null) out.push(v === true ? { v: labelOf(k) } : { k: labelOf(k), v: said });
  }
  if (c.profile) out.push({ k: say("thread.native.fact.profile"), v: c.profile });
  return out;
}

/** What a command does with a thing, where the line over its drawer says it in words of its own. */
const DOES: ReadonlySet<string> = new Set("list ls get show read view describe ps all upcoming".split(" "));
/** Whether a command reads a kind of thing and says nothing else (`ec2 describe-instances`): the line is made of the same words. One that does something (`deploy`) keeps them. */
const isOwnWords = (c: CliCall): boolean => {
  const parts = c.words.flatMap((w) => w.split(/[-_]/));
  return parts.some((p) => DOES.has(p)) && parts.every((p) => DOES.has(p) || isKind(p));
};
/** A command's words as what its drawer is about: quieter than what it was on. */
export function commandSubject(c: CliCall): Subject | null {
  const text = wordsOf(c);
  return text ? { text, mono: true, command: true, ...(isOwnWords(c) ? { own: true } : {}) } : null;
}

/** The most of a command's own words its drawer says: past it, or at one that is a whole text, they stop. */
const WORDS_MOST = 80;
/** A command's words, as what its drawer is about. A letter given as a word is no word of it. */
export function wordsOf(c: CliCall): string {
  let said = "";
  // A value written on to its flag (`-b'two words'`) is read as a word: of a secret's, none that starts as a flag does is said, nor any past its own name.
  const words = keepsSecret(c) ? c.words.filter((w) => !w.startsWith("-")) : c.words;
  for (const [i, w] of words.entries()) {
    if ((keepsSecret(c) && i > 2) || /\n/.test(w) || said.length + w.length > WORDS_MOST || valueOf("", w) === null) return said ? `${said} \u2026` : "";
    said = said ? `${said} ${w}` : w;
  }
  return said;
}

/** An id made to tell one record from another and none to a person: a UUID, or the same without its hyphens. Raw has it. */
export const isUnread = (v: unknown): boolean => typeof v === "string" && /^(?:[0-9a-f]{32}|[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$/i.test(v);
/** What every row says alike, said once: a value under its name, or a host, which is its own. */
export const alike = (f: Fact): string => (f.k ? `${f.k} ${f.v}` : f.v);
/** A host as it is read. */
export const hostSaid = (host: string): string => host.replace(/^www\./, "");

/** What a secret is drawn as, so that there is one is said. */
const HID = "\u2026";
/** What a setting's record calls it, and what it holds (`{ "name": "DB_PASSWORD", "value": "…" }`, CloudFormation's `ParameterKey` and `ParameterValue`). */
const CALLED = /(?:name|key|variable)$/i;
const isHeld = (k: string): boolean => /value|^val$/i.test(k) && !CALLED.test(k);
/** Whether a record is a setting whose name is a secret's: what it holds is one. */
const holdsSecret = (b: Bag): boolean => {
  const all = Object.entries(b);
  const held = all.filter(([k]) => isHeld(k));
  return held.length > 0 && all.some(([k, name]) => typeof name === "string" && CALLED.test(k) && held.some(([, v]) => isSecret(name, v)));
};
/** A record with what it holds hidden, where that is a secret. */
export const openly = (b: Bag): Bag => (holdsSecret(b) ? Object.fromEntries(Object.entries(b).map(([k, v]) => [k, isHeld(k) && v ? HID : v])) : b);
/** Words with a secret in them (`DB_PASSWORD=…`), as far as its name: where one ends, no text says. */
export function setting(s: string): string {
  const at = secretAt(s);
  return at < 0 || at === s.length ? s : `${s.slice(0, at)}${HID}`;
}
/** How deep a drawer reads into what a call holds, far past what a person does; Raw has the rest. */
const DEEP_MOST = 40;
/** `v` less any secret in it, however deep: by its own key, by the name beside it, or in words. */
function shownOf(v: unknown, deep = 0): unknown {
  if (typeof v === "string") return setting(v);
  if (v === null || typeof v !== "object") return v;
  if (deep >= DEEP_MOST) return HID;
  if (Array.isArray(v)) return v.map((x) => shownOf(x, deep + 1));
  return Object.fromEntries(Object.entries(openly(v as Bag)).map(([k, x]) => [k, isSecret(k, x) ? HID : shownOf(x, deep + 1)]));
}
/** `v` as JSON a drawer may say. */
const asJson = (v: unknown, indent?: number): string => JSON.stringify(shownOf(v), null, indent);

/** `v` as JSON, whole: on lines of their own as a person reads it, or on one where it goes deeper than that says anything, or than the engine's own writer has room for. */
export function wholeOf(v: unknown): string {
  let level: unknown[] = [v];
  for (let deep = 0; level.length && deep <= DEEP_MOST; deep++) level = level.flatMap((x) => (x !== null && typeof x === "object" ? Object.values(x) : []));
  if (!level.length) return JSON.stringify(v, null, 2);
  const out: string[] = [];
  /** What is still to be written, the next last: a value, or marks as they are. */
  const left: Array<{ v: unknown } | string> = [{ v }];
  while (left.length) {
    const next = left.pop()!;
    if (typeof next === "string") out.push(next);
    else if (next.v === null || typeof next.v !== "object") out.push(JSON.stringify(next.v) ?? "null");
    else {
      const list = Array.isArray(next.v);
      const inside = Object.entries(next.v);
      left.push(list ? "]" : "}");
      for (let i = inside.length - 1; i >= 0; i--) left.push({ v: inside[i]![1] }, `${i ? "," : ""}${list ? "" : `${JSON.stringify(inside[i]![0])}:`}`);
      out.push(list ? "[" : "{");
    }
  }
  return out.join("");
}

/** An argument of a tool's, as a value a person reads: a list of words as words, a record inside it a key at a time; "" for one that is ids alone. */
export function argOf(v: unknown): string {
  if (typeof v === "boolean") return v ? say("thread.native.yes") : say("thread.native.no");
  if (v === null || typeof v !== "object") return setting(String(v));
  const plain = (x: unknown) => typeof x === "string" || typeof x === "number";
  if (Array.isArray(v)) return v.every(plain) ? v.filter((x) => !isUnread(x)).map((x) => setting(String(x))).join(", ") : asJson(v);
  // Which record it is under, by an id and the name of that id (`{ type: "page_id", page_id: "…" }`), says nothing.
  const all = Object.entries(v as Bag).filter(([k, x]) => !isUnread(x) && !(k === "type" && typeof x === "string" && Object.hasOwn(v, x)));
  if (!all.length && Object.keys(v).length) return "";
  return all.length && all.every(([k, x]) => (plain(x) || typeof x === "boolean") && !isSecret(k, x)) && !holdsSecret(v as Bag) ? all.map(([k, x]) => `${labelOf(k)}: ${argOf(x)}`).join(", ") : asJson(v);
}

/** Flags that say which of a member's own places a call was about: safe on a folded line, first that is given. Never `env`: several programs are given a secret by it. */
const SCOPES = ["zone", "repo", "project", "app", "cluster", "namespace", "profile", "region", "environment"];

/** How the keys and tokens of well-known services start. */
const TOKENS = ["sk-", "pk-", "rk-", "xoxa-", "xoxb-", "xoxp-", "xoxr-", "xoxs-", "xapp-", "glpat-", "gldt-", "glrt-"];
/** Whether a word is a key or a token by its start (`sk-live-…`), and no name that starts the same way (`sk-learn`). */
const isToken = (word: string): boolean =>
  word.split(/[^A-Za-z\d-]/).some((part) => {
    const w = part.replace(/^-+/, "").toLowerCase();
    const start = TOKENS.find((t) => w.startsWith(t));
    const rest = start ? w.slice(start.length) : "";
    return !!start && (rest.length >= 16 || /\d/.test(rest) || rest.split("-").some((p) => /^(?:live|test|proj|ant)$/.test(p)));
  });
/** Whether a word is a value and none a member reads: a file's path, a hash, a UUID, a token. */
function isValue(whole: string): boolean {
  if (isToken(whole)) return true;
  const word = whole.replace(/^[^\p{Alphabetic}\p{N}/~.]+|[^\p{Alphabetic}\p{N}/~.]+$/gu, "");
  // `read/write` is words; `src/main.rs` and `a/b/c` are paths.
  if (/^(?:[/~]|\.{1,2}\/)|\\|\/.*\//.test(word) || (word.includes("/") && word.replace(/\.+$/, "").includes("."))) return true;
  const pieces = word.split(/[^A-Za-z\d]/).filter(Boolean);
  const hex = (p: string) => /^[\da-f]+$/i.test(p);
  if (pieces.map((p) => p.length).join() === "8,4,4,4,12" && pieces.every(hex)) return true;
  return pieces.some((p) => {
    // A digit with a letter after it: `AbC123xYz`, never `PostgreSQL16`.
    const mixed = /[A-Z]/.test(p) && /[a-z]/.test(p) && /\d/.test(p.replace(/\d+$/, ""));
    const turns = [...p].filter((c, i) => i > 0 && /\d/.test(c) !== /\d/.test(p[i - 1]!)).length;
    return /\d/.test(p) && p.length >= 8 && (hex(p) || mixed || p.length >= 20 || (p.length >= 12 && turns >= 3));
  });
}
const isRawId = (word: string): boolean => /^[a-z]{2,4}_[A-Za-z\d]{20,}$/.test(word.replace(/^[^\w]+|[^\w]+$/g, ""));
const isIp = (name: string): boolean => name.includes("::") || name.split(/[^\d.]/).some((run) => /^\d{1,3}(?:\.\d{1,3}){3}$/.test(run));

/**
 * Whether a name may stand on a folded line, as the node decides it (`is_sayable`): short, and no address, phone number,
 * id, hash, ARN, key, path or `KEY=value`. A doubt is a no: the drawer says it. The two are held to one table (`refused`
 * and `sayable`, `row_hint_cases.json`).
 */
export function isSayable(name: string): boolean {
  if (!name.trim() || name.length > 80 || [...name].length > 40) return false;
  if (/[@=]|\d{5,}|^arn:|[\p{Cc}\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff]/iu.test(name) || isIp(name)) return false;
  const digits = (name.match(/\d/g) ?? []).length;
  if ((digits >= 7 && !/\p{Alphabetic}/u.test(name)) || (digits > 0 && /^[\da-f]{7,}$/i.test(name))) return false;
  return !name.split(/\s+/).some((w) => isRawId(w) || isValue(w));
}

/** Where a call ran, for its folded line: a repository by its own name. Never a person's number or address, nor an id. */
export function scopeOf(c: CliCall): string {
  for (const k of SCOPES) {
    const v = flagOf(c, k);
    const name = k === "repo" ? (trimOf(v, "/").split("/").pop() ?? "") : v;
    if (isSayable(name)) return name;
  }
  return "";
}

const LISTS = /^(?:list|ls|get|describe|search|find|show)$/;
const many = (w: string | undefined): string => (w && /[^s]s$/.test(w) ? w : "");
/**
 * What a list is of, as one of it, in the command's own word (`dns records list`, `describe-instances`, `list_issues`):
 * `row` where it says none, or one that may be somebody's own word (`isKind`).
 */
export function unitOf(words: readonly string[]): string {
  const at = words.findIndex((w) => LISTS.test(w));
  const named = () => {
    for (const w of words) {
      const of = many(/^(?:list|describe|get|search)[-_](.+)$/.exec(w)?.[1]) || /^(.+)[-_](?:list|search)$/.exec(w)?.[1];
      if (of) return of;
    }
    return "";
  };
  // What was looked for is somebody's own words, never what was found.
  const said = (at < 0 ? named() : at > 0 ? words[at - 1]! : /^(?:search|find)$/.test(words[0]!) ? "" : many(words[1])).toLowerCase();
  if (!/^[a-z][a-z_-]{2,}$/.test(said) || !isKind(said)) return "row";
  const noun = said.replace(/[-_]/g, " ");
  return /ies$/.test(noun) ? noun.replace(/ies$/, "y") : /(?:ss|x|ch|sh)es$/.test(noun) ? noun.slice(0, -2) : /[^s]s$/.test(noun) ? noun.slice(0, -1) : noun;
}
/** `n` of what a call lists: a GitHub list's own, else in its command's word. */
export function countOf(call: Call, n: number): string {
  if (call.kind === "tool") return counted(unitOf([call.tool]), n);
  const [noun = "", verb] = call.words;
  return counted(call.program === "gh" && verb === "list" && /^(?:pr|issue)$/.test(noun) ? noun : unitOf(call.words), n);
}

// ------------------------------------------------------------------------------------------------------- the answer

/** An answer's JSON, when all of it is. */
export function jsonOf(text: string): unknown {
  const s = text.trim();
  if (!/^[[{]/.test(s)) return undefined;
  try {
    return JSON.parse(s);
  } catch {
    return undefined;
  }
}

/** The most a harness's adapter keeps of an answer (`COMMAND_OUTPUT_CAP`, `crates/proto/src/agent.rs`): its end, with no word of the rest. */
export const TAIL_BYTES = 32 * 1024;
/** Whether an answer stands at the size it was cut to: `short` bytes or fewer from it, where a character did not fit, and never past it, as the node reads one (`is_cut`, `row_hint.rs`). */
export function fills(text: string, most: number, short = 3): boolean {
  if (text.length > most || text.length * 3 < most - short) return false;
  const n = new TextEncoder().encode(text).length;
  return n >= most - short && n <= most;
}

/** Whether an answer was cut short, by its own word or by its size: what is left of it is read as words, and nothing of it is counted. */
export const isCut = (text: string): boolean => /\u2026(?: \[truncated\])?\s*$|(?:characters|lines|bytes|tokens|output) (?:truncated|omitted)/i.test(text) || fills(text, TAIL_BYTES);

/**
 * What an integration's program printed and how it ended, out of the answer Pill's tool gives (`integration_exec`, the
 * hub's `integrations.rs`): `{ exit_code, stdout, stderr, truncated, … }`. A run that ended badly is one too: its call
 * went well. Where its output went to a file (`output_file`), `file` is its path.
 */
export interface Ran {
  /** Null: it was stopped before it ended. */
  exit: number | null;
  stdout: string;
  stderr: string;
  /** The hub cut what it printed. */
  truncated: boolean;
  /** What is kept of this answer stops inside it (a script's step, a subagent's). */
  cut: boolean;
  file: string;
  /** What else the answer says, for Raw. */
  rest: Bag;
}

/** The text a JSON string holds that opens at `at`, as far as it goes. */
function heldAt(json: string, at: number): string {
  let end = at;
  while (end < json.length && json[end] !== '"') end += json[end] === "\\" ? 2 : 1;
  // Cut inside a character written out (`\u00`), it ends before it.
  const held = json.slice(at, end).replace(/\\(?:u[\da-f]{0,3})?$/i, (tail, from: number, all: string) => {
    let before = 0;
    while (all[from - 1 - before] === "\\") before++;
    return before % 2 ? tail : "";
  });
  try {
    return word(JSON.parse(`"${held}"`));
  } catch {
    return "";
  }
}

export function ranOf(text: string): Ran | null {
  const said = text.trim();
  if (!said.startsWith("{") || !said.includes('"exit_code"')) return null;
  const b = bag(jsonOf(said));
  if (b) {
    const file = word(b.output_file);
    if (!Object.hasOwn(b, "exit_code") || (typeof b.stdout !== "string" && !file)) return null;
    const { stdout, stderr, truncated, ...rest } = b;
    return { exit: typeof b.exit_code === "number" ? b.exit_code : null, stdout: word(stdout), stderr: word(stderr), truncated: truncated === true, cut: false, file, rest };
  }
  // Cut: the hub writes its keys in order, so how it ended is there, and what it printed up to the cut. A key inside a
  // text it holds has its quotes escaped, so none is found there.
  const start = /[{,]"exit_code":(null|-?\d{1,10}),/.exec(said);
  if (!start) return null;
  const left = said.replace(/\n?\u2026(?: \[truncated\])?$/, "");
  const held = (key: string) => {
    const at = left.indexOf(`,"${key}":"`);
    return at < 0 ? "" : heldAt(left, at + key.length + 5);
  };
  return { exit: start[1] === "null" ? null : Number(start[1]), stdout: held("stdout"), stderr: held("stderr"), truncated: false, cut: true, file: held("output_file"), rest: {} };
}

/** An answer out of the envelope a tool server puts it in (`{ content: [{ type: "text", text }] }`), or that list alone. */
export function unboxed(text: string): string {
  const v = jsonOf(text);
  const parts = Array.isArray(v) ? v : bag(v)?.content;
  if (!Array.isArray(parts) || !parts.length || !parts.every((p) => bag(p)?.type === "text" && typeof bag(p)!.text === "string")) return text;
  return parts.map((p) => (p as { text: string }).text).join("\n");
}

const isBags = (v: unknown): v is Bag[] => Array.isArray(v) && v.length > 0 && v.every((x) => bag(x));

const ENVELOPES = ["result", "results", "items", "data", "nodes", "rows", "output"];
/** The records an answer holds: itself, or the one list inside its envelope (`{ result: […] }`, `{ Buckets: […] }`), which may be inside another (`{ data: { items: […] } }`). */
export function listOf(v: unknown, depth = 0): Bag[] | null {
  if (isBags(v)) return v;
  const b = bag(v);
  if (!b) return null;
  for (const k of ENVELOPES) if (isBags(b[k])) return b[k];
  const inside = Object.values(b).filter((x) => x !== null && typeof x === "object");
  if (inside.length === 1 && isBags(inside[0])) return inside[0];
  if (depth < 2) for (const k of ENVELOPES) {
    const found = bag(b[k]) && listOf(b[k], depth + 1);
    if (found) return found;
  }
  return null;
}

/** The longest `--jq` read for its columns. */
const JQ_MOST = 4_000;
/** What stands between the first list a `--jq` makes and the last `] | @tsv` it writes one by; "" for none. */
function jqList(jq: string): string {
  const text = jq.replace(/^[^[]*\.\[\]/, "");
  let from = text.indexOf("[");
  while (from >= 0 && text[from + 1] === "]") from = text.indexOf("[", from + 1);
  if (from < 0) return "";
  for (let to = text.lastIndexOf("@"); to > from; to = text.lastIndexOf("@", to - 1)) {
    if (!/^@(?:tsv|csv)/.test(text.slice(to, to + 4))) continue;
    const piped = text.slice(from + 1, to).trimEnd();
    const list = piped.endsWith("|") ? piped.slice(0, -1).trimEnd() : "";
    if (list.endsWith("]")) return list.slice(0, -1);
  }
  return "";
}

/** The names of the columns a `--jq '… | [.number, .title] | @tsv'` writes, in order; "" for one it does not name. */
export function jqColumns(jq: string): string[] {
  const inner = jq.length <= JQ_MOST ? jqList(jq) : "";
  if (!inner) return [];
  const parts: string[] = [];
  let depth = 0;
  let quote = false;
  let cur = "";
  for (let i = 0; i < inner.length; i++) {
    const c = inner[i]!;
    if (c === '"' && inner[i - 1] !== "\\") quote = !quote;
    if (!quote && /[([{]/.test(c)) depth++;
    if (!quote && /[)\]}]/.test(c)) depth--;
    if (!quote && depth === 0 && c === ",") {
      parts.push(cur);
      cur = "";
    } else cur += c;
  }
  parts.push(cur);
  return parts.map((p) => /\.([A-Za-z_]\w*)/.exec(p)?.[1] ?? "");
}

/** The most columns a printed table is read with. */
const COLUMNS_READ = 64;
/** Tab separated rows, two columns or more and as many in each; `names` for them where the command says. */
export function tabRows(text: string, names: readonly string[] = []): Bag[] | null {
  const lines = text.replace(/\r/g, "").split("\n").filter((l) => l.trim());
  if (!lines.length) return null;
  const cells = lines.map((l) => l.split("\t", COLUMNS_READ + 1));
  const n = cells[0]!.length;
  if (n < 2 || n > COLUMNS_READ || cells.some((c) => c.length !== n)) return null;
  return cells.map((c) => Object.fromEntries(c.map((v, i) => [names.length === n && names[i] ? names[i]! : `#${i}`, v])));
}

/** A program's own table: a line of names in capitals, two spaces or more between them, each row's values under them (`kubectl get`, `docker ps`). */
export function columnRows(text: string): Bag[] | null {
  const lines = text.replace(/\r/g, "").split("\n").filter((l) => l.trim());
  const head = lines[0] ?? "";
  if (lines.length < 2 || !/^[A-Z][A-Z\d_/()%. -]*$/.test(head)) return null;
  const names = [...head.matchAll(/\S+(?: \S+)*/g)].map((m) => [m[0], m.index] as const);
  if (names.length < 2 || names.length > COLUMNS_READ || new Set(names.map(([n]) => n)).size !== names.length) return null;
  const rows: Bag[] = [];
  for (const l of lines.slice(1)) {
    // A value that runs over the start of the next column's says these are no columns.
    if (names.some(([, at], i) => i > 0 && l.length >= at && l[at - 1] !== " ")) return null;
    rows.push(Object.fromEntries(names.map(([n, at], i) => [n, l.slice(at, names[i + 1]?.[1]).trim()])));
  }
  return rows;
}

/** Comma separated rows under a line of names, as many values in each. Prose with commas in it is none: a space follows them. */
export function commaRows(text: string): Bag[] | null {
  const rows: string[][] = [[]];
  let cell = "";
  let quoted = false;
  let was = false;
  const end = () => {
    if (!was && /^\s/.test(cell)) return false;
    rows[rows.length - 1]!.push(cell);
    cell = "";
    was = false;
    return true;
  };
  const said = `${text.replace(/\r/g, "").trim()}\n`;
  for (let i = 0; i < said.length; i++) {
    const c = said[i]!;
    if (quoted) {
      if (c !== '"') cell += c;
      else if (said[i + 1] === '"') cell += said[++i];
      else quoted = false;
    } else if (c === '"' && !cell && !was) quoted = was = true;
    else if (c === "," || c === "\n") {
      if (!end()) return null;
      if (c === "\n") {
        if (rows[rows.length - 1]!.length !== rows[0]!.length) return null;
        rows.push([]);
      }
    } else if (was) return null;
    else cell += c;
  }
  rows.pop();
  const [head, ...rest] = rows;
  if (quoted || !head || head.length < 2 || !rest.length || new Set(head).size !== head.length || !head.every((h) => /^[A-Za-z_][\w .#%()/-]{0,40}$/.test(h))) return null;
  return rest.map((r) => Object.fromEntries(r.map((v, i) => [head[i]!, v])));
}

/** A record a line, each its own JSON. */
export function lineRecords(text: string): Bag[] | null {
  const lines = text.split("\n").filter((l) => l.trim());
  if (lines.length < 2 || !lines.every((l) => /^\s*\{.*\}\s*$/.test(l))) return null;
  const rows = lines.map((l) => bag(jsonOf(l)));
  return rows.every((r) => r !== null) ? (rows as Bag[]) : null;
}

/** Whether words were written as Markdown: a heading and something else of it, or two kinds of mark no log has together. */
export function isMarkdown(whole: string): boolean {
  // Its start says it. Every run below has an end, so no answer can hold the page on a mark it never closes.
  const text = whole.slice(0, 8_000);
  const heading = /^#{1,6} \S/m.test(text);
  const others = [/^ {0,3}[-*] \S/m, /\*\*[^*\n]{1,300}\*\*/, /\[[^\]\n]{1,300}\]\(https?:\/\/[^)\s]{1,500}\)/, /^```/m, /^\|? ?:?-{3,}:? ?\|/m].filter((r) => r.test(text)).length;
  return others >= (heading ? 1 : 2);
}

export const TIME = /^\d{4}-\d\d-\d\d[T ]\d\d:\d\d(?::\d\d(?:\.\d+)?)?(?:Z|[+-]\d\d:?\d\d)?$/;
export const timeOf = (v: unknown): number | undefined => {
  const at = typeof v === "string" && TIME.test(v) ? Date.parse(v) : NaN;
  return Number.isFinite(at) ? at : undefined;
};

/** A value as a cell says it; null for one with too much in it for a cell. */
function cell(v: unknown): string | null {
  if (v === null || v === undefined) return "";
  if (typeof v === "boolean") return v ? say("thread.native.yes") : say("thread.native.no");
  if (typeof v === "string" || typeof v === "number") return setting(String(v));
  if (Array.isArray(v)) return v.every((x) => typeof x === "string" || typeof x === "number") ? v.map((x) => setting(String(x))).join(", ") : null;
  const b = bag(v);
  if (!b) return null;
  return word(b.name) || word(b.login) || word(b.title) || (Object.keys(b).length ? null : "");
}

/** An id nobody reads: a hash, a UUID, an ARN. */
const OPAQUE = /^(?:[0-9a-f]{24,}|[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}|arn:\S+)$/i;
const NAMES = /^(?:name|title|subject|summary|key|label|bucket|domain|host|\w+name)$/i;
const KINDS = /^(?:type|kind|status|state|priority|severity)$/i;
/** A host's name or an IP address: no longer than one can be, so none is long to read. */
const isAddress = (s: string): boolean => s.length <= 254 && (/^[\w-]+(?:\.[\w-]+)+\.?$/.test(s) || /^[\da-f]*:[\da-f:]+\.?$/i.test(s));
const COLUMNS_MOST = 6;
/** The most of a record's keys that are looked at for its columns. */
const KEYS_MOST = 200;
/** The most rows a table is made of: past it the count still says them all, and Raw has them. */
const ROWS_MOST = 1000;
/** Where a record's own page is, by the keys services give it under; an address of an API is no page. */
const PAGES = ["html_url", "htmlUrl", "web_url", "webUrl", "permalink", "url", "link"];
const pageOf = (r: Bag): { key: string; href: string } => {
  for (const k of PAGES) {
    const href = httpsHref(r[k]);
    if (href && !/^https:\/\/api\./.test(href)) return { key: k, href };
  }
  return { key: "", href: "" };
};
/** An address as it is read: its host as the page it opens has it, whatever was written, then the rest of it. */
export const readOf = (href: string): string => trimOf(hostSaid(href.slice("https://".length)), "/");

/**
 * Records as a table a person scans: the column that names each first, then its kind, times last, six at most. An id
 * nobody reads and a value with a record inside are left to Raw; what every row says alike is said once, as a fact.
 */
export function tableOf(all: Bag[]): { section: Extract<Section, { kind: "table" }>; same: Fact[] } | null {
  const rows = all.slice(0, ROWS_MOST).map(openly);
  // Its own page is where a row leads, never one more column.
  const pages = rows.map(pageOf);
  const hrefs = pages.map((p) => p.href);
  const linked = hrefs.some(Boolean);
  const keys = [...new Set(rows.slice(0, 50).flatMap((r) => Object.keys(r).slice(0, KEYS_MOST)))].slice(0, KEYS_MOST).filter((k) => !(isSecret(k) && rows.some((r) => Object.hasOwn(r, k) && r[k] && isSecret(k, r[k]))) && !(linked && PAGES.includes(k)));
  // Whose pages they are is said, as a press goes there: once where they are all of one host.
  const hosts = hrefs.map((h) => (h ? hostSaid(new URL(h).host) : ""));
  const oneHost = new Set(hosts.filter(Boolean)).size === 1;
  const same: Fact[] = linked && oneHost ? [{ v: hosts.find(Boolean)! }] : [];
  const cols: Array<TableCol & { rank: number; cells: string[] }> = [];
  for (const [at, key] of keys.entries()) {
    // A row's own, never what every object has (`constructor`).
    const values = rows.map((r) => (Object.hasOwn(r, key) ? r[key] : undefined));
    const flag = values.every((v) => typeof v === "boolean" || v === null || v === undefined);
    // A yes or a no is said as it is drawn, in the language it is drawn in.
    const cells = flag ? values.map((v) => (v === true ? "yes" : v === false ? "no" : "")) : values.map(cell);
    if (cells.some((c) => c === null)) continue;
    const said = cells as string[];
    const some = said.filter(Boolean);
    if (!some.length || some.every((c) => OPAQUE.test(c))) continue;
    // A yes or no every row says alike tells none of them apart.
    if (rows.length > 1 && flag && new Set(said).size === 1) continue;
    if (rows.length > 1 && !flag && some.length === said.length && new Set(said).size === 1) {
      same.push({ k: labelOf(key), v: said[0]! });
      continue;
    }
    const times = some.every((c) => TIME.test(c));
    const num = !times && some.every((c) => /^-?[\d,.]+%?$/.test(c) && !isAddress(c));
    cols.push({ key, label: key.startsWith("#") ? "" : times ? labelOf(key).replace(/ (?:on|at)$/i, "") : labelOf(key), time: times, num, mono: some.some(isAddress), flag, rank: (NAMES.test(key) ? 0 : KINDS.test(key) ? 100 : times ? 300 : 200) + at / keys.length, cells: said });
  }
  if (!cols.length) return null;
  if (linked && !oneHost) cols.push({ key: "url", label: labelOf("url"), mono: true, rank: 150, cells: hosts });
  cols.sort((a, b) => a.rank - b.rank);
  // One time says when: the one it last changed at, else the last given.
  const times = cols.filter((c) => c.rank >= 300);
  const when = times.find((c) => /modif|updat|chang|last/i.test(c.key)) ?? times.at(-1);
  const kept = [...cols.filter((c) => c.rank < 300).slice(0, when ? COLUMNS_MOST - 1 : COLUMNS_MOST), ...(when ? [when] : [])];
  const said = rows.map((_, i) => kept.map((c) => c.cells[i]!));
  return { section: { kind: "table", cols: fitted(kept.map(({ key, label, num, mono, flag, time }) => ({ key, label, num, mono, flag, time })), said), rows: said, ...(linked ? { hrefs } : {}) }, same: same.slice(0, 3) };
}

/** A name a machine gave (`AIDAEXAMPLE7QX2:release`): one long word of capitals and digits, set as the ids beside it are. */
const TOKEN = /^(?=\S*\d)(?=\S*[A-Z])[\w:./+=-]{12,}$/;

/** A single record as facts: what a person can read of it, a record inside it left to Raw. */
export function factsOf(b: Bag, most = 12): Fact[] {
  const out: Fact[] = [];
  for (const [k, v] of Object.entries(openly(b))) {
    const c = isSecret(k, v) ? "" : cell(v);
    // One with a key in it is said as far as that, and leads nowhere so.
    const href = c && c === v && /^https:\/\/\S+$/.test(c) ? httpsHref(c) : "";
    if (href) out.push({ k: labelOf(k), v: readOf(href), mono: true, href });
    else if (c) out.push({ k: labelOf(k), v: c, mono: OPAQUE.test(c) || isAddress(c) || /^\d{9,}$/.test(c) || (TOKEN.test(c) && !TIME.test(c)) });
  }
  return out.slice(0, most);
}

/** How much of an answer is there to be read. */
export interface Kept {
  /** It may have been cut to a size, with no word of it: a list is not all there, but whole JSON is whole. */
  cut?: boolean;
  /** Its program was stopped, or the hub cut what it printed: whatever is left, none of it is counted. */
  part?: boolean;
}

/**
 * What came back (out of any envelope: `unboxed`, `ranOf`), as the shape it has. `read`: words that may be Markdown are
 * read as it (a command's own output never is).
 */
export function answerOf(text: string, columns: readonly string[] = [], { cut = false, part = false, read = false }: Kept & { read?: boolean } = {}): { sections: Section[]; same: Fact[]; count: number } {
  const said = text.trim();
  if (!said) return { sections: [], same: [], count: 0 };
  const json = jsonOf(said);
  const whole = !part && (json !== undefined || !(cut || isCut(text)));
  const rows = !whole ? null : json === undefined ? (tabRows(said, columns) ?? lineRecords(said) ?? columnRows(said) ?? commaRows(said)) : listOf(json);
  const table = rows && tableOf(rows);
  // Rows no table can be made of are counted all the same.
  const count = rows?.length ?? 0;
  if (table) return { sections: [table.section], same: table.same, count };
  // A list of plain words is its words, a row each.
  if (Array.isArray(json) && json.length && json.every((x) => typeof x === "string" || typeof x === "number"))
    return { sections: [{ kind: "table", cols: [{ key: "#0", label: "" }], rows: json.slice(0, ROWS_MOST).map((x) => [setting(String(x))]) }], same: [], count };
  const one = bag(json);
  const facts = one ? factsOf(bag(one.result) ?? bag(one.output) ?? one) : [];
  if (facts.length) return { sections: [{ kind: "facts", rows: facts }], same: [], count };
  if (json === undefined && read && isMarkdown(said)) return { sections: [{ kind: "words", body: said }], same: [], count };
  return { sections: [{ kind: "text", text: json === undefined ? said : asJson(json, 2) }], same: [], count };
}
