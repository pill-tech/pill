// What an action is drawn as: the first parser that knows its call, else the universal reading. Null only where there is
// nothing to read (no detail kept): the line opens to what it always did.

import type { ActionDetail } from "../blocks";
import { isBoilerplate } from "../actionLanguage";
import { isCodeModeCall } from "../codeMode";
import { EDITS, codeSearch, commandRun, fileChange, searchesCode } from "./parsers/coding";
import { cloud } from "./parsers/cloud";
import { github, githubList, saysByExit } from "./parsers/github";
import { message, messaging } from "./parsers/messaging";
import { productivity } from "./parsers/productivity";
import type { View } from "./parsers/records";
import { alike, answerOf, argOf, bag, commandSubject, countOf, fills, flagFacts, flagOf, isSecret, isUnread, jqColumns, labelOf, ranOf, readCall, scopeOf, shellLine, typedOf, unboxed, wholeOf, word } from "./parsers/universal";
import type { Call, Kept, Ran } from "./parsers/universal";
import { isOwn } from "./parsers/core";
import { searchesWeb, webSearch } from "./parsers/web";
import { boardPost, jobStart } from "./parsers/workspace";
import type { ActionFactsIn, ActionPresentation, Fact, RowChip, Section } from "./types";
import { exitSaid } from "./words";

type Shown = Omit<ActionPresentation, "raw">;

/** The most the node keeps of what a script's step returned, and of a subagent's (`CODE_MODE_OUTPUT_BYTES`, `TRACE_TEXT_BYTES`, `entries.rs`): cut there with no word of it. */
export const STEP_BYTES = 2 * 1024;
export const TRACE_BYTES = 16 * 1024;
/** Whether an answer stands at the size it was cut to: less than one character short of it. */
export const cutTo = (text: string | null | undefined, most: number): boolean => !!text && fills(text, most);

type Reader = (service: string, call: Call, output: string, state: string, how: Kept) => View | null;
const onGitHub: Reader = (_, call, output, __, how) => (call.kind === "cli" ? github(call, output, how) : null);
/** The services whose calls have a reading of their own, by their integration's id. */
const SERVICES: Readonly<Record<string, readonly Reader[]>> = {
  github: [onGitHub],
  ...Object.fromEntries(["emails", "fastmail", "imessage", "wacli", "slack", "telegram"].map((id) => [id, [messaging]])),
  ...Object.fromEntries(["cloudflare", "aws", "vercel", "docker", "better-stack", "sentry", "hetzner-cloud", "proxmox", "run-cloud"].map((id) => [id, [cloud]])),
  ...Object.fromEntries(["apple-calendar", "apple-reminders", "apple-notes", "linear", "notion", "stripe"].map((id) => [id, [productivity]])),
  // One sign-in, several servers: its mail and chat, and its calendar.
  "google-workspace": [messaging, productivity],
};
/** Whose call it was: its integration, or the server it named (`google-workspace_gmail` is one of Google's). */
function serviceOf(call: Call, integration: string): string {
  const said = (call.kind === "cli" ? call.integration : integration || call.server).toLowerCase().replace(/^dev\.pill\./, "");
  const whole = said.split("_")[0]!;
  return Object.hasOwn(SERVICES, said) ? said : Object.hasOwn(SERVICES, whole) ? whole : "";
}
/**
 * What a service's own parser makes of a call, over the universal reading: its chip is that one's, as the node reads the
 * same call for the folded line and knows no more of it.
 */
function flagship(call: Call, output: string, state: string, how: Kept, integration: string): Shown | null {
  const service = serviceOf(call, integration);
  if (!service) return null;
  let view: View | null = null;
  for (const read of SERVICES[service]!) if ((view ??= read(service, call, output, state, how))) break;
  if (!view) return null;
  const { given, ...own } = view;
  const { long, ...any } = universal(call, output, how);
  // A tool's own name says again what the line over it says in words: Raw has it. A program's words may say what it was given.
  return { chip: any.chip, subject: call.kind === "tool" ? null : any.subject, facts: any.facts, ...own, sections: [...(given ? [] : long), ...own.sections] };
}

function known(call: Call, output: string, state: string, exit: number | null, how: Kept, kept: boolean, delta: RowChip["delta"], integration: string): Shown | null {
  if (call.kind === "cli") return githubList(call, output, how) ?? message(call, output, state) ?? flagship(call, output, state, how, integration);
  return flagship(call, output, state, how, integration) ?? fileChange(call, kept, delta) ?? codeSearch(call, output, how) ?? webSearch(call, output, how) ?? message(call, output, state) ?? boardPost(call, output) ?? jobStart(call, state) ?? commandRun(call, output, exit);
}

/** An argument short enough to be read at a glance. */
const SHORT_MOST = 80;
/** The engine's own kinds of call on files, whose path a bar over the drawer says (`files`, Thread.tsx). */
const ON_FILES = /^(?:read_?file|read)$/i;

/** Whether a tool was asked to look for something: what came back in no shape of a search's is not counted as a list. */
const looked = (call: Call): boolean => call.kind === "tool" && ((searchesWeb(call.tool) && !!word(call.args.query)) || (searchesCode(call.tool) && !!(word(call.args.pattern) || word(call.args.query))));

/** `long`: what a tool was given that is no short fact, set out before its answer. */
function universal(call: Call, output: string, how: Kept): Shown & { long: Section[] } {
  const answer = answerOf(output, call.kind === "cli" ? jqColumns(flagOf(call, "jq") || flagOf(call, "q")) : [], { ...how, read: call.kind === "cli" || !!call.server });
  const count = answer.count && !looked(call) ? countOf(call, answer.count) : "";
  const target = call.kind === "cli" ? scopeOf(call) : "";
  const chip = count || target ? { ...(target ? { target } : {}), ...(count ? { count } : {}) } : null;
  // What every row says alike is said once, beside their count, less what the call itself asked for.
  const tally = (given: Fact[]) => (count ? [count, ...answer.same.filter((f) => !given.some((g) => g.v === f.v)).map(alike)] : []);
  if (call.kind === "cli") {
    const given = flagFacts(call);
    return { chip, subject: commandSubject(call), facts: given, tally: tally(given), sections: answer.sections, long: [] };
  }
  const onFile = ON_FILES.test(call.tool) || EDITS.test(call.tool);
  const facts: Fact[] = [];
  const long: Fact[] = [];
  for (const [k, v] of Object.entries(call.args)) {
    if (k === "kind" || v === null || v === undefined || v === "" || isSecret(k, v) || isUnread(v) || isBoilerplate(k, v) || (onFile && /^(?:path|paths|file_path)$/.test(k))) continue;
    const s = argOf(v);
    if (s) (s.length <= SHORT_MOST && !s.includes("\n") ? facts : long).push({ k: labelOf(k), v: s });
  }
  return { chip, subject: call.tool && !onFile ? { text: call.tool, mono: true, command: true } : null, facts, tally: tally(facts), sections: answer.sections, long: long.length ? [{ kind: "facts", rows: long }] : [] };
}
function anyCall(call: Call, output: string, how: Kept): Shown {
  const { long, ...shown } = universal(call, output, how);
  return { ...shown, sections: [...long, ...shown.sections] };
}

/** An integration's program that ended badly, or was stopped, though its call went well: what it said of that first, then what it was asked. */
function endedBadly(shown: Shown, ran: Ran): Shown {
  const said = [ran.stderr, ran.stdout].map((s) => s.trimEnd()).filter((s) => s.trim());
  const target = shown.chip?.target;
  const count = ran.exit && ran.exit > 0 ? exitSaid(ran.exit) : "";
  return {
    ...shown,
    chip: target || count ? { ...(target ? { target } : {}), ...(count ? { count } : {}) } : null,
    facts: [...(ran.exit ? [{ v: exitSaid(ran.exit) }] : []), ...shown.facts],
    tally: [],
    status: undefined,
    sections: [...said.map((text): Section => ({ kind: "text", text })), ...shown.sections],
  };
}

/** One whose exit is what it found (`gh pr checks` ends in 1 where a check failed): how it ended, and what it found as it is drawn when all is well. */
function byExit(call: Call, ran: Ran, how: Kept): Shown | null {
  const found = call.kind === "cli" && ran.exit && saysByExit(call) ? github(call, ran.stdout, how) : null;
  if (!found) return null;
  const { given: _, ...own } = found;
  const bad = endedBadly(flagship(call, "", "failed", how, "") ?? anyCall(call, "", how), { ...ran, stdout: "" });
  return { ...bad, ...own, facts: [...bad.facts.slice(0, 1), ...(own.facts ?? [])], sections: [...bad.sections, ...own.sections] };
}

/** One that went well and printed no answer: where it put it, or what it said beside it. */
function besides(shown: Shown, ran: Ran): Shown {
  if (ran.file) return { ...shown, sections: [...shown.sections, { kind: "facts", rows: [{ k: labelOf("output_file"), v: ran.file, mono: true }] }] };
  return !shown.sections.length && ran.stderr.trim() ? { ...shown, sections: [{ kind: "text", text: ran.stderr.trimEnd() }] } : shown;
}

/** Whether an answer came from outside Pill: an integration's program or server, or any other server's tool. */
const fromOutside = (call: Call, integration: string): boolean => call.kind === "cli" || !!integration || !isOwn(call);
/**
 * Words from outside, whoever read them, are read as a page's on the web: a link in them may name a path, `file:` or a
 * place in the app, and leads to none of these. Where the page they are of is known, its parser has said so.
 */
const asWeb = (sections: Section[]): Section[] => sections.map((s) => (s.kind === "words" && s.web === undefined ? { ...s, web: "" } : s));

/**
 * `most`: the most bytes that are kept of its answer, cut there with no word of it (`STEP_BYTES`, `TRACE_BYTES`). What such
 * a call was given is cut too where it is long. Left out for a line of the thread's own, kept whole.
 */
export function present(item: ActionFactsIn, detail: ActionDetail | null | undefined, most?: number): ActionPresentation | null {
  if (!detail || detail.input === undefined || detail.input === null) return null;
  const call = readCall(detail.input, item.integration);
  if (!call) return null;
  // A script's own call shows its source, and its steps are lines of their own (`ScriptSource`, Thread.tsx).
  if (call.kind === "tool" && isCodeModeCall(call.tool, { input: detail.input })) return null;
  const state = item.state ?? "done";
  const failed = state === "failed";
  const kept = most !== undefined;
  const run = typedOf(detail.input);
  const given = unboxed(detail.output ?? "");
  // What Pill's own tool says of a program it ran, opened: what it printed is the answer, and how it ended is not.
  const ran = call.kind === "cli" && !run && !failed ? ranOf(given) : null;
  const output = failed ? "" : ran ? unboxed(ran.stdout) : given;
  const how: Kept = { cut: ran ? ran.cut : kept && cutTo(detail.output, most), part: !!ran && (ran.truncated || ran.exit === null) };
  const exit = ran ? ran.exit : typeof detail.exit_code === "number" ? detail.exit_code : null;
  const bad = !failed && call.kind === "cli" && (ran ? ran.exit !== 0 : !!exit);
  const reading = (): Shown => known(call, bad ? "" : output, bad ? "failed" : state, exit, how, kept, item.delta, item.integration ?? "") ?? anyCall(call, bad ? "" : output, how);
  // A command that ended badly is drawn whole, though an integration's program is what it ran: it was typed in a shell.
  // What any other failed call printed is why it failed, said once over the view (`ActionView`), never read as an answer.
  const typed = run && (failed || bad) ? commandRun({ kind: "tool", server: "", tool: "exec", args: { command: run } }, given, exit) : null;
  let shown: Shown;
  if (typed && failed)
    // With nothing printed its exit is the reason, and is not said beside it again.
    shown = { ...typed, facts: given.trim() ? typed.facts : [] };
  else if (typed) {
    const target = reading().chip?.target;
    shown = { ...typed, chip: { ...(target ? { target } : {}), ...typed.chip } };
  } else if (ran) shown = bad ? (byExit(call, ran, how) ?? endedBadly(reading(), ran)) : besides(reading(), ran);
  else shown = reading();
  // An edit whose words were cut is its words, and its lines as they were counted before that.
  if (kept && item.delta && call.kind === "tool" && EDITS.test(call.tool) && !shown.chip) shown = { ...shown, chip: { delta: item.delta } };
  const command = call.kind === "cli" ? shellLine([call.program, ...call.argv]) : run || null;
  // An argument of several lines (a patch, a post) is Raw as it was written: in JSON it is one line of `\n`.
  const args = call.kind === "cli" ? { integration: call.integration, args: call.argv } : call.args;
  const written = call.kind === "cli" ? [] : Object.entries(call.args).flatMap(([k, v]) => (typeof v === "string" && v.includes("\n") ? [{ k: labelOf(k), v }] : []));
  const rest = Object.fromEntries(Object.entries(args).filter(([k, v]) => k !== "kind" && !(typeof v === "string" && v.includes("\n"))));
  // So is what a program printed, and the rest of what is said of its run is beside it.
  // Cut before either began, it has nothing of them to say, and Raw shows the answer itself.
  const printed = ran && !(ran.cut && !ran.stdout && !ran.stderr) ? { output: ran.stdout, errors: ran.stderr, rest: Object.keys(ran.rest).length ? wholeOf(ran.rest) : "" } : undefined;
  return { ...shown, sections: fromOutside(call, item.integration ?? "") ? asWeb(shown.sections) : shown.sections, chip: failed ? null : shown.chip, raw: { command, ...(call.kind === "tool" && call.tool && !command ? { tool: call.tool } : {}), input: Object.keys(rest).length ? wholeOf(rest) : "", written, ...(printed ? { printed } : {}) } };
}
