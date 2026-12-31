// The thread's action language in the app's own language (wiki architecture/i18n-chinese-localization/glossary, 5). A
// transcript is kept in English, whatever the app speaks: what is said of an action is worked out here from its English
// line as it is drawn, so an old line and a live one alike follow a switch, and nothing a line is read for (how many
// files, whether it ran tests, which file) ever reads anything but the English.
//
// `localeNow` is the store's signal, so what is drawn with these is drawn again as the language changes. In English every
// one of them answers null and the line is shown as it is kept: the words are in the Chinese catalogs alone (`actions`),
// and `catalogs/en/actions.ts` is there for their keys and their tests, in no bundle. So this reads the catalog itself,
// never through `t()`, which would bring the English along.
//
// Pure, as `actionLanguage.ts` is: no page is needed to read it.

import { wordsOf } from "../i18n/catalogs";
import { localeNow } from "../i18n/current";
import { filled } from "../i18n/spacing";
import { bareToolId } from "./toolId";

type Values = Readonly<Record<string, string | number>>;

/** Whether actions are said in another language than the one they are kept in. */
export const actionsTranslated = (): boolean => localeNow() !== "en" && !!wordsOf(localeNow(), "actions");

/** `actions.<key>` in the app's language, filled; null in English, and for a key there is none of. */
export function actionWord(key: string, values: Values = {}): string | null {
  const locale = localeNow();
  if (locale === "en") return null;
  const words = wordsOf(locale, "actions");
  if (!words || !Object.hasOwn(words, key)) return null;
  return filled(words[key]!, Object.fromEntries(Object.entries(values).map(([k, v]) => [k, typeof v === "number" ? v.toLocaleString(locale) : v])), true);
}

/** Words as one name: `Checked Wiki docs` is `checkedWikiDocs`, `item_file` is `itemFile`. */
export function keyOf(words: string): string {
  const parts = words.replace(/['’]/g, "").match(/[A-Za-z0-9]+/g) ?? [];
  return parts.map((w, i) => (i ? w.charAt(0).toUpperCase() + w.slice(1).toLowerCase() : w.toLowerCase())).join("");
}

/** A path or a name of one word, and any words at all. */
const ONE = String.raw`(\S+)`;
const ANY = "(.+)";
/** Words in the quotes a line puts round a title; one cut short lost them both. */
const TITLE = String.raw`"?([^"]+)"?`;

/**
 * The words of a sentence, never a name's own: `Searched for usages of it` is one the agent wrote, `Moved on` is no file
 * called `on`. A thing or a name with one of them in it is shown as it was written.
 */
const SENTENCE = /(?:^|[\s"])(?:the|an?|and|or|of|for|from|to|in|into|on|onto|off|out|up|down|over|at|by|as|with|without|back|away|again|ahead|around|through|together|it|its|them|this|that|these|those|my|our|your|their|we|both|all|any|every|everything|each|some|more|most|no|not|if|whether|when|where|which|who|why|how|what)(?=$|[\s"])/i;
/** A name as a product or an app is called: `GitHub`, `Hetzner Cloud`, `incident.io`. */
const NAMED = /^(?:[A-Z\d][\w.&+-]*|[a-z]+\.[a-z]+)(?: [A-Z\d][\w.&+-]*){0,3}$/;

/** What a line with something of its own in it says: its English as it ends, the key of its words, what each part fills. */
interface Pattern {
  is: RegExp;
  key: string;
  fills: readonly string[];
}
const p = (is: string, key: string, ...fills: string[]): Pattern => ({ is: new RegExp(`^${is}$`), key: `with.${key}`, fills });

/** A whole line on an integration, by its name alone. Read before a verb of its command line (`help` is no thing it read). */
const ON_NAME: readonly Pattern[] = [
  p(`Signed in to ${ANY}`, "signedInTo", "name"),
  p(`Signed out of ${ANY}`, "signedOutOf", "name"),
  p(`Pinged ${ANY}`, "pinged", "name"),
  p(`Called API on ${ANY}`, "calledApi", "name"),
  p(`Read help on ${ANY}`, "readHelp", "name"),
  p(`Ran a command on ${ANY}`, "ranCommandOn", "name"),
];

/**
 * Read in order, the first that fits. Every one the node writes (`action_label.rs`, `cua/actions.rs`) is here, but for
 * what a command line did on an integration (`commandSaid`).
 */
const PATTERNS: readonly Pattern[] = [
  p(String.raw`Read (\d+) files`, "readFiles", "n"),
  p(String.raw`Edited (\d+) files`, "editedFiles", "n"),
  p(String.raw`Ran (\d+) commands`, "ranCommands", "n"),
  p(String.raw`Ran (\d+) searches`, "ranSearches", "n"),
  p(String.raw`Fetched (\d+) pages`, "fetchedPages", "n"),
  p(String.raw`Ran (\d+) (?:workspace actions|steps?|actions?)`, "ranSteps", "n"),
  p(String.raw`Ran (\d+) browser steps?`, "ranBrowserSteps", "n"),
  p(String.raw`Showed (\d+) pictures`, "showedPictures", "n"),
  p(String.raw`Typed (\d+) characters?`, "typedCharacters", "n"),
  // The board and the wiki.
  p(String.raw`Read board thread #(\S+)`, "readBoardThread", "seq"),
  p(String.raw`Read #(\S+)`, "readChannel", "channel"),
  p(String.raw`Posted to #(\S+)`, "postedTo", "channel"),
  p(String.raw`Replied on board #(\S+)`, "repliedOnBoard", "seq"),
  p(`Searched board for ${ANY}`, "searchedBoardFor", "query"),
  p(`Created board task ${TITLE}`, "createdBoardTask", "title"),
  p(`Read wiki ${ONE}`, "readWiki", "doc"),
  p(`Updated wiki ${ONE}`, "updatedWiki", "doc"),
  p(`Verified wiki ${ONE}`, "verifiedWiki", "doc"),
  p(`Flagged wiki ${ONE} as stale`, "flaggedWiki", "doc"),
  p(`Searched wiki for ${ANY}`, "searchedWikiFor", "query"),
  // Tasks, outcomes, threads, deliverables, Memory.
  p(`Filed task ${TITLE}`, "filedTask", "title"),
  p(`Proposed outcome ${TITLE}`, "proposedOutcome", "title"),
  p(`Started ${TITLE} from a playbook`, "startedFromPlaybook", "title"),
  p(`Started thread ${TITLE}`, "startedThread", "title"),
  p(`Searched threads for ${ANY}`, "searchedThreadsFor", "query"),
  p(`Created deliverable ${TITLE}`, "createdDeliverable", "title"),
  p(`Searched Memory for ${ANY}`, "searchedMemoryFor", "query"),
  // Files, searches and the web.
  p(`Searched the web for ${ANY}`, "searchedWebFor", "query"),
  p(`Searched for ${ANY}`, "searchedFor", "query"),
  p(`Found files matching ${ANY}`, "foundFilesMatching", "pattern"),
  p(`Researched ${ANY}`, "researched", "query"),
  p(`Created folder ${ANY}`, "createdFolder", "folder"),
  p(`Read ${ONE}`, "read", "file"),
  p(`Wrote ${ONE}`, "wrote", "file"),
  p(`Edited ${ONE}`, "edited", "file"),
  p(`Moved ${ONE}`, "moved", "file"),
  p(`Sent ${ONE}`, "sent", "file"),
  p(`Deleted ${ONE}`, "deleted", "file"),
  p(`Watched ${ONE}`, "watched", "file"),
  p(`Fetched ${ONE}`, "fetched", "site"),
  p(`Listed ${ONE}`, "listed", "thing"),
  // Commands. A name is one word: more are the agent's own sentence, which is shown as it wrote it.
  p(`Ran the ${ONE} script`, "ranScript", "name"),
  p(`Ran ${ONE} tests`, "ranTestsOf", "name"),
  p(`Linted ${ONE}`, "linted", "name"),
  p(`Built ${ONE}`, "built", "name"),
  p(`Ran ${ONE}`, "ran", "name"),
  p(`Loaded the ${ANY} skill`, "loadedSkill", "name"),
  p(`Looked up ${ANY} tools`, "lookedUpToolsOf", "name"),
  // The screen.
  p(`Clicked "${ANY}"`, "clicked", "label"),
  p(`Double-clicked "${ANY}"`, "doubleClicked", "label"),
  p(`Right-clicked "${ANY}"`, "rightClicked", "label"),
  p(`Pressed ${ONE}`, "pressed", "keys"),
  p("Scrolled up", "scrolledUp"),
  p("Scrolled down", "scrolledDown"),
  p("Scrolled left", "scrolledLeft"),
  p("Scrolled right", "scrolledRight"),
  p(`Chose (.+ › .+)`, "chose", "path"),
  p(`Brought ${ANY} forward`, "broughtForward", "app"),
  // Integrations and other servers' tools.
  ...ON_NAME,
  p(`Used ([^:]+): ${ANY}`, "usedFor", "name", "what"),
  p(`Used ${ANY}`, "used", "name"),
  p(`Opened ${ONE}`, "opened", "name"),
  p(`Checked ${ANY}`, "checked", "name"),
];

/** Tools whose line is one file's alone, which may have a space in its name. */
const FILE_TOOLS = /^(?:read_file|write_file|edit_file|apply_patch|NotebookEdit|files_(?:read_from|write_on|edit_on|move_on|send_to|delete_on)_node)$/;
const FILE_LINE = /^(Read|Wrote|Edited|Moved|Sent|Deleted) (.+)$/;

/** The tools whose line may be what the model said the call is for (the node's `readable_intent`), not the node's own. */
const FREE = /^(?:exec|Monitor|schedule|manage_task|integration_exec)$/;
/** The engine's own kinds of call, beside the hub's tools and another server's (`mcp:github:search_code`). */
const KNOWN = /^(?:read_file|write_file|edit_file|apply_patch|search|glob|web_fetch|web_search|todo|mcp(?::|__).+|files_(?:\w+_on|send_to)_node)$/;

/** Whether the node wrote a tool's every line. Not of a tool nobody knows, nor of a line that names none. */
const nodeWrote = (toolId: string | undefined): boolean => {
  const id = bareToolId(toolId);
  return !!id && !FREE.test(id) && (KNOWN.test(id) || actionWord(`tool.${keyOf(id)}`) !== null);
};

/** Parts only the node's own line has: a title, what was pressed on the screen, a file moved (`Moved on` is a sentence). */
const NODES_OWN = /^(?:title|label|keys|app|path)$/;

/**
 * Whether what a pattern found may be said of a line the agent may have written: a count, one word that is a name, or the
 * name of a product. Anything longer is its sentence, and stays whole.
 */
const sure = ({ key, fills }: Pattern, found: RegExpExecArray): boolean =>
  key !== "with.moved" && fills.every((name, i) => name === "n" || (!NODES_OWN.test(name) && !SENTENCE.test(found[i + 1]!) && (/^\S+$/.test(found[i + 1]!) || (name === "name" && NAMED.test(found[i + 1]!)))));

function patternSaid(patterns: readonly Pattern[], done: string, wrote: boolean): string | null {
  for (const one of patterns) {
    const m = one.is.exec(done);
    if (m && (wrote || sure(one, m))) return actionWord(one.key, Object.fromEntries(one.fills.map((name, i) => [name, name === "n" ? Number(m[i + 1]) : m[i + 1]!])));
  }
  return null;
}

/** The kinds of thing a command line names (`DNS records`), as many words as the node puts together. */
const THINGS = /^[\w./-]+(?: [\w./-]+){0,5}$/;

/**
 * What a command line did on an integration (the node's `Subcommand::phrase`): its verb by the node's table (`cli.*`),
 * with the kinds of thing it was done to or none (`Merged pull requests on GitHub`, `Searched GitHub`, `Read from Notion`).
 * Space at either end says nothing; a verb alone, or words on more than one line, are shown as they were written.
 */
function commandSaid(done: string): string | null {
  const words = done.trim().split(" ");
  // `Rolled back`, `Commented on`: two words before one.
  for (const n of [2, 1]) {
    const verb = words.length > n ? actionWord(`cli.${keyOf(words.slice(0, n).join(" "))}`) : null;
    if (!verb) continue;
    const rest = words.slice(n).join(" ");
    const on = /^(.+) on (.+)$/.exec(rest);
    if (on && THINGS.test(on[1]!) && !SENTENCE.test(on[1]!) && NAMED.test(on[2]!)) return actionWord("with.didOn", { verb, things: on[1]!, name: on[2]! });
    const all = /^(?:(?:on|from) )?(.+)$/.exec(rest);
    if (all && NAMED.test(all[1]!)) return words[0] === "Checked" ? null : actionWord("with.didAllOn", { verb, name: all[1]! });
  }
  return null;
}

const upper = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** What a line's words are read beside: the tool and the kind the node said, and how a second half is put in the past. */
export interface LineFacts {
  toolId?: string;
  category?: string;
  settle?: (label: string) => string;
}

/** A whole line with nothing of its own in it, by its own words. */
const ownSaid = (done: string): string | null => (/["#/]/.test(done) ? null : actionWord(`said.${keyOf(done)}`));

/** A line of one part, in the app's words with none of its tense. */
function partSaid(done: string, facts: LineFacts): string | null {
  const own = ownSaid(done);
  if (own) return own;
  const id = bareToolId(facts.toolId);
  const file = FILE_TOOLS.test(id) ? FILE_LINE.exec(done) : null;
  if (file && !/^\d+ files$/.test(file[2]!)) return actionWord(`with.${file[1]!.toLowerCase()}`, { file: file[2]! });
  // A tool nobody knows is said by its name in words, as the node put it.
  if (id && done.startsWith("Used ") && keyOf(done.slice(5)) === keyOf(id)) return actionWord("with.used", { name: done.slice(5) });
  const wrote = nodeWrote(facts.toolId);
  const command = facts.category === "integration" ? (patternSaid(ON_NAME, done, wrote) ?? commandSaid(done)) : null;
  return command ?? patternSaid(PATTERNS, done, wrote);
}

/**
 * A line's words with none of its tense: its own phrase, else its pattern's. Null for one that is neither, the agent's own
 * sentence among them. Each place it may be cut at is tried once, so its time grows with its length and no faster.
 */
export function phraseSaid(done: string, facts: LineFacts = {}): string | null {
  const own = ownSaid(done);
  if (own) return own;
  if (done.endsWith(" in sandbox")) {
    const what = stepsSaid(done.slice(0, -" in sandbox".length), facts);
    return what && actionWord("with.inSandbox", { what });
  }
  // In an app: only a step on the screen says so, and the app is the last thing it says.
  if (facts.category === "browser") {
    const at = done.lastIndexOf(" in ");
    const app = done.slice(at + 4);
    const what = at > 0 && (nodeWrote(facts.toolId) || (NAMED.test(app) && !SENTENCE.test(app))) ? partSaid(done.slice(0, at), { ...facts, category: undefined }) : null;
    if (what) return actionWord("with.inApp", { what, app });
  }
  return stepsSaid(done, facts);
}

/** A script's steps of two kinds (`Read 4 files and ran 3 commands`): both, or neither. */
function stepsSaid(done: string, facts: LineFacts): string | null {
  const whole = partSaid(done, facts);
  if (whole) return whole;
  const settle = facts.settle ?? ((label: string) => label);
  for (let at = done.indexOf(" and "); at > 0; at = done.indexOf(" and ", at + 5)) {
    const first = partSaid(done.slice(0, at), facts);
    const second = first && partSaid(settle(upper(done.slice(at + 5))), facts);
    if (second) return actionWord("with.both", { first, second });
  }
  return null;
}

/**
 * An action's line in the app's language, from its English one as it is kept or cleaned (`shownLabel`): `正在读取 a.ts…`
 * while it says it runs, `已读取 a.ts` once it does not. Null in English, and for a line in words of the agent's own
 * ("Checking whether the hub answers"), which is shown as it was written.
 */
export function lineSaid(label: string, settle: (label: string) => string, facts: LineFacts = {}): string | null {
  if (!label || !actionsTranslated()) return null;
  const agent = /^Agent: (.+)$/.exec(label);
  if (agent) return actionWord("agentTask", { task: agent[1]! });
  if (label === "Thinking") return actionWord("thinking");
  const done = settle(label);
  // A tool's own words stand for a line of the node's nobody has here yet, never for a sentence of the agent's.
  const what = phraseSaid(done, { ...facts, settle }) ?? (nodeWrote(facts.toolId) ? actionWord(`tool.${keyOf(bareToolId(facts.toolId))}`) : null);
  if (!what) return null;
  // `在沙箱中运行测试` under way is `正在沙箱中运行测试…`: its own 在 is the one of 正在.
  return done === label ? actionWord("done", { what }) : actionWord("live", { what: what.replace(/^在\s?/, "") });
}

/** What a run of work did, each kind once (`summarizeActions`): one 已 in front of them all. Null in English. */
export function rollupSaid(kinds: ReadonlyArray<{ kind: string; n: number }>, rest: number): string | null {
  const said = kinds.map(({ kind, n }) => actionWord(`rollup.${kind}`, { n }));
  if (!said.length || said.some((s) => s === null)) return null;
  return actionWord("done", { what: said.join("，") })! + (rest > 0 ? actionWord("rollup.rest", { n: rest })! : "");
}

/** The verb of a line whose file is a chip of its own, and what stands after the chip: nothing, as a `…` there would stand alone, and 正在 says it is under way. Null in English. */
export function fileVerbSaid(verb: string, settle: (label: string) => string): { verb: string; after: string } | null {
  const done = settle(verb);
  const what = actionWord(`verb.${done.toLowerCase()}`);
  if (!what) return null;
  return { verb: actionWord(done === verb ? "done" : "liveVerb", { what })!, after: "" };
}

/** A background command's title (`namedJobTitle`) in the app's language; null in English and for one that is the command. */
export function jobTitleSaid(title: string): string | null {
  const own = actionWord(`job.${keyOf(title)}`);
  if (own) return own;
  const of = /^(Run Rust tests|Check Rust lints|Check Rust code) for (\S+)$/.exec(title);
  if (of) return actionWord(`job.${keyOf(of[1]!)}For`, { name: of[2]! });
  const one = /^(Build|Run) (\S+)$/.exec(title);
  return one && actionWord(`job.${one[1]!.toLowerCase()}`, { name: one[2]! });
}
