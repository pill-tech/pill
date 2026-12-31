// The thread's action language (architecture/action-language, Wave AN-3): what kind of thing an action did, the one
// outline icon each kind has, how a run of work says what it did in a line ("Read 4 files, edited 2 files, ran
// tests"), which steps are the harness's own plumbing (`visibility: "internal"`), and the display-side cleanup for an
// older transcript whose actions carry none of that (`cleanActionLabel`), and for a background command's title
// (`humanizeJobCommand`). Pure: no
// module of the app is imported but a tool's bare name (`toolId.ts`), an action's words in the app's own language
// (`actionWords.ts`) and the mark between two facts in it (`i18n/join.ts`), so `blocks.ts` and the tests read it as it is.
//
// All that reads a line (its kind, how many files, whether it ran tests, its settling) reads the English the transcript
// keeps. Only what is drawn is said in the app's language: `saidLabel`, `saidStep`, `saidVerb`, `saidJob` and the lines
// that sum up a run. Never hand one of those back to anything here.

import { factGapIn } from "../i18n/join";
import { actionWord, fileVerbSaid, jobTitleSaid, lineSaid, rollupSaid } from "./actionWords";
import { bareToolId } from "./toolId";

export { bareToolId };

/** What kind of thing an action did, as the node narrates it (`pill_proto::ActionCategory`). */
export type ActionCategory =
  | "read"
  | "edit"
  | "run"
  | "search"
  | "web"
  | "browser"
  | "board"
  | "message"
  | "wiki"
  | "task"
  | "thread"
  | "agent"
  | "memory"
  | "media"
  | "integration"
  | "other";

/** Whether a step is worth a line of its own (`normal`) or the harness's own plumbing (`internal`). */
export type ActionVisibility = "internal" | "normal";

/**
 * The one outline icon each kind of action has, from `design/sprite.svg` alone (every id here is a symbol there; the
 * tests check it).
 */
export const CATEGORY_ICON: Readonly<Record<ActionCategory, string>> = {
  read: "i-doc",
  edit: "i-edit",
  run: "i-term",
  search: "i-search",
  web: "i-link",
  browser: "i-laptop",
  board: "i-bubble",
  message: "i-bubble",
  wiki: "i-book",
  task: "i-check",
  thread: "i-users",
  agent: "i-fork",
  memory: "i-memory",
  media: "i-image",
  integration: "i-plug",
  other: "i-wrench",
};

export const ACTION_CATEGORIES: readonly ActionCategory[] = Object.keys(CATEGORY_ICON) as ActionCategory[];
const CATEGORY_SET: ReadonlySet<string> = new Set(ACTION_CATEGORIES);

/** A category as the wire says it: a kind this client does not know reads as `other`; none said, `undefined`. */
export function readCategory(v: unknown): ActionCategory | undefined {
  if (typeof v !== "string" || !v) return undefined;
  return CATEGORY_SET.has(v) ? (v as ActionCategory) : "other";
}

/** A visibility as the wire says it: anything but `internal` reads as `normal`; none said, `undefined`. */
export function readVisibility(v: unknown): ActionVisibility | undefined {
  if (typeof v !== "string" || !v) return undefined;
  return v === "internal" ? "internal" : "normal";
}

/** A tool id as the wire says it: a non-empty string, else `undefined`. */
export function readToolId(v: unknown): string | undefined {
  return typeof v === "string" && v.trim() ? v.trim() : undefined;
}

/** The icon of a kind of action. */
export const categoryIcon = (c: ActionCategory | null | undefined): string => CATEGORY_ICON[c ?? "other"] ?? CATEGORY_ICON.other;

/** A tool id's own kind, when its name says it (`read_file`, `board_post`, `mcp:betterstack:query`). */
function categoryOfTool(toolId: string): ActionCategory | null {
  const raw = bareToolId(toolId);
  if (!raw) return null;
  if (/^(mcp__|mcp:)/.test(raw)) {
    // Another server's tool: a browser's is a browser step, everything else an integration.
    return /^(mcp__|mcp:)(dia|pill_cua|browser|playwright|chrome)/i.test(raw) ? "browser" : "integration";
  }
  const t = raw.toLowerCase().replace(/[-\s]/g, "_");
  if (/^(read|read_file|readfile|view|view_file|cat|notebook_read)$/.test(t)) return "read";
  if (/^(edit|edit_file|editfile|write|write_file|writefile|multi_edit|multiedit|apply_patch|applypatch|notebook_edit|notebookedit|str_replace)$/.test(t)) return "edit";
  if (/^(exec|bash|shell|run|run_command|codemode|code_mode|execute|repl|poll|terminal)$/.test(t) || t.startsWith("job_") || t === "jobs_list") return "run";
  if (/^(search|grep|glob|find|ls|list_dir|search_files|files_find|files_list(_on_node)?|files_read_from_node)$/.test(t)) return /^files_read/.test(t) ? "read" : "search";
  if (/^(web_fetch|webfetch|web_search|websearch|fetch|perplexity_.*)$/.test(t)) return "web";
  if (/^(dia_|browser_|pill_cua|cua_|mcp_pill_cua_|mcp_dia_)/.test(t)) return "browser";
  if (/^mcp_perplexity_/.test(t)) return "web";
  if (t.startsWith("board_")) return "board";
  if (t.startsWith("wiki_")) return "wiki";
  if (/^(item_|items_|outcome_|playbook_|task_|todo)/.test(t)) return "task";
  if (/^(thread_|threads_|discussion_)/.test(t)) return "thread";
  if (/^(channel_|notice_|ask_|assistant_a2a_|send_message|sendmessage)/.test(t)) return "message";
  if (/^(recall_|memory|remember)/.test(t)) return "memory";
  if (/^(render_|image_|media_|generate_image|nano_banana)/.test(t)) return "media";
  if (/^(agent|task_agent|spawn_agent|subagent|consult_model)$/.test(t)) return "agent";
  if (/^(integration_|connection_)/.test(t)) return "integration";
  return null;
}

/** A server whose tools drive a browser or the desktop. */
const BROWSER_SERVER = /^(dia|pill_cua|pill-cua|browser|playwright|chrome|agent-browser)$/i;
/** Words a line may open with before a colon that are prose, never a server's name. */
const PROSE_LEAD = /^(note|notes|error|errors|warning|warn|info|todo|fixme|tip|hint|done|ok|fail|failed|step|result|output|summary|reason|why|plan|status|agent)$/i;
/** Words after a colon that say how something went (`build: failed`, `tests: passed`), never a tool's name. */
const STATUS_WORD =
  /^(ok|okay|done|fail|fails|failed|failing|failure|error|errored|errors|pass|passes|passed|passing|success|succeeded|successful|running|pending|queued|skipped|complete|completed|finished|started|stopped|true|false|yes|no|none|null|unknown|green|red|clean|dirty|broken|fixed|ready|blocked|stuck|timeout|cancelled|canceled|aborted)$/i;

/**
 * A label that is a tool server's call as a node before AN-2 named it (`raw` in `entries.rs::label`): `server: tool`
 * and nothing else, both lowercase words (`betterstack: query`, `pill: board_read`, `context7: resolve-library-id`, or
 * a server named for its one tool: `fetch: fetch`). Prose that opens with a word and a colon (`note: …`, `error: …`),
 * or that says how something went (`build: failed`), is not one.
 */
export function serverTool(label: string): { server: string; tool: string } | null {
  const m = /^([a-z][a-z0-9_-]*):\s*([a-z][a-z0-9_-]*)$/.exec(String(label ?? "").trim());
  if (!m || PROSE_LEAD.test(m[1]!) || STATUS_WORD.test(m[2]!)) return null;
  // A tool's own name and what it was given (`wiki_read: rules`), not a server's; a server named for its tool is one.
  if (m[1] !== m[2] && !BROWSER_SERVER.test(m[1]!) && categoryOfTool(m[1]!)) return null;
  return { server: m[1]!, tool: m[2]! };
}

/** Commands that read, search or run, by their first word. */
const READ_CMD = /^(cat|head|tail|less|more|bat|wc|stat|file|jq)$/;
const SEARCH_CMD = /^(rg|grep|egrep|fgrep|ag|find|fd|ls|tree|glob)$/;
const RUN_CMD =
  /^(cargo|npm|npx|pnpm|yarn|bun|bunx|node|deno|tsc|vite|vitest|jest|pytest|python3?|pip3?|uv|go|make|cmake|just|git|gh|docker|podman|kubectl|helm|terraform|boat|hcloud|aws|cf|curl|wget|ssh|scp|rsync|sleep|echo|sh|bash|zsh|chmod|mkdir|rm|cp|mv|touch|sed|awk|xargs|env|export|cd|swift|xcodebuild|rustc|rustup|clippy|eslint|prettier|ruff|mypy)$/;

/**
 * The kind of an action an older transcript kept without one: by its tool id when it says one, else by its label's
 * first words (a past or present verb, or a command's own first word). `other` when nothing says.
 */
export function inferLegacyCategory(label: string, toolId?: string | null): ActionCategory {
  const byTool = toolId ? categoryOfTool(toolId) : null;
  if (byTool) return byTool;
  const text = String(label ?? "").trim();
  if (!text) return "other";
  if (/^Agent(?::|$)/.test(text)) return "agent";
  if (/^(mcp__|mcp:)/.test(text)) return categoryOfTool(text.split(/\s/)[0]!) ?? "other";
  // A tool server's call as a node before AN-2 named it: `server: tool` and nothing else.
  const served = serverTool(text);
  if (served) {
    if (served.server === "pill") return categoryOfTool(served.tool) ?? "other";
    if (BROWSER_SERVER.test(served.server)) return "browser";
    // A server named for its one tool (`fetch: fetch`) is that tool's kind.
    return served.server === served.tool ? (categoryOfTool(served.tool) ?? "integration") : "integration";
  }
  const words = commandCore(text.replace(/^Running\s+/, ""));
  const first = words.split(/[\s:]/)[0] ?? "";
  // A bare tool name (`board_read`, `item_file: …`): its own kind.
  if (/^[a-z][a-z0-9]*(?:_[a-z0-9]+)+$/.test(first)) {
    const t = categoryOfTool(first);
    if (t) return t;
  }
  if (/^(?:(?:Fetch|Fetched|Fetching|Searched the web|Searching the web|Search the web|Web search|Browsed)\b|(?:Checked|Opened) https?:)/i.test(words)) return "web";
  if (/^(Clicked|Typed|Took a screenshot|Scrolled|Navigated|Used the browser)\b/i.test(words)) return "browser";
  if (/^(Read|Reading|Viewed|Viewing|Opened|Opening|Looked at|Inspected)\b/i.test(words)) return "read";
  if (/^(Edit|Edited|Editing|Wrote|Writing|Write|Change|Changed|Changing|Created|Creating|Patched|Applied|Applying|Renamed|Deleted|Removed)\b/i.test(words)) return "edit";
  if (/^(Search|Searched|Searching|Grep|Grepped|Glob|Globbed|Find|Found|Finding|Listed|Listing|Looked for)\b/i.test(words)) return "search";
  if (/^(Posted|Posting|Replied|Replying)\b/i.test(words) || /\bboard\b/i.test(words)) return "board";
  if (/\bwiki\b/i.test(words)) return "wiki";
  if (/^(Filed|Filing|Claimed|Claiming)\b/i.test(words) || /^(Update|Updated|Updating) the plan\b/i.test(words) || /^(Closed|Closing|Renewed|Renewing|Updated|Updating)\b.*\b(tasks?|outcomes?)\b/i.test(words)) return "task";
  if (/\bMemory\b|^Recall/i.test(words)) return "memory";
  if (/^(Sent|Sending|Messaged|Texted)\b/i.test(words)) return "message";
  if (/^(Ran|Running|Run|Started|Built|Building|Tested|Testing|Executed)\b/i.test(words)) return "run";
  const cmd = first.toLowerCase().replace(/^.*\//, "");
  if (READ_CMD.test(cmd)) return "read";
  if (SEARCH_CMD.test(cmd)) return "search";
  if (RUN_CMD.test(cmd) || /^[A-Z_][A-Z0-9_]*=/.test(first) || /^\.\//.test(first)) return "run";
  return "other";
}

/** What an action carries for its kind: its words, and what the node said of it. */
export interface ActionFacts {
  text: string;
  category?: ActionCategory;
  toolId?: string;
  /** How its call stands, when it says so: `failed` for one that came back so. */
  state?: string;
  /** No action of its own: it stands for this many more, said as a count and of no kind (a script's steps past those kept). */
  more?: number;
}

/**
 * An action's kind: the node's word for it, else what its label and tool say. A node before the Antigravity prefix fix
 * kept a Pill tool it did not know by its prefixed name (`pill_thread_create`, `mcp_pill_board_read`) as `other`: its
 * tool id, once the prefix is off, says its kind.
 */
export const effectiveCategory = (a: ActionFacts): ActionCategory => {
  if (a.category === "other" && a.toolId && bareToolId(a.toolId) !== a.toolId.trim()) return categoryOfTool(a.toolId) ?? "other";
  return a.category ?? inferLegacyCategory(a.text, a.toolId);
};

/** A step that is the harness's own plumbing: never a line of its own, never counted, never the live end. */
export function isInternalAction(item: { kind: string; visibility?: ActionVisibility } | null | undefined): boolean {
  return !!item && (item.kind === "action" || item.kind === "call") && item.visibility === "internal";
}

/** A test runner, by its command. */
const TEST_RUNNER = /\b(cargo\s+(?:\+\S+\s+)?(?:test|nextest)|nextest|pytest|vitest|jest|mocha|node\s+(?:--[\w-]+(?:=\S+)?\s+)*--test|bun\s+test|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?test|go\s+test|layout-lint)\b/i;
/** A label that says it ran tests ("Ran node tests", "Running Rust tests"), never a command that names a folder. */
const TESTS_SAID = /^(?:Ran|Run|Running|Reran|Rerunning)\b.*\btests\b/i;
/** A command or a label that runs tests: "mkdir test" and "cd tests" do not. */
export const isTestRun = (label: string): boolean => TEST_RUNNER.test(label) || TESTS_SAID.test(label.trim());

/** How many files a label says it touched ("Read 6 files", "Changed 3 files"): one when it says no number. Kept English alone. */
function filesSaid(label: string): number {
  const m = /\b(\d{1,4}) files\b/i.exec(label);
  const n = m ? Number(m[1]) : 1;
  return Number.isFinite(n) && n > 0 ? n : 1;
}

const counted = (n: number, one: string, many: (n: number) => string): string => (n === 1 ? one : many(n));

/** What a run counts an action as: its kind, or, for one about messages that sent none, what it did instead. */
type RollupKind = ActionCategory | "drafted" | "tried" | "unsent" | "emailDraft" | "ask";

/**
 * How the node says a message that did not go out (`action_label.rs` `OUTWARD`): it waits for a yes, it ended with an
 * error of its own, or there was nothing to do. Such a one is never counted among those sent.
 */
const NOT_SENT: ReadonlyArray<readonly [RegExp, RollupKind]> = [
  [/^Drafted .+ for approval$/, "drafted"],
  [/^Tried to /, "tried"],
  [/^Did not /, "unsent"],
];
/** What mail and chats are kept in, looked through or listed by: after a send's verb it makes a title ("Emailed search"), not a send. */
const MAIL_NOUNS =
  "drafts?|search(?:es)?|history|checks?|inbox(?:es)?|outbox|mailbox(?:es)?|folders?|labels?|filters?|rules?|triage|lookups?|emails|messages|texts|threads|chats|conversations";
/**
 * A line that says something went out to someone, once settled. The rest of the `message` kind looks, drafts or sets up.
 * The node puts "Reply draft for Dana" and "Message search" in the past too ("Replied draft …"): neither sent a thing.
 */
const SENT =
  /^(?:Sent|Resent|Emailed|Texted|Forwarded|Responded|Reacted|Notified|Reminded|Told|Messaged|Replied|Edited a (?:sent )?message|Answered an assistant message|Requested someone's location)\b/;
/** What opens as `SENT` does and sent nothing: a draft or a look, or a question looked into ("Told whether Dana replied"). */
const SENT_NOTHING: readonly RegExp[] = [
  /^(?:Messaged|Replied)\s+(?:drafts?|search|history|check)\b/i,
  /^(?:Told|Notified|Reminded)\s+(?:whether|if|when)\b/i,
];
/** A name as it is written: "Dana", "José", "O'Brien", "Anne-Marie", or one in a script with no capitals. */
const NAME = String.raw`(?:(?:\p{Lu}['\u2019])?\p{Lu}\p{M}*\p{Ll}[\p{L}\p{M}]*(?:-\p{Lu}[\p{L}\p{M}]*)?|\p{Lo}[\p{L}\p{M}]*)`;
/** Whom a send names: a name of one or two words, an address, or family as they are called. */
const WHOM = String.raw`(?:${NAME}(?:\s${NAME})?|[^\s@]+@[^\s@]+\.[\p{L}\p{N}-]+|(?:mom|mum|mama|dad|papa|grandma|grandpa)\b)`;
/** What opens the thing sent: "the invoice", "my notes". */
const THE = "(?:the|an?|this|that|these|those|my|our|your|his|her|their)";
/** A title in the past, by the mail it opens with ("Forwarded emails from accounting"): a send only if `rest` says to whom. */
const MAIL_TITLE = new RegExp(
  `^(?:Emailed|Texted|Forwarded|Responded|Notified|Reminded|Told|Messaged|Replied)\\s+(?:(?:email|message|text)\\s+)?(?<mail>(?:${MAIL_NOUNS})(?:\\s+(?:results|${MAIL_NOUNS}))*)\\b(?<rest>.*)$`,
  "is",
);
/** To whom, right after the mail or whom it came from: "to Dana", "from the landlord to accounting". */
const TO_NEXT = /^(?:\s+from\s+\S+(?:\s+(?!(?:to|about|for|on|in|with|regarding)\s)\S+){0,4})?\s+to\b/i;
/** Mail that is itself sent on, so more may be said of it before to whom. A search or a folder is not. */
const MAIL_SENT_ON = /^(?:(?:drafts?|emails|messages|texts|threads|chats|conversations)(?:\s+|$))+$/i;
/**
 * To whom, after more words: "about the lease to Dana", "for review to the team". It must be someone, not what is to be
 * done ("about how to pay"), and the "to" not the topic's own ("about changes to the lease", "about flights to Paris").
 */
const TO_LATER = new RegExp(
  String.raw`^(?:\s+\S+){1,12}?(?<!\s(?:access|changes?|updates?|edits?|answers?|repl(?:y|ies)|responses?|links?|flights?|trains?|trips?|visits?|moves?|\S+[ts]ion))\s+to\s+(?:${WHOM}|(?:${THE}|him|them|me|us|everyone|all)\b)`,
  "u",
);
/**
 * The same in a model's own words for a command, where the node knows no such verb and leaves it as written ("Email the
 * invoice to Dana", "Text Dana the address"). These words are nouns too ("Email folders", "Text search"), so one counts
 * only before what a verb takes: an article or the like, or whom it is for (`who`), who goes on to be told something. A
 * second one ("Dana and Sam", "Dana and the team") is held to the same.
 */
const SEND_ASKED = new RegExp(
  String.raw`^(?:Email|Text|Forward|Remind)\s+(?:(?:${THE}|its|him|them|me|us|everyone|all)\b|(?<who>${WHOM}(?:\s+and\s+${WHOM})?)(?:\s+and\s+${THE}(?:\s+(?!(?:${MAIL_NOUNS})\b)[\p{L}\p{M}-]+){1,2}?)?(?:['\u2019]s\b|\s+(?:${THE}|about|back|to|with\s+${THE}|and\s+(?:ask|tell|let|remind|invite|thank|request|confirm|attach|send|share|say|cc|CC|follow\s+up))\b))`,
  "u",
);
/** A capitalised word that names no one: a title's ("Email Search and the filters", "Text Extraction with the API"). */
const NO_NAME = new RegExp(
  `^(?:${MAIL_NOUNS}|emails?|messages?|texts?|threads?|chats?|conversations?|mail|unread|recent|latest|sent|received|starred|archived|summary|digest|report|list|status|sync|settings|templates?|signatures?|attachments?|notifications?|parsing|processing|forwarding|formatting|cleanup|correspondence|exchanges?|chains?|address(?:es)?|accounts?|contacts?|clients?|repl(?:y|ies)|.+[ts]ion)$`,
  "i",
);
/** Whether a settled line says a message went out, in the node's words or a model's. */
function saysSent(text: string): boolean {
  if (SENT.test(text)) {
    if (SENT_NOTHING.some((said) => said.test(text))) return false;
    const title = MAIL_TITLE.exec(text)?.groups;
    if (!title) return true;
    const { mail = "", rest = "" } = title;
    return TO_NEXT.test(rest) || (MAIL_SENT_ON.test(mail) && TO_LATER.test(rest));
  }
  const asked = SEND_ASKED.exec(text);
  return !!asked && !asked.groups?.who?.split(/\s+/).some((word) => !word.includes("@") && NO_NAME.test(word));
}
/** The tools that write to someone, for a line in words of its own. */
const SENDS = /^(?:channel_(?:send|react|edit|location_request)|assistant_a2a_(?:send|reply)|assistant_request_reply_once|send_?message)\b/i;
/** What sends nobody a message, yet is worth its own words in a run's line. */
const NO_MESSAGE: ReadonlyArray<readonly [RegExp, RollupKind]> = [
  [/^Drafted an email\b/, "emailDraft"],
  [/^Raised (?:an )?Inbox ask\b/, "ask"],
];
/**
 * A `message` action is counted as sent only when it says so. A send whose call failed was tried, whatever its line says
 * (the node leaves it "Sent a message"); a draft or an ask whose call failed, and all else about messages, is a step.
 */
function rollupKind(a: ActionFacts): RollupKind {
  const c = effectiveCategory(a);
  if (c !== "message") return c;
  const held = NOT_SENT.find(([said]) => said.test(a.text));
  if (held) return held[1];
  const text = settleProgressiveLabel(a.text);
  const failed = a.state === "failed";
  if (saysSent(text) || SENDS.test(bareToolId(a.toolId || a.text))) return failed ? "tried" : "message";
  return (!failed && NO_MESSAGE.find(([said]) => said.test(text))?.[1]) || "other";
}

/** One kind's phrase, in the past tense, for `n` actions of it (`labels`: theirs, for what tests and files they say). */
function phrase(category: RollupKind, n: number, labels: string[]): string {
  switch (category) {
    case "read": {
      const files = labels.reduce((sum, l) => sum + filesSaid(l), 0);
      return counted(files, "read a file", (k) => `read ${k} files`);
    }
    case "edit": {
      const files = labels.reduce((sum, l) => sum + filesSaid(l), 0);
      return counted(files, "edited a file", (k) => `edited ${k} files`);
    }
    case "search":
      return counted(n, "searched", (k) => `ran ${k} searches`);
    case "run":
      return labels.length > 0 && labels.every(isTestRun) ? "ran tests" : counted(n, "ran a command", (k) => `ran ${k} commands`);
    case "web":
      return counted(n, "checked a URL", (k) => `checked ${k} URLs`);
    case "browser":
      return counted(n, "used the browser", (k) => `took ${k} browser steps`);
    case "board":
      return counted(n, "updated the board", (k) => `made ${k} board updates`);
    case "wiki":
      return counted(n, "checked a wiki doc", (k) => `checked ${k} wiki docs`);
    case "task":
      return counted(n, "updated a task", (k) => `updated ${k} tasks`);
    case "thread":
      return counted(n, "checked a thread", (k) => `checked ${k} threads`);
    case "message":
      return counted(n, "sent a message", (k) => `sent ${k} messages`);
    case "drafted":
      return counted(n, "drafted a message for approval", (k) => `drafted ${k} messages for approval`);
    case "tried":
      return counted(n, "tried to send a message", (k) => `tried to send ${k} messages`);
    case "unsent":
      return counted(n, "did not send a message", (k) => `did not send ${k} messages`);
    case "emailDraft":
      return counted(n, "drafted an email", (k) => `drafted ${k} emails`);
    case "ask":
      return counted(n, "raised an Inbox ask", (k) => `raised ${k} Inbox asks`);
    case "memory":
      return "checked Memory";
    case "media":
      return counted(n, "generated media", (k) => `generated ${k} media files`);
    case "integration":
      return counted(n, "used an integration", (k) => `used ${k} integrations`);
    case "agent":
      return counted(n, "used a sub-agent", (k) => `used ${k} sub-agents`);
    default:
      return counted(n, "ran a step", (k) => `ran ${k} steps`);
  }
}

/** What a kind's phrase counts, for the app's own language: files where its labels say files, tests where all of them ran some. */
function counts(category: RollupKind, labels: string[]): { kind: string; n: number } {
  if (category === "read" || category === "edit") return { kind: category, n: labels.reduce((sum, l) => sum + filesSaid(l), 0) };
  if (category === "run" && labels.length > 0 && labels.every(isTestRun)) return { kind: "tests", n: labels.length };
  return { kind: category, n: labels.length };
}

/** At most this many kinds are named in a run's line; the rest are counted. */
export const PHRASES_MOST = 3;

/**
 * What a run of actions did, in a line: each kind once, in the order it first came, in the past tense, joined by
 * commas ("Read 4 files, edited 2 files, ran tests"), the actions past the first `PHRASES_MOST` kinds counted
 * (", and 3 more"), with those a line only counts (`more`). What sent no message is never counted as one sent
 * (`rollupKind`). Never says a failed call, but for a message only tried; never a mid-dot. "" for no actions.
 * In Chinese one 已 stands in front of them all (`已读取 4 个文件，编辑 2 个文件，运行测试`).
 */
export function summarizeActions(actions: readonly ActionFacts[]): string {
  const order: RollupKind[] = [];
  const by = new Map<RollupKind, string[]>();
  let past = 0;
  for (const a of actions) {
    if (a.more !== undefined) {
      past += a.more;
      continue;
    }
    const c = rollupKind(a);
    if (!by.has(c)) (order.push(c), by.set(c, []));
    by.get(c)!.push(a.text);
  }
  if (!order.length) return "";
  const shown = order.slice(0, PHRASES_MOST);
  const rest = order.slice(PHRASES_MOST).reduce((sum, c) => sum + by.get(c)!.length, past);
  const said = rollupSaid(shown.map((c) => counts(c, by.get(c)!)), rest);
  if (said) return said;
  const named = shown.map((c) => phrase(c, by.get(c)!.length, by.get(c)!));
  const line = named.join(", ") + (rest > 0 ? `, and ${rest} more` : "");
  return line.charAt(0).toUpperCase() + line.slice(1);
}

/** The words of a quiet disclosure of plumbing steps. */
export const internalStepsWords = (n: number): string => actionWord("internalSteps", { n }) ?? (n === 1 ? "1 internal step" : `${n} internal steps`);

/** The words of thoughts alone. */
const thoughtWord = (): string => actionWord("thought") ?? "Thought";

/** A run of work's pieces, as `summarizeWork` reads them. */
export interface WorkPiece extends ActionFacts {
  kind: "thought" | "action";
  state?: string;
  visibility?: ActionVisibility;
}

/**
 * A run of work in a line, and how it splits: the visible pieces (thoughts and the actions worth a line), the
 * plumbing (`internal`), and how many actions failed (for the callers; the line never says it).
 * - Visible actions: what they did (`summarizeActions`); a thought beside them adds nothing to the line.
 * - Thoughts alone: "Thought".
 * - Plumbing alone: "1 internal step" / "N internal steps".
 */
export function summarizeWork<T extends WorkPiece>(items: readonly T[]): { line: string; failed: number; visible: T[]; internal: T[] } {
  const visible: T[] = [];
  const internal: T[] = [];
  for (const i of items) (isInternalAction(i) ? internal : visible).push(i);
  const actions = visible.filter((i) => i.kind === "action");
  const failed = items.filter((i) => i.kind === "action" && i.state === "failed").length;
  // A counted line beside plumbing alone names no kind: the run says that line's own words.
  let line = summarizeActions(actions) || (actions[0] ? saidLabel(actions[0]) : "");
  if (!line && visible.some((i) => i.kind === "thought")) line = thoughtWord();
  if (!line && internal.length) line = internalStepsWords(internal.length);
  return { line, failed, visible, internal };
}

/** One row of a subagent's steps, as `summarizeTraceSteps` reads it (a `TraceRow` of kind `call` or `thinking`). */
export interface TraceStepFacts {
  kind: string;
  label?: string;
  tool?: string;
  category?: ActionCategory;
  visibility?: ActionVisibility;
  /** What the call returned, once it has. */
  result?: { isError?: boolean } | null;
}

/** A subagent's steps in a line, as a run of work's is: its calls by kind, "Thought" for thoughts alone. */
export function summarizeTraceSteps(rows: readonly TraceStepFacts[]): string {
  const calls = rows.filter((r) => r.kind === "call" && !isInternalAction(r));
  const line = summarizeActions(calls.map((r) => ({ text: r.label ?? "", category: r.category, toolId: r.tool || undefined, state: r.result?.isError ? "failed" : undefined })));
  if (line) return line;
  if (rows.some((r) => r.kind === "thinking")) return thoughtWord();
  const internal = rows.filter((r) => isInternalAction(r)).length;
  return internal ? internalStepsWords(internal) : "";
}

// ── Display-side cleanup for older transcripts ───────────────────────────────────────────────────────────────────────

/** A thread's own folder, a worktree's or the checkout's: never shown in a line. */
const WORKSPACE = String.raw`(?:~|\/Users\/[^/\s]+|\/home\/[^/\s]+|\/root)?\/\.pill\/node\/threads\/thr_[0-9A-HJKMNP-TV-Z]{26}(?:\/tree)?(?:\/|$)|\/Volumes\/[^/\s]+\/pill(?:-wt-[^/\s]+)?(?:\/|$)`;
const workspaceIn = () => new RegExp(WORKSPACE);
const workspaceAll = () => new RegExp(WORKSPACE, "g");
/** A path a line names in full (after a workspace prefix was found in it). */
const LONG_PATH = /(?:~|\/)[^\s"'`]*\/[^\s"'`]+/g;

/** A path, as its last one or two segments. */
function shortPath(path: string, keep = 2): string {
  const parts = path.split("/").filter(Boolean);
  return parts.slice(-keep).join("/") || path;
}

/** A snake_case or kebab-case tool name as words ("board_read" → "Board read", "resolve-library-id" → "Resolve library id"). */
const snakeWords = (s: string): string => {
  const w = s.replace(/[_-]+/g, " ").trim();
  return w.charAt(0).toUpperCase() + w.slice(1);
};

/** A server's name as a person reads it ("betterstack" → "Betterstack", "pill_cua" → "Pill cua"). */
const serverWords = (s: string): string => snakeWords(s.replace(/-/g, "_"));

/** Another server's tool, in words ("Used Betterstack query"); a server named for its one tool by its name alone ("Used Fetch"). */
const usedServer = (server: string, tool: string): string =>
  server.toLowerCase() === tool.toLowerCase() ? `Used ${serverWords(server)}` : `Used ${serverWords(server)} ${snakeWords(tool).toLowerCase()}`;

/**
 * An action's label from before the node narrated it, cleaned for a line: a stale "Running " on a step that ended is
 * taken off; a thread's folder, a worktree's or the checkout's is left out of a path, the path shown by its last one or
 * two segments; a raw tool name (`mcp__pill__item_file`, `server: tool_name`, `board_read`) is said in words; mid-dots
 * become commas and backticks go. A label already clean comes back as it was. `gap` is what a mid-dot becomes: left
 * out by all that reads the line.
 */
export function cleanActionLabel(label: string | null | undefined, state?: string | null, gap = ", "): string {
  let t = String(label ?? "").trim();
  if (!t) return "";
  if (state !== "running") t = t.replace(/^Running\s+(?=\S)/, "");
  // A command run from a folder (`cd <folder> && …`): the command alone.
  t = t.replace(/^cd\s+(?:"[^"]*"|'[^']*'|\S+)\s*(?:&&|;)\s*/, "");
  // Paths: under a workspace, the last two segments of what follows it.
  t = t.replace(LONG_PATH, (p) => {
    const m = workspaceIn().exec(p);
    if (!m) return p;
    const rest = p.slice(m.index + m[0].length);
    return rest ? shortPath(rest) : "the thread's folder";
  });
  // `mcp__server__tool` and `mcp:server:tool`.
  t = t.replace(/^(?:mcp__([a-z0-9-]+(?:_[a-z0-9-]+)*?)__|mcp:([a-z0-9_-]+):)([a-z0-9]+(?:[_-][a-z0-9]+)*)/i, (_, a: string | undefined, b: string | undefined, tool: string) => {
    const server = (a ?? b ?? "").toLowerCase();
    return server === "pill" ? snakeWords(tool) : usedServer(server, tool);
  });
  // `server: tool` alone (a tool server's call, `serverTool`), or `server: tool_name …`.
  const served = serverTool(t);
  if (served) t = served.server === "pill" ? snakeWords(served.tool) : usedServer(served.server, served.tool);
  else t = t.replace(/^([a-z][a-z0-9-]*):\s*([a-z][a-z0-9]*(?:_[a-z0-9]+)+)\b/, (all, server: string, tool: string) => (PROSE_LEAD.test(server) ? all : usedServer(server, tool)));
  // A bare tool name at the start (`board_read`, `item_file: …`).
  t = t.replace(/^([a-z][a-z0-9]*(?:_[a-z0-9]+)+)\b/, (_, tool: string) => snakeWords(tool));
  t = t
    .replace(/\s*·\s*/g, gap)
    .replace(/`+/g, "")
    .replace(/\s{2,}/g, " ")
    .trim();
  return t;
}

/**
 * An action's line in the transcript's English: as the node narrated it, or, for one from before it did, cleaned
 * (`cleanActionLabel`). It is what a line is read by (`fileActionParts`); `saidLabel` is what is drawn.
 */
export function shownLabel(item: { text: string; state?: string; category?: ActionCategory; toolId?: string }, gap?: string): string {
  return item.category || item.toolId ? item.text : cleanActionLabel(item.text, item.state, gap);
}

/**
 * What a mid-dot is while a line is put in the app's language: a character no line has, and a space, so its words are
 * told as they are beside a comma. The mark the line's own language writes takes its place once they are said (`gapped`).
 */
const GAP = "\ufdd0 ";
const gapped = (said: string): string => (said.includes("\ufdd0") ? said.replace(/\ufdd0 ?/g, factGapIn(said)).trim() : said);

/** An action's line as it is drawn, in the app's language: `shownLabel` in English, and for words of the agent's own. */
export function saidLabel(item: { text: string; state?: string; category?: ActionCategory; toolId?: string; more?: number }): string {
  if (item.more) {
    const more = actionWord("moreSteps", { n: item.more });
    if (more) return more;
  }
  const label = shownLabel(item, GAP);
  return gapped(lineSaid(label, settleProgressiveLabel, { toolId: item.toolId, category: item.category }) ?? label);
}

/** A sub-agent's step, kept as its line alone, as it is drawn: cleaned (`cleanActionLabel`), in the app's language. */
export function saidStep(label: string | null | undefined, state?: string | null, facts: { category?: ActionCategory; toolId?: string } = {}): string {
  const clean = cleanActionLabel(label, state, GAP);
  return gapped(lineSaid(clean, settleProgressiveLabel, facts) ?? clean);
}

/** The verb of a line whose file is a chip of its own (`fileActionParts`), and what is drawn after the chip. */
export const saidVerb = (verb: string): { verb: string; after: string } => fileVerbSaid(verb, settleProgressiveLabel) ?? { verb, after: "" };

/** A background command's title as it is drawn: what a well-known command does, in the app's language, else as it is. */
export const saidJob = (title: string): string => jobTitleSaid(title) ?? title;

// ── Settling a running line: a port of the node's own (`crates/node/src/action_label.rs`, `settle`) ────────────────
// The three tables are the node's, word for word; a test reads them from that file so the two never drift.

/** Verbs whose past is not `-ed`: (base, past) (`action_label.rs` `IRREGULAR`). */
export const SETTLE_IRREGULAR: ReadonlyArray<readonly [string, string]> = [
  ["run", "ran"], ["rerun", "reran"], ["build", "built"], ["rebuild", "rebuilt"], ["read", "read"],
  ["reread", "reread"], ["write", "wrote"], ["rewrite", "rewrote"], ["rewind", "rewound"],
  ["overwrite", "overwrote"], ["find", "found"],
  ["get", "got"], ["make", "made"], ["take", "took"], ["see", "saw"], ["set", "set"], ["reset", "reset"],
  ["put", "put"], ["send", "sent"], ["resend", "resent"], ["begin", "began"], ["give", "gave"], ["go", "went"],
  ["do", "did"], ["undo", "undid"], ["redo", "redid"], ["keep", "kept"], ["let", "let"], ["cut", "cut"],
  ["split", "split"], ["hold", "held"], ["think", "thought"], ["bring", "brought"], ["buy", "bought"],
  ["leave", "left"], ["spend", "spent"], ["lead", "led"], ["choose", "chose"], ["tell", "told"],
  ["understand", "understood"], ["draw", "drew"], ["know", "knew"], ["hide", "hid"], ["shut", "shut"],
  ["sleep", "slept"], ["sweep", "swept"], ["wake", "woke"], ["bind", "bound"], ["rebind", "rebound"],
  ["feed", "fed"], ["forget", "forgot"], ["hit", "hit"], ["lose", "lost"], ["meet", "met"], ["pay", "paid"],
  ["quit", "quit"], ["say", "said"], ["seek", "sought"], ["shoot", "shot"], ["sit", "sat"], ["speak", "spoke"],
  ["stick", "stuck"], ["teach", "taught"], ["withdraw", "withdrew"], ["freeze", "froze"], ["unfreeze", "unfroze"],
  ["unsend", "unsent"], ["dig", "dug"], ["deal", "dealt"], ["catch", "caught"], ["become", "became"],
  ["come", "came"], ["break", "broke"], ["spin", "spun"], ["upset", "upset"], ["output", "output"],
  ["input", "input"], ["broadcast", "broadcast"], ["forecast", "forecast"], ["override", "overrode"],
  ["drive", "drove"], ["ride", "rode"], ["wear", "wore"], ["tear", "tore"], ["win", "won"], ["fight", "fought"],
  ["light", "lit"], ["slide", "slid"], ["steal", "stole"], ["stand", "stood"], ["lay", "laid"], ["mean", "meant"],
  ["feel", "felt"], ["grow", "grew"], ["throw", "threw"], ["rethink", "rethought"], ["cast", "cast"],
  ["spread", "spread"], ["bet", "bet"],
];

/** Verbs that double their last letter before `-ing` and `-ed` though a rule would not say so (`DOUBLES`). */
export const SETTLE_DOUBLES: readonly string[] = [
  "commit", "submit", "admit", "permit", "omit", "emit", "rerun", "begin", "refer", "prefer", "occur", "transfer",
  "regret", "upset", "unzip", "unwrap", "equip", "control", "patrol", "format", "program", "forget", "unpin", "quit",
  "reset", "offset", "kidnap", "debug", "rebut", "embed", "outrun", "snapshot", "output", "input",
];

/** Words that end in `-ing` but are not a verb's progressive (`NOT_PROGRESSIVE`). */
export const NOT_PROGRESSIVE: readonly string[] = [
  "bring", "string", "swing", "sting", "spring", "thing", "nothing", "something", "everything", "anything", "king",
  "ring", "ping", "sing", "wing", "morning", "evening", "pending", "warning", "meeting", "during", "ceiling",
  "wedding", "earring",
];

const isVowel = (c: string | undefined): boolean => !!c && "aeiou".includes(c);

/** Whether a base form doubles its last letter (`stop` → `stopping`) (`doubles`). */
function doubles(base: string): boolean {
  if (SETTLE_DOUBLES.includes(base)) return true;
  const chars = [...base];
  if (chars.length < 3) return false;
  const [before, vowel, last] = chars.slice(-3);
  const groups = chars.filter((c, at) => isVowel(c) && (at === 0 || !isVowel(chars[at - 1]))).length;
  return !isVowel(last) && !"wxy".includes(last!) && isVowel(vowel) && !isVowel(before) && groups === 1;
}

/** The `-ing` form of a base (`progressive`). */
function progressiveOf(base: string): string {
  if (base.endsWith("ie")) return `${base.slice(0, -2)}ying`;
  if (base.length > 2 && base.endsWith("e") && !base.endsWith("ee") && !base.endsWith("ye") && !base.endsWith("oe")) return `${base.slice(0, -1)}ing`;
  if (doubles(base)) return `${base}${base.at(-1)}ing`;
  return `${base}ing`;
}

/** A progressive's base, by the irregular table: `running` → `ran`. */
const IRREGULAR_BY_PROGRESSIVE: ReadonlyMap<string, string> = new Map(SETTLE_IRREGULAR.map(([base, past]) => [progressiveOf(base), past]));

/** Whether a word is a verb's progressive (`is_progressive`): longer than four letters, `-ing`, and not a noun. */
const isProgressive = (word: string): boolean => word.length > 4 && word.endsWith("ing") && !NOT_PROGRESSIVE.includes(word);

/** A progressive's past (`past_of_progressive`): irregular by the table, else `-ied`, `-d` or `-ed`. */
function pastOfProgressive(word: string): string {
  const irregular = IRREGULAR_BY_PROGRESSIVE.get(word);
  if (irregular) return irregular;
  const stem = word.slice(0, -3);
  if (stem.endsWith("y") && stem.length > 1 && !isVowel(stem.at(-2))) return `${stem.slice(0, -1)}ied`;
  // `freeing`, `agreeing`: the stem keeps its `e`.
  if (stem.endsWith("e")) return `${stem}d`;
  return `${stem}ed`;
}

/**
 * A line's first word, split as the node splits it (`split_verb`): a `re-`-like prefix before its last hyphen, the verb
 * (letters only, lowercased) and the rest. Null when the first word is not a verb's letters (`Agent:`, a path).
 */
function splitVerb(phrase: string): { prefix: string; verb: string; word: string; rest: string } | null {
  const t = phrase.trim();
  const end = t.search(/\s/);
  const word = end < 0 ? t : t.slice(0, end);
  const rest = end < 0 ? "" : t.slice(end);
  const cut = word.lastIndexOf("-");
  const [prefix, verb] = cut > 0 && cut < word.length - 1 ? [word.slice(0, cut + 1), word.slice(cut + 1)] : ["", word];
  if (!verb || !/^\p{L}+$/u.test(verb)) return null;
  return { prefix, verb: verb.toLowerCase(), word, rest };
}

/**
 * A line said while its call ran, as it reads once its turn ended under it (the node's `settle`): its leading
 * progressive verb in the past tense ("Running Rust tests" → "Ran Rust tests", "Re-running it" → "Re-ran it"), its
 * first letter's case kept. A thought ("Thinking"), a line already settled, one whose first word is not a verb
 * (`Agent: Map the module`, a call's label kept as the node keeps it) or a word that only ends in -ing ("String") comes
 * back as it was, so settling twice changes nothing.
 */
export function settleProgressiveLabel(label: string): string {
  const t = String(label ?? "");
  const split = splitVerb(t);
  if (!split || split.verb === "thinking" || !isProgressive(split.verb)) return t;
  const settled = `${split.prefix}${pastOfProgressive(split.verb)}`;
  const first = split.word.charAt(0);
  const cased = first === first.toUpperCase() ? settled.charAt(0).toUpperCase() + settled.slice(1) : settled;
  return cased + split.rest;
}

// ── Background commands ──────────────────────────────────────────────────────────────────────────────────────────────

/** The longest title a background command is given. */
export const JOB_TITLE_MOST = 80;

/**
 * A shell command's own words: assignments (`FOO=1`, `export FOO=1`), a `cd … &&`, `env`/`time`/`nice`/`sudo` and a
 * `bash -lc '…'` wrapper before it taken off. A part that is only assignments is "".
 */
export function commandCore(line: string): string {
  let t = line.trim();
  for (let i = 0; i < 8; i++) {
    const before = t;
    t = t.replace(/^(?:export\s+)?(?:[A-Za-z_][A-Za-z0-9_]*=(?:"[^"]*"|'[^']*'|\S*)(?:\s+|$))+/, "");
    t = t.replace(/^cd\s+(?:"[^"]*"|'[^']*'|\S+)\s*(?:&&|;)\s*/, "");
    // `env`'s options, those that take a value too (`env -u HOME`, `--unset=HOME`, `-C dir`), then `time`/`nice`/`sudo`.
    t = t.replace(/^(?:env(?:\s+(?:(?:-u|--unset|-C|--chdir)(?:=|\s+)\S+|-[A-Za-z-]+))*\s+|time\s+|nice\s+(?:-n\s*\d+\s+)?|sudo\s+(?:-\S+\s+)*)/, "");
    const wrapped = /^(?:ba|z)?sh\s+(?:-[a-z]+\s+)*(["'])([\s\S]*)\1\s*$/.exec(t);
    if (wrapped) t = wrapped[2]!.trim();
    else t = t.replace(/^(?:ba|z)?sh\s+-s\b\s*/, "");
    if (t === before) break;
  }
  return t;
}

/** A crate or package named by `-p`/`--package`. */
const crateOf = (t: string): string | null => /(?:^|\s)(?:-p|--package)[\s=]+([A-Za-z0-9_-]+)/.exec(t)?.[1] ?? null;

/** The clean first line of a command: workspace folders left out, cut to `JOB_TITLE_MOST`. */
function plainCommand(line: string): string {
  const t = line.replace(workspaceAll(), "").replace(/\s{2,}/g, " ").trim();
  return t.length > JOB_TITLE_MOST ? `${t.slice(0, JOB_TITLE_MOST - 1).trimEnd()}…` : t;
}

/**
 * A background command's title, as a person reads it: what a well-known command does ("Run Rust tests", "Build the
 * web app", "Check git status"), else its first command, cleaned and cut (a wait before it, `sleep 5 && ./x.sh`, and a
 * file a heredoc writes passed over). The command itself stays whole in the job's sheet. "" for no command.
 */
export function humanizeJobCommand(command: string | null | undefined): string {
  const parts = commandParts(command);
  if (!parts.length) return "";
  return namedJobTitle(command) ?? plainCommand(fallbackPart(parts) ?? parts[0]!.text);
}

/**
 * Whether a background command's title is the command itself (drawn as code): none of `namedJobTitle`, and some
 * command to show (an empty or setup-only one is titled in words, "A command", by its caller).
 */
export function jobTitleIsCode(command: string | null | undefined): boolean {
  return !!humanizeJobCommand(command) && !namedJobTitle(command);
}

/** A line that only sets the shell up, or launches a heredoc whose body follows: never what a script does. */
const SETUP_LINE = /^(?:#|set\s+[-+]|shopt\b|trap\b|source\b|\.\s|exec\s+(?:ba|z)?sh\b|cd\s+\S+\s*$|export\s+[A-Za-z_]\w*=\S*\s*$|[A-Za-z_]\w*=\S*\s*$)/;
/** A line that opens a heredoc (`bash -s <<'EOF'`, `cat > x.sh <<EOF`): its body is read as lines of their own. */
const HEREDOC = /<<-?\s*(['"]?)([A-Za-z_]\w*)\1\s*$/;
/** A shell fed a heredoc: its body is the script. */
const SHELL_DOC = /^(?:exec\s+)?(?:ba|z)?sh\b/;
/** A command that writes a heredoc's body out (`cat > notes.md <<EOF`, `tee x.json <<EOF`): its body is a file's words. */
const FILE_DOC = /^(?:cat|tee)\b/;
/** A wait: a title of its own only when nothing else runs. */
const SLEEP = /^sleep\s+\d/;

/**
 * One part of a command: one it runs (`run`), a line of a file a heredoc writes (`data`: a title only when it is a
 * well-known command, never the command shown), or the `cat`/`tee` that writes it (`writer`: shown only when nothing
 * else runs).
 */
interface CommandPart {
  text: string;
  kind: "run" | "data" | "writer";
}

/** The part a command without a well-known title is shown by: its first that runs and is no wait, else what writes a file. */
function fallbackPart(parts: readonly CommandPart[]): string | null {
  return parts.find((p) => p.kind === "run" && !SLEEP.test(p.text))?.text ?? parts.find((p) => p.kind === "writer")?.text ?? null;
}

/**
 * What a command does, part by part, in order: each line (a heredoc's launcher and its closing word passed over, its
 * body read as lines), each part of a chain (`&&`, `||`, `;`), its own words (`commandCore`); parts that only set the
 * shell up (`set -euo pipefail`, `export FOO=1`, `cd x`) left out. A shell's heredoc body is script (`run`); a
 * `cat`/`tee` heredoc's is a file's words (`data`), its launcher a `writer`.
 */
function commandParts(command: string | null | undefined): CommandPart[] {
  const out: CommandPart[] = [];
  // The heredocs open, innermost last: their closing word, and whether their body is a file's words.
  const ends: Array<{ word: string; data: boolean }> = [];
  for (const raw of String(command ?? "").split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    const top = ends[ends.length - 1];
    if (top && line === top.word) {
      ends.pop();
      continue;
    }
    const inData = ends.some((d) => d.data);
    const doc = HEREDOC.exec(line);
    if (doc) {
      const launcher = commandCore(line.replace(HEREDOC, ""));
      const writes = !inData && FILE_DOC.test(launcher);
      ends.push({ word: doc[2]!, data: inData || writes });
      // `bash -s <<'EOF'`: the launcher says nothing of what the body does. `cat > x.sh <<EOF`: shown when nothing runs.
      if (writes) {
        out.push({ text: launcher, kind: "writer" });
        continue;
      }
      if (SHELL_DOC.test(launcher) || inData) continue;
    }
    if (/^#!/.test(line) || SETUP_LINE.test(line)) continue;
    // Unwrapped first (`bash -lc 'cd x && cargo test'`), then split into its chain's parts.
    for (const part of commandCore(line.replace(HEREDOC, "")).split(/\s*(?:&&|\|\||;)\s*/)) {
      const core = commandCore(part);
      if (core && !SETUP_LINE.test(core) && !/^(?:set\s+[-+]|export\b|true$|:$)/.test(core)) out.push({ text: core, kind: inData ? "data" : "run" });
    }
  }
  return out;
}

/**
 * What a well-known command does, as a title ("Run Rust tests"); null for a command it does not know, whose title is
 * then the command itself (and is drawn as code). A script is named by its first part that can be (a line of a file a
 * heredoc writes too); a wait (`sleep 30`) only when it is all that runs: `sleep 5 && ./custom.sh` is `./custom.sh`.
 */
export function namedJobTitle(command: string | null | undefined): string | null {
  const parts = commandParts(command);
  for (const p of parts) {
    if (p.kind === "writer") continue;
    const named = namedCommand(p.text);
    if (named && named !== WAIT) return named;
  }
  const runs = parts.filter((p) => p.kind !== "data");
  return runs.length > 0 && runs.every((p) => p.kind === "run" && SLEEP.test(p.text)) ? WAIT : null;
}

const WAIT = "Wait";

/** A well-known command's title, or null. */
function namedCommand(t: string): string | null {
  const crate = crateOf(t);
  const forCrate = (what: string) => (crate ? `${what} for ${crate}` : what);
  if (/^cargo\s+(?:\+\S+\s+)?(?:test|nextest(?:\s+run)?)\b/.test(t)) return forCrate("Run Rust tests");
  if (/^cargo\s+(?:\+\S+\s+)?clippy\b/.test(t)) return forCrate("Check Rust lints");
  if (/^cargo\s+(?:\+\S+\s+)?build\b/.test(t)) return crate ? `Build ${crate}` : "Build Rust code";
  if (/^cargo\s+(?:\+\S+\s+)?check\b/.test(t)) return forCrate("Check Rust code");
  if (/^cargo\s+(?:\+\S+\s+)?fmt\b/.test(t)) return "Format Rust code";
  if (/^cargo\s+(?:\+\S+\s+)?run\b/.test(t)) return crate ? `Run ${crate}` : "Run a Rust program";
  const pkg = /^(?:npm|pnpm|yarn|bun)\s+(?:(?:-C|--prefix|--cwd|--dir)\s+\S+\s+)*(?:run\s+)?([a-z][\w:-]*)/.exec(t);
  if (pkg) {
    const script = pkg[1]!;
    if (/^(install|ci|i|add)$/.test(script)) return "Install dependencies";
    if (/^build/.test(script)) return "Build the web app";
    if (/^(typecheck|type-check|tsc|check)$/.test(script)) return "Type-check the web app";
    if (/^test/.test(script)) return "Run web tests";
    if (/^lint/.test(script)) return "Lint the web app";
    if (/^layout-lint/.test(script)) return "Run layout lint";
    if (/^(dev|start|serve|preview)$/.test(script)) return "Start the dev server";
  }
  if (/^(?:npx\s+)?tsc\b/.test(t)) return "Type-check the web app";
  if (/^node\s+(?:\S+\s+)*\S*layout-lint\.mjs\b/.test(t)) return "Run layout lint";
  if (/^node\s+(?:--[\w-]+(?:=\S+)?\s+)*--test\b/.test(t)) return "Run node tests";
  if (/^(?:npx\s+|bunx\s+)?vitest\b/.test(t)) return "Run Vitest tests";
  if (/^(?:python3?\s+-m\s+)?pytest\b/.test(t)) return "Run Python tests";
  if (/^go\s+test\b/.test(t)) return "Run Go tests";
  const git = /^git\s+(?:-C\s+\S+\s+)*([a-z-]+)/.exec(t);
  if (git) {
    const sub = git[1]!;
    const words: Record<string, string> = { status: "Check git status", diff: "Review git changes", fetch: "Fetch from git", pull: "Pull from git", push: "Push to git", merge: "Merge branches", log: "Read git history", commit: "Commit changes", checkout: "Switch git branch", switch: "Switch git branch", rebase: "Rebase a branch", clone: "Clone a repository", worktree: "Set up a git worktree" };
    if (words[sub]) return words[sub];
  }
  if (/^docker\s+(?:buildx\s+)?build\b/.test(t)) return "Build a container image";
  if (/^docker[\s-]compose\b|^docker\s+compose\b/.test(t)) return "Run containers";
  if (/^(?:docker|podman)\b/.test(t)) return "Run a container";
  if (/^boat\b/.test(t)) return "Work in a cloud Sandbox";
  if (SLEEP.test(t)) return WAIT;
  return null;
}

// ── An action's input, for its drawer ───────────────────────────────────────────────────────────────────────────────

/** Keys a harness adds to a call for itself: never a field a person reads. */
export const BOILERPLATE_KEYS: ReadonlySet<string> = new Set([
  "toolSummary",
  "toolAction",
  "waitMsBeforeAsync",
  "WaitMsBeforeAsync",
  "allowMultiple",
  "AllowMultiple",
  "ServerName",
  "ToolName",
  "serverName",
  "toolName",
  "NotificationTimeoutSeconds",
  "RunPersistent",
  "RequestedTerminalID",
  "TargetLintErrorIds",
  "SafeToAutoRun",
]);

/**
 * A working folder that says nothing: none, `.`, `~`, or the action's own thread's folder (`…/threads/<thread>`, with or
 * without `/tree`). Another thread's folder, a worktree or the checkout is where it ran, and is kept.
 */
export function isDefaultCwd(v: unknown, threadId?: string | null): boolean {
  if (typeof v !== "string") return false;
  const t = v.trim().replace(/\/+$/, "");
  if (!t || t === "." || t === "~") return true;
  if (!threadId) return false;
  const own = t.endsWith(`/threads/${threadId}`) || t.endsWith(`/threads/${threadId}/tree`);
  return own;
}

/** Past tenses a verb takes that no ending gives (`ran` is `run`'s). */
const IRREGULAR: Readonly<Record<string, string>> = {
  ran: "run", built: "build", wrote: "write", found: "find", made: "make", sent: "send", got: "get", took: "take", saw: "see",
  went: "go", did: "do", began: "begin", kept: "keep", left: "leave", brought: "bring", thought: "think", told: "tell",
  gave: "give", fed: "feed", led: "lead", held: "hold", stood: "stand", spun: "spin", rebuilt: "rebuild", reran: "rerun",
};
/** A verb's stem, whatever its tense ("Ran" and "Run", "Built" and "Build", "Updated", "Updating" and "Update"). */
function verbStem(word: string): string {
  const lower = word.toLowerCase();
  // An irregular past goes to its base first, then through the same endings as the base itself would ("wrote" →
  // "write" → "writ", as "Write" → "writ"). Twice, so a base that ends like one ("feed", "see", "press") reads the
  // same in every tense ("Feeding" → "feed" → "fe", as "Fed" → "feed" → "fe").
  let stem = IRREGULAR[lower] ?? lower;
  for (let i = 0; i < 2; i++) {
    // A base that ends in -ss (`press`, `process`, `dismiss`) keeps it: only an ending's own -s or -es goes.
    const next = stem.replace(/(?:ing|ed|(?<!s)es|(?<!s)s|e)$/, "");
    if (next === stem || next.length < 2) break;
    stem = next;
  }
  // "running" → "runn" → "run"; "stopped" → "stopp" → "stop".
  if (/([b-df-hj-np-tv-z])\1$/.test(stem) && stem.length > 3) stem = stem.slice(0, -1);
  return stem;
}
/** Two lines that say the same, whatever tense their first verb is in ("Run node tests", "Ran node tests"). */
export function sameSaying(a: string, b: string): boolean {
  const x = a.trim().replace(/[.\s]+$/, "");
  const y = b.trim().replace(/[.\s]+$/, "");
  if (!x || !y) return false;
  if (x.toLowerCase() === y.toLowerCase()) return true;
  const [vx, ...rx] = x.split(/\s+/);
  const [vy, ...ry] = y.split(/\s+/);
  if (!rx.length || rx.join(" ").toLowerCase() !== ry.join(" ").toLowerCase()) return false;
  return verbStem(vx!) === verbStem(vy!);
}

/**
 * A key of an action's input that is a harness's own boilerplate, the action's own thread's folder as its `cwd`
 * (`isDefaultCwd`), or a `description` that says its title again in another tense (`sameSaying`).
 */
export function isBoilerplate(key: string, value: unknown, title?: string, threadId?: string | null): boolean {
  if (BOILERPLATE_KEYS.has(key)) return true;
  if ((key === "cwd" || key === "Cwd") && isDefaultCwd(value, threadId)) return true;
  if ((key === "description" || key === "Description") && typeof value === "string" && !!title && sameSaying(value, title)) return true;
  return false;
}

/** The PascalCase keys an Antigravity call names its one target by, in the order they are tried; `true`: a command. */
export const PASCAL_LEAD: ReadonlyArray<readonly [string, boolean]> = [
  ["CommandLine", true],
  ["AbsolutePath", false],
  ["TargetFile", false],
  ["Query", false],
  ["SearchPath", false],
  ["Url", false],
];
