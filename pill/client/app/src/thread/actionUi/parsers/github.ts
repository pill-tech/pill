// What `gh` was asked, however it was asked to answer: `--json` records, the rows a `--jq … | @tsv` writes, or the plain
// words gh prints where nobody is at a terminal. Lists of pull requests and issues first, whose folded line the node reads
// too; then one of either, its checks and its diff, runs, releases, what was written on GitHub, and `gh api`.

import { joinFacts } from "../../../i18n/join";
import { sizeWords } from "../../../files/progress";
import { parsePatch } from "../../../md/patch";
import type { ActionPresentation, Fact, Hue, RecordRow, Section, Subject } from "../types";
import { counted, say } from "../words";
import { bagsAt, clockAt, col, countOfWords, factRows, factsSection, grid, gridView, isWhole, linkFact, msAt, namesAt, numAt, oneLine, othersOf, ranFor, rowsIn, stateWord, tabled, textAt, wholeJson, without } from "./records";
import type { Column, View } from "./records";
import { alike, answerOf, bag, flagFacts, flagOf, httpsHref, isCut, isSecret, jqColumns, jsonOf, labelOf, listOf, scopeOf, shellLine, tabRows, timeOf, word } from "./universal";
import type { Bag, CliCall, Kept } from "./universal";

type State = "open" | "draft" | "merged" | "closed";
const stateSaid = (s: State): string => say(`thread.native.state.${s}`);
const GLYPH: Readonly<Record<State, [icon: string, hue: Hue]>> = { open: ["i-pr", "go"], draft: ["i-pr-draft", "rest"], merged: ["i-pr-merged", "done"], closed: ["i-pr-closed", "stop"] };
const ISSUE: Readonly<Record<State, [icon: string, hue: Hue]>> = { ...GLYPH, open: ["i-ring", "go"], closed: ["i-check", "done"] };
const ORDER: readonly State[] = ["open", "draft", "merged", "closed"];

/** `owner/name`, neither of them `.` or `..`: as a link they would lead somewhere else. */
const isRepo = (repo: string): boolean => /^[\w.-]+\/[\w.-]+$/.test(repo) && !repo.split("/").some((part) => /^\.{1,2}$/.test(part));
const SHA = /^(?=.*\d)[0-9a-f]{7,40}$/;
/** gh's own lists, piped. */
const PLAIN: Readonly<Record<string, readonly string[]>> = { pr: ["number", "title", "headRefName", "state", "createdAt"], issue: ["number", "state", "title", "labels", "updatedAt"] };

interface Read {
  number: string;
  title: string;
  state: State;
  sha: string;
  at?: number;
  href: string;
}

function readRecord(r: Bag): Read | null {
  let number = word(r.number);
  let title = word(r.title);
  let state = word(r.state).toLowerCase();
  let draft = r.isDraft === true;
  let sha = "";
  let at = timeOf(r.mergedAt) ?? timeOf(r.closedAt) ?? timeOf(r.updatedAt) ?? timeOf(r.createdAt);
  let longest = "";
  for (const [k, v] of Object.entries(r)) {
    const s = word(v).trim();
    if (!s) continue;
    if (/^(?:open|closed|merged|draft)$/i.test(s)) state = k === "state" && state ? state : s.toLowerCase();
    else if (k === "isDraft" && s === "true") draft = true;
    else if (s === "true" || s === "false") continue;
    else if (!number && /^#?\d{1,7}$/.test(s)) number = s;
    else if (k !== "number" && k !== "title" && SHA.test(s)) sha ||= s.slice(0, 7);
    else if (at === undefined && timeOf(s) !== undefined) at = timeOf(s);
    else if (k.startsWith("#") && s.length > longest.length && s.includes(" ")) longest = s;
  }
  title ||= longest;
  number = number.replace(/^#/, "");
  // It becomes part of an address, so it is a number and nothing else.
  if (!/^\d{1,7}$/.test(number) || !title) return null;
  const known: State = draft || state === "draft" ? "draft" : state === "merged" || (!state && r.mergedAt) ? "merged" : state === "closed" ? "closed" : "open";
  return { number, title, state: known, sha, at, href: httpsHref(r.url) };
}

export function githubList(call: CliCall, output: string, { cut = false, part = false }: Kept = {}): Omit<ActionPresentation, "raw"> | null {
  const [noun, verb] = call.words;
  if (call.program !== "gh" || (noun !== "pr" && noun !== "issue") || verb !== "list") return null;
  const repo = flagOf(call, "repo");
  const columns = jqColumns(flagOf(call, "jq") || flagOf(call, "q"));
  if (part && output.trim()) return null;
  const json = jsonOf(output);
  const from = listOf(json) ?? (cut || isCut(output) ? null : tabRows(output, columns.length ? columns : PLAIN[noun])) ?? [];
  const read = from.map((r) => readRecord(bag(r)!)).filter((r) => r !== null);
  // One row it cannot read is a list it cannot read: the universal view says it whole.
  if (from.length && read.length !== from.length) return null;
  if (output.trim() && !from.length && !Array.isArray(json)) return null;
  const marks = noun === "pr" ? GLYPH : ISSUE;
  const path = noun === "pr" ? "pull" : "issues";
  const rows: RecordRow[] = read.map((r) => ({
    glyph: marks[r.state][0],
    hue: marks[r.state][1],
    id: `#${r.number}`,
    title: r.title,
    state: stateSaid(r.state),
    ...(r.sha ? { code: r.sha } : {}),
    ...(r.at !== undefined ? { at: r.at } : {}),
    ...(r.href || isRepo(repo) ? { href: r.href || `https://github.com/${repo}/${path}/${r.number}` } : {}),
  }));
  const tally = ORDER.flatMap((s) => {
    const n = read.filter((r) => r.state === s).length;
    return n ? [say(`thread.native.tally.${s}`, { n })] : [];
  });
  const count = counted(noun, rows.length);
  const target = scopeOf(call);
  return {
    chip: target || rows.length ? { ...(target ? { target } : {}), ...(rows.length ? { count } : {}) } : null,
    subject: repo ? { text: repo, ...(isRepo(repo) ? { href: `https://github.com/${repo}` } : {}) } : null,
    facts: flagFacts(call, ["repo"]),
    tally: tally.length > 1 ? tally : rows.length ? [count] : [],
    sections: rows.length ? [{ kind: "records", rows }] : [],
  };
}

// ------------------------------------------------------------------------------------------------ one of anything else

const METHOD = /^X([A-Z]{3,7})$/;
/** Switches of gh's that take no value, though a word may follow one (`gh pr merge --squash 7`). */
const BARE = new Set(["squash", "merge", "rebase", "delete-branch", "admin", "auto", "approve", "request-changes", "comment", "comments", "edit-last", "latest", "prerelease", "generate-notes", "log", "log-failed", "exit-status", "name-only", "patch", "required", "fail-fast"]);
/** The call with what follows such a switch, or a method written on to its flag (`-XDELETE`), read as the word it is. */
function settled(c: CliCall): CliCall {
  const words = [...c.words];
  const flags = c.flags.map(([k, v]): CliCall["flags"][number] => ((BARE.has(k) || METHOD.test(k)) && v !== true ? (words.push(v), [k, true]) : [k, v]));
  return { ...c, words, flags };
}
const given = (c: CliCall, name: string): boolean => c.flags.some(([k, v]) => k === name && v !== "false");
const jqOf = (c: CliCall): string => flagOf(c, "jq") || flagOf(c, "q");
/**
 * The rows gh wrote: its `--json`, what a `--jq … | @tsv` wrote under the names it says, else its own columns. Null where a
 * `--jq` wrote a column that is not one of `drawn`: the universal reading says every one.
 */
function rowsBy(c: CliCall, output: string, how: Kept, plain: readonly string[], drawn: readonly string[]): Bag[] | null {
  if (wholeJson(output, how) !== undefined) return rowsIn(output, how);
  if (!isWhole(output, how)) return null;
  const jq = jqOf(c);
  if (!jq && !flagOf(c, "json") && !flagOf(c, "template") && !flagOf(c, "t")) return tabRows(output, plain);
  const columns = jqColumns(jq);
  const known = columns.length > 0 && new Set(columns).size === columns.length && columns.every((k) => drawn.includes(k));
  const rows = known ? tabRows(output, columns) : null;
  return rows?.every((r) => Object.hasOwn(r, columns[0]!)) ? rows : null;
}

const NUMBER = /^#?(\d{1,7})$/;
const PAGE = /^https:\/\/github\.com\/([\w.-]{1,100}\/[\w.-]{1,100})\/(?:pull|issues)\/(\d{1,7})(?:[/?#]|$)/;
interface Target {
  repo: string;
  number: string;
}
/** The pull request or issue an address of GitHub's is of. */
function pageAt(said: string): Target | null {
  const page = said.length < 400 ? PAGE.exec(said) : null;
  return page && isRepo(page[1]!) ? { repo: page[1]!, number: page[2]! } : null;
}
/** Which pull request or issue: by its number, or its page's address; its repository, by that or by `--repo`. */
function targetOf(c: CliCall, said = c.words[2] ?? ""): Target {
  const page = pageAt(said);
  const repo = page?.repo ?? flagOf(c, "repo");
  return { repo: isRepo(repo) ? repo : "", number: page?.number ?? NUMBER.exec(said)?.[1] ?? "" };
}
const subjectOf = ({ repo, number }: Target, path: "pull" | "issues"): Subject | undefined =>
  repo ? { text: number ? `${repo} #${number}` : repo, href: `https://github.com/${repo}${number ? `/${path}/${number}` : ""}` } : number ? { text: `#${number}` } : undefined;
const facts = (c: CliCall, ...skip: string[]): Fact[] => flagFacts(c, ["repo", ...skip]);

/** A page of GitHub's own; anywhere else is no row's link, whatever its record says: a fact says the host it opens. */
const onGitHub = (v: unknown): string => {
  const href = httpsHref(v);
  return href && new URL(href).host === "github.com" ? href : "";
};

type Went = "passed" | "failed" | "running" | "waiting" | "skipped" | "cancelled" | "neutral";
const WENT: Readonly<Record<Went, [icon: string, hue: Hue]>> = { failed: ["i-x", "stop"], cancelled: ["i-stop", "rest"], running: ["i-loop", "rest"], waiting: ["i-clock", "rest"], passed: ["i-check", "go"], neutral: ["i-minus", "rest"], skipped: ["i-skip", "rest"] };
/** What needs a person first, what needs nobody last. */
const WENT_ORDER: readonly Went[] = ["failed", "cancelled", "running", "waiting", "passed", "neutral", "skipped"];
const WENT_BY: Readonly<Record<string, Went>> = {
  pass: "passed", success: "passed", fail: "failed", failure: "failed", timed_out: "failed", startup_failure: "failed", action_required: "failed", error: "failed", cancel: "cancelled", cancelled: "cancelled",
  skipping: "skipped", skipped: "skipped", neutral: "neutral", stale: "neutral", in_progress: "running", pending: "waiting", queued: "waiting", waiting: "waiting", requested: "waiting", expected: "waiting",
};
const wentOf = (...said: string[]): Went | null => {
  const word = said.map((s) => s.trim().toLowerCase()).find((s) => s && s !== "completed") ?? "";
  return Object.hasOwn(WENT_BY, word) ? WENT_BY[word]! : null;
};
const wentTally = (all: readonly Went[]): string[] =>
  WENT_ORDER.flatMap((w) => {
    const n = all.filter((x) => x === w).length;
    return n ? [say(`thread.native.int.tally.${w}`, { n })] : [];
  });

interface Ran {
  title: string;
  went: Went;
  ms: number | undefined;
  href: string;
  at?: number;
  branch?: string;
}
/** One that is not over, or was never begun, says no time: a dash before `Running` is nothing to read. */
const ranRow = (r: Ran): RecordRow => ({ glyph: WENT[r.went][0], hue: WENT[r.went][1], id: r.ms === undefined ? "" : ranFor(r.ms), title: r.title, state: say(`thread.native.int.went.${r.went}`), ...(r.at !== undefined ? { at: r.at } : {}), ...(r.href ? { href: r.href } : {}) });
/** `2m6s`, `1h2m0s`, `44s`, `0`, as gh writes how long a thing ran. */
function spanOf(said: string): number | undefined {
  const m = /^(?:(\d{1,4})h)?(?:(\d{1,4})m)?(?:(\d{1,4})(?:\.\d{1,9})?s)?$/.exec(said);
  return !said || said === "0" || !m ? undefined : ((Number(m[1] ?? 0) * 60 + Number(m[2] ?? 0)) * 60 + Number(m[3] ?? 0)) * 1000;
}
/** How long from one moment to another; none where it is not over, or its clock went back. */
const spent = (r: Bag, from: string, to: string): number | undefined => {
  const a = msAt(r, from);
  const b = msAt(r, to);
  return a !== undefined && b !== undefined && b >= a ? b - a : undefined;
};

/** `gh pr checks`: a line each, or its `--json`; what failed first. */
function checks(c: CliCall, output: string, how: Kept): Ran[] | null {
  const rows = rowsBy(c, output, how, ["name", "bucket", "ran", "link", "description"], ["name", "bucket", "state", "link", "startedAt", "completedAt"]);
  const read = rows?.map((r): Ran | null => {
    const went = wentOf(word(r.bucket), word(r.state));
    const title = word(r.name);
    return went && title ? { title, went, ms: spanOf(word(r.ran)) ?? spent(r, "startedAt", "completedAt"), href: onGitHub(r.link) } : null;
  });
  return read && read.every((r) => r !== null) ? read.sort((a, b) => WENT_ORDER.indexOf(a.went) - WENT_ORDER.indexOf(b.went)) : null;
}
const ranView = (rows: Ran[]): Pick<View, "tally" | "sections"> => ({ tally: wentTally(rows.map((r) => r.went)), sections: rows.length ? [{ kind: "records", rows: rows.map(ranRow) }] : [] });

/** `gh run list`: a line each, or its `--json`. */
function runs(c: CliCall, output: string, how: Kept, repo: string): Ran[] | null {
  const plain = ["status", "conclusion", "displayTitle", "workflowName", "headBranch", "event", "databaseId", "ran", "createdAt"];
  // Its number is in its page's address alone, so there only where its repository is known.
  const rows = rowsBy(c, output, how, plain, ["status", "conclusion", "displayTitle", "workflowName", "name", "headBranch", "createdAt", "startedAt", "updatedAt", "url", ...(repo ? ["databaseId"] : [])]);
  const read = rows?.map((r): Ran | null => {
    const went = wentOf(word(r.conclusion), word(r.status));
    const flow = textAt(r, "workflowName", "name");
    const what = textAt(r, "displayTitle") || flow;
    if (!went || !what) return null;
    const id = word(r.databaseId);
    const at = msAt(r, "createdAt", "startedAt");
    const over = went !== "running" && went !== "waiting";
    return {
      title: flow && flow !== what ? `${flow}: ${what}` : what,
      went,
      ms: spanOf(word(r.ran)) ?? (over ? spent(r, "startedAt", "updatedAt") : undefined),
      href: onGitHub(r.url) || (repo && /^\d{1,20}$/.test(id) ? `https://github.com/${repo}/actions/runs/${id}` : ""),
      branch: word(r.headBranch),
      ...(at !== undefined ? { at } : {}),
    };
  });
  return read && read.every((r) => r !== null) ? read : null;
}
function runList(c: CliCall, output: string, how: Kept, repo: string, asked: readonly Fact[]): View | null {
  const rows = runs(c, output, how, repo);
  if (!rows) return null;
  // The branch they are all on is said once; where they are on several, each says its own.
  const branches = new Set(rows.map((r) => r.branch));
  const one = branches.size === 1 ? rows[0]?.branch : "";
  const view = ranView(one ? rows : rows.map((r) => (r.branch ? { ...r, title: `${r.title} (${r.branch})` } : r)));
  return { ...view, tally: [...view.tally!, ...(one && !asked.some((f) => f.v === one) ? [`${col("branch")} ${one}`] : [])] };
}

/** The mark gh sets before a run and each job of one. */
const MARKS: Readonly<Record<string, Went>> = { "✓": "passed", X: "failed", "*": "running", "-": "skipped" };
/** `gh run view`: its jobs, and where one failed, the step that did. */
function runView(output: string, how: Kept, repo: string): View | null {
  const r = bag(wholeJson(output, how));
  if (r) {
    const jobs = bagsAt(r, "jobs");
    const read = jobs.map((j): Ran | null => {
      const went = wentOf(word(j.conclusion), word(j.status));
      return went && word(j.name) ? { title: word(j.name), went, ms: spent(j, "startedAt", "completedAt"), href: onGitHub(j.url) } : null;
    });
    if (!jobs.length || read.some((j) => !j)) return null;
    const went = wentOf(word(r.conclusion), word(r.status));
    const failed = jobs.flatMap((j) => bagsAt(j, "steps").filter((s) => wentOf(word(s.conclusion)) === "failed").map((s) => `${word(j.name)}: ${word(s.name)}`));
    const about = factRows([[col("title"), textAt(r, "displayTitle", "workflowName")], [col("status"), went ? say(`thread.native.int.went.${went}`) : ""], [col("branch"), word(r.headBranch), "mono"], [col("failedAt"), oneLine(failed.join(", "))]]);
    const view = ranView(read as Ran[]);
    const others = othersOf(r, new Set(["jobs", "conclusion", "status", "headBranch", "url", textAt(r, "displayTitle") ? "displayTitle" : "workflowName"]));
    return { ...view, sections: [...factsSection([...about, ...linkFact(col("url"), r.url), ...others]), ...view.sections] };
  }
  if (!isWhole(output, how)) return null;
  const lines = output.split("\n");
  const head = lines.find((l) => l.trim()) ?? "";
  const from = lines.indexOf("JOBS");
  if (from < 0 || !Object.hasOwn(MARKS, head[0] ?? "") || head[1] !== " ") return null;
  const read: Ran[] = [];
  const failed: string[] = [];
  let job = "";
  for (const l of lines.slice(from + 1)) {
    if (!l.trim()) break;
    const mark = l.trimStart()[0]!;
    const went = Object.hasOwn(MARKS, mark) ? MARKS[mark]! : null;
    // A job is at the line's start; the steps of one that failed are set in under it.
    if (/^\s/.test(l)) {
      if (went === "failed") failed.push(`${job}: ${l.trim().slice(2)}`);
      continue;
    }
    if (!went || l[1] !== " ") return null;
    const said = l.slice(2);
    const idAt = said.lastIndexOf(" (ID ");
    const id = idAt < 0 ? "" : said.slice(idAt + 5).replace(/\)$/, "");
    const named = idAt < 0 ? said : said.slice(0, idAt);
    const inAt = named.lastIndexOf(" in ");
    const ms = inAt < 0 ? undefined : spanOf(named.slice(inAt + 4));
    job = ms === undefined ? named : named.slice(0, inAt);
    const run = /^\d{1,20}$/.exec(head.slice(head.lastIndexOf(" ") + 1))?.[0];
    read.push({ title: job, went, ms, href: repo && run && /^\d{1,20}$/.test(id) ? `https://github.com/${repo}/actions/runs/${run}/job/${id}` : "" });
  }
  if (!read.length) return null;
  const view = ranView(read);
  const title = head.slice(2, head.lastIndexOf(" · ") > 2 ? head.lastIndexOf(" · ") : undefined);
  return { ...view, sections: [...factsSection(factRows([[col("title"), title], [col("status"), say(`thread.native.int.went.${MARKS[head[0]!]!}`)], [col("failedAt"), oneLine(failed.join(", "))]])), ...view.sections] };
}

/** What gh prints of one thing where nobody is at a terminal: a line each of what it is, `--`, then its words. */
function headed(text: string): { head: Bag; body: string } | null {
  const head: Bag = {};
  let from = 0;
  for (let n = 0; n < 500; n++) {
    const end = text.indexOf("\n", from);
    const line = end < 0 ? text.slice(from) : text.slice(from, end);
    const over = line === "--";
    if (!over && line.trim()) {
      const colon = line.indexOf(":\t");
      if (colon < 1 || colon > 40 || !/^[a-z-]+$/.test(line.slice(0, colon))) return null;
      const key = line.slice(0, colon);
      const v = line.slice(colon + 2);
      if (key === "asset") ((head.assets ??= []) as Bag[]).push({ name: v });
      else head[key] = v;
    }
    if (end < 0 || over) return Object.keys(head).length > 2 ? { head, body: end < 0 ? "" : text.slice(end + 1) } : null;
    from = end + 1;
  }
  return null;
}
/** Words written on GitHub, less the notes a template leaves in them that nobody is shown. */
const wordsSection = (body: string): Section[] => {
  const said = without(body.replace(/\r/g, ""), "<!--", "-->").replace(/\n{3,}/g, "\n\n").trim();
  return said ? [{ kind: "words", body: said }] : [];
};

const REVIEWED: Readonly<Record<string, "approved" | "changes" | "required">> = { APPROVED: "approved", CHANGES_REQUESTED: "changes", REVIEW_REQUIRED: "required" };
const WHEN: readonly string[] = ["mergedAt", "closedAt", "updatedAt", "createdAt"];
/** Lists a pull request or an issue is asked for, each a table of its own: what they hold is too much for a fact. */
const UNDER: Readonly<Record<string, () => Column[]>> = {
  files: () => [{ label: col("file"), of: (f) => word(f.path), as: "mono" }, { label: col("changes"), of: (f) => (numAt(f, "additions") === undefined ? "" : `+${numAt(f, "additions")} −${numAt(f, "deletions") ?? 0}`) }],
  commits: () => [{ label: col("title"), of: (c) => oneLine(word(c.messageHeadline)) }, { label: col("id"), of: (c) => word(c.oid).slice(0, 7), as: "mono" }, { label: col("author"), of: (c) => namesAt(c, "authors") }, { label: col("when"), of: (c) => word(c.committedDate), as: "time" }],
  reviews: () => reviewed(),
  latestReviews: () => reviewed(),
  comments: () => [{ label: col("author"), of: (c) => namesAt(c, "author") || "–" }, { label: col("comment"), of: (c) => oneLine(without(word(c.body), "<!--", "-->"), 400) }, { label: col("when"), of: (c) => word(c.createdAt), as: "time" }],
};
const reviewed = (): Column[] => [{ label: col("author"), of: (r) => namesAt(r, "author") || "–" }, { label: col("status"), of: (r) => stateWord(word(r.state)) }, { label: col("comment"), of: (r) => oneLine(without(word(r.body), "<!--", "-->"), 400) }, { label: col("when"), of: (r) => word(r.submittedAt), as: "time" }];

/**
 * `gh pr view` and `gh issue view`: it as its list has it, what is known of it, its words, and what was said under it.
 * Every field that was asked for is somewhere here: what has no place of its own is a fact under its own name.
 */
function ticket(output: string, how: Kept, noun: "pr" | "issue", target: Target): View | null {
  const plain = wholeJson(output, how) === undefined && isWhole(output, how) ? headed(output) : null;
  const r = plain?.head ?? bag(wholeJson(output, how));
  if (!r || !word(r.title)) return null;
  const drawn = new Set(["title", "body", "url"]);
  /** A fact of these fields: where it says nothing, they are not drawn yet. */
  const of = (keys: readonly string[], label: string, v: string, mono?: "mono"): Fact[] => {
    if (v) for (const k of keys) drawn.add(k);
    return factRows([[label, v, mono]]);
  };
  const url = onGitHub(r.url);
  const page = pageAt(url);
  const number = NUMBER.exec(word(r.number))?.[1] ?? page?.number ?? target.number;
  // Plain counts come as words, and no count is no change.
  const plus = numAt(r, "additions") ?? (plain && /^\d{1,9}$/.test(word(r.additions)) ? Number(r.additions) : undefined);
  const minus = numAt(r, "deletions") ?? (plain && /^\d{1,9}$/.test(word(r.deletions)) ? Number(r.deletions) : undefined);
  const files = numAt(r, "changedFiles");
  const review = word(r.reviewDecision);
  const rollup = bagsAt(r, "statusCheckRollup").map((c) => wentOf(word(c.conclusion), word(c.state), word(c.status))).filter((w) => w !== null);
  const branch = [word(r.headRefName), word(r.baseRefName)];
  const said = word(r.state).toUpperCase();
  const over = said === "MERGED" || said === "CLOSED";
  const row = said && number ? readRecord({ number, title: r.title, state: said, isDraft: r.isDraft, mergedAt: r.mergedAt, closedAt: r.closedAt, updatedAt: r.updatedAt, createdAt: r.createdAt }) : null;
  if (row) for (const k of ["number", "state", "isDraft", ...WHEN.filter((k) => timeOf(r[k]) !== undefined).slice(0, 1)]) drawn.add(k);
  if (number) drawn.add("number");
  // Whether it can be merged is only so while it is open.
  if (over) drawn.add("mergeable");
  const states: Readonly<Record<string, State>> = { OPEN: r.isDraft === true ? "draft" : "open", DRAFT: "draft", MERGED: "merged", CLOSED: "closed" };
  const about = [
    ...(row ? [] : [...of([], col("title"), word(r.title)), ...of(["state", "isDraft"], col("status"), Object.hasOwn(states, said) ? stateSaid(states[said]!) : "")]),
    ...of(["headRefName", "baseRefName"], col("branch"), branch[0] && branch[1] ? `${branch[0]} → ${branch[1]}` : branch[0]! || branch[1]!, "mono"),
    ...of(["additions", "deletions", "changedFiles"], col("changes"), plus === undefined || minus === undefined ? "" : joinFacts([`+${plus} −${minus}`, ...(files ? [counted("file", files)] : [])])),
    ...of(["reviewDecision"], col("review"), Object.hasOwn(REVIEWED, review) ? say(`thread.native.int.review.${REVIEWED[review]!}`) : ""),
    ...of(["statusCheckRollup"], col("checks"), joinFacts(wentTally(rollup))),
    ...of(["mergeable"], col("merge"), over ? "" : word(r.mergeable) === "CONFLICTING" ? say("thread.native.int.merge.conflicts") : word(r.mergeable) === "MERGEABLE" ? say("thread.native.int.merge.clean") : ""),
    ...of(["author"], col("author"), namesAt(r, "author")),
    ...of(["reviewers"], col("reviewers"), oneLine(word(r.reviewers))),
    ...of(["assignees"], col("assignees"), namesAt(r, "assignees")),
    ...of(["labels"], col("labels"), namesAt(r, "labels")),
    ...of(["milestone"], col("milestone"), namesAt(r, "milestone")),
  ];
  const under = Object.entries(UNDER).flatMap(([k, columns]): Section[] => {
    const all = Array.isArray(r[k]) ? bagsAt(r, k) : null;
    const made = all?.length ? tabled(grid(all, columns())) : [];
    if (made.length) drawn.add(k);
    // Asked for, and there are none: that is its answer.
    else if (all && !(r[k] as unknown[]).length) drawn.add(k), about.push({ k: labelOf(k), v: "0" });
    return made;
  });
  // gh prints these of every one: none is no news.
  if (plain) for (const k of ["auto-merge", "comments"]) if (/^(?:disabled|0)$/.test(word(r[k]))) drawn.add(k);
  const marks = noun === "pr" ? GLYPH : ISSUE;
  const path = noun === "pr" ? "pull" : "issues";
  const repo = target.repo || page?.repo || "";
  const href = url || subjectOf({ ...target, number }, path)?.href;
  return {
    subject: row ? (repo ? { text: repo, href: `https://github.com/${repo}` } : null) : (subjectOf({ repo, number }, path) ?? null),
    sections: [
      ...(row ? [{ kind: "records" as const, rows: [{ glyph: marks[row.state][0], hue: marks[row.state][1], id: `#${row.number}`, title: row.title, state: stateSaid(row.state), ...(row.at !== undefined ? { at: row.at } : {}), ...(href ? { href } : {}) }] }] : []),
      ...factsSection([...about, ...(row && url ? [] : linkFact(col("url"), r.url)), ...othersOf(r, drawn)]),
      ...wordsSection(plain ? plain.body : word(r.body)),
      ...under,
    ],
  };
}

/** The most files of one change drawn whole: the rest are named, with their lines, under them. */
const DIFFS_MOST = 6;
/** The most of a file's lines drawn as a change. */
const DIFF_LINES_MOST = 3_000;
interface FileDiff {
  path: string;
  patch: string;
  added: number;
  removed: number;
}
const ESCAPED: Readonly<Record<string, number>> = { a: 7, b: 8, t: 9, n: 10, v: 11, f: 12, r: 13, '"': 34, "\\": 92 };
/** A path as Git writes one: in quotes, each byte of what is not ASCII as `\303`, where it has any; as it is where it has none. */
function pathOf(said: string): string {
  const path = said.replace(/\t$/, "");
  if (path.length < 2 || !path.startsWith('"') || !path.endsWith('"')) return path;
  const bytes: number[] = [];
  for (const m of path.slice(1, -1).matchAll(/\\([0-3][0-7]{2})|\\(.)|([^\\]+)/gsu)) {
    if (m[1]) bytes.push(parseInt(m[1], 8));
    else if (m[2]) bytes.push(...(Object.hasOwn(ESCAPED, m[2]) ? [ESCAPED[m[2]]!] : new TextEncoder().encode(m[2])));
    else for (const b of new TextEncoder().encode(m[3])) bytes.push(b);
  }
  return new TextDecoder().decode(new Uint8Array(bytes));
}
/** A patch of several files, a file at a time. What names a file stands before its first `@@`: under it, such a line is its own. */
export function filesOf(patch: string): FileDiff[] {
  const files: FileDiff[] = [];
  let head: string[] = [];
  let body: string[] = [];
  const end = () => {
    if (!head.length) return;
    const named = (mark: string) => pathOf(head.find((l) => l.startsWith(mark))?.slice(mark.length) ?? "");
    const side = (mark: string, of: string) => (named(mark).startsWith(of) ? named(mark).slice(of.length) : "");
    const last = head[0]!.endsWith('"') ? head[0]!.lastIndexOf(' "b/') : head[0]!.lastIndexOf(" b/");
    const path = side("+++ ", "b/") || side("--- ", "a/") || named("rename to ") || pathOf(head[0]!.slice(last + 1)).replace(/^b\//, "");
    const lines = parsePatch(body.join("\n")).flatMap((h) => h.lines);
    files.push({ path, patch: body.join("\n"), added: lines.filter((l) => l.kind === "+").length, removed: lines.filter((l) => l.kind === "-").length });
    head = [];
    body = [];
  };
  for (const l of patch.replace(/\r\n/g, "\n").split("\n")) {
    if (l.startsWith("diff --git ")) {
      end();
      head = [l];
    } else if (body.length || l.startsWith("@@ ")) body.push(l);
    else if (head.length) head.push(l);
  }
  end();
  return files;
}
function diffView(output: string, how: Kept): View | null {
  if (!output.startsWith("diff --git ") || !isWhole(output, how)) return null;
  const files = filesOf(output);
  const size = (f: FileDiff) => f.added + f.removed;
  const drawn = files.filter((f) => size(f) && f.patch.length < 200_000 && parsePatch(f.patch).reduce((n, h) => n + h.lines.length, 0) <= DIFF_LINES_MOST).slice(0, DIFFS_MOST);
  const rest = files.filter((f) => !drawn.includes(f));
  const total = (k: "added" | "removed") => files.reduce((n, f) => n + f[k], 0);
  const one = files.length === 1;
  const lines = (f: FileDiff) => `+${f.added} −${f.removed}`;
  const table = rest.length ? grid(rest.map((f) => ({ ...f })), [{ label: col("file"), of: (f) => word(f.path), as: "mono" }, { label: col("changes"), of: (f) => lines(f as unknown as FileDiff) }]) : null;
  return {
    tally: [counted("file", files.length), `+${total("added")} −${total("removed")}`],
    sections: [
      // Each under its own name, as a patch of several files is; a repository's, so nothing here is opened by it.
      ...drawn.map((f): Section => ({ kind: "diff", path: f.path, patch: f.patch, numbered: true, lines: parsePatch(f.patch).reduce((n, h) => n + h.lines.length, 0), ...(one ? {} : { head: { added: f.added, removed: f.removed, gone: true } }) })),
      ...tabled(table),
    ],
    ...(one ? { facts: [{ k: col("file"), v: files[0]!.path, mono: true }] } : {}),
  };
}

const TAG = /^[\w.+-]{1,100}$/;
const releaseKind = (r: Bag): string => {
  const said = word(r.type).toLowerCase();
  const is = (k: string) => r[k] === true || r[k] === "true";
  const kind = is("isDraft") || said === "draft" ? "draft" : is("isPrerelease") || said === "pre-release" ? "pre" : is("isLatest") || said === "latest" ? "latest" : "";
  return kind && say(`thread.native.int.release.${kind}`);
};
const RELEASE_IS = ["isDraft", "isPrerelease", "isLatest"];
function releases(c: CliCall, output: string, how: Kept, repo: string, asked: readonly Fact[]): View | null {
  const rows = rowsBy(c, output, how, ["name", "type", "tagName", "publishedAt"], ["name", "tagName", "publishedAt", "createdAt", ...RELEASE_IS]);
  // A column named for whether it is so may hold words a `--jq` chose instead.
  if (!rows?.every((r) => word(r.tagName) && RELEASE_IS.every((k) => typeof r[k] !== "string" || /^(?:true|false)?$/.test(word(r[k]))))) return null;
  return gridView(rows, countOfWords(["release", "list"], rows.length), [
    { label: col("name"), of: (r) => word(r.name) || word(r.tagName) },
    { label: col("tag"), of: (r) => word(r.tagName), as: "mono" },
    { label: col("type"), of: releaseKind },
    { label: col("published"), of: (r) => word(r.publishedAt) || word(r.createdAt), as: "time" },
  ], asked, (r) => (repo && TAG.test(word(r.tagName)) ? `https://github.com/${repo}/releases/tag/${encodeURIComponent(word(r.tagName))}` : ""));
}
function release(output: string, how: Kept): View | null {
  const plain = wholeJson(output, how) === undefined && isWhole(output, how) ? headed(output) : null;
  const r = plain?.head ?? bag(wholeJson(output, how));
  const tag = r ? textAt(r, "tagName", "tag") : "";
  if (!r || !tag) return null;
  const assets = bagsAt(r, "assets");
  const table = assets.length
    ? grid(assets, [{ label: col("file"), of: (a) => word(a.name) }, { label: col("size"), of: (a) => (numAt(a, "size") === undefined ? "" : sizeWords(numAt(a, "size")!)) }, { label: col("downloads"), of: (a) => numAt(a, "downloadCount"), as: "num" }])
    : null;
  const kind = releaseKind({ ...r, type: r.draft === "true" ? "draft" : r.prerelease === "true" ? "pre-release" : "" });
  return {
    tally: assets.length ? [counted("file", assets.length)] : [],
    sections: [
      ...factsSection([
        ...factRows([[col("name"), textAt(r, "name", "title")], [col("tag"), tag, "mono"], [col("type"), kind], [col("author"), namesAt(r, "author")], [col("published"), clockAt(r, "publishedAt", "published", "createdAt")]]),
        ...linkFact(col("url"), r.url),
        ...(plain ? [] : othersOf(r, new Set(["name", "tagName", "author", "url", "body", "assets", ...RELEASE_IS, textAt(r, "publishedAt") ? "publishedAt" : "createdAt"]))),
      ]),
      ...wordsSection(plain ? plain.body : word(r.body)),
      ...tabled(table),
    ],
  };
}

/** What was written on GitHub: a pull request or an issue made, a comment, a review. Its page is where gh said it is. */
function written(c: CliCall, output: string, noun: "pr" | "issue", verb: string, how: Kept): View | null {
  const body = flagOf(c, "body") || flagOf(c, "b");
  const title = flagOf(c, "title") || flagOf(c, "t");
  const page = isWhole(output, how) ? pageAt(output.trim().split("\n").at(-1) ?? "") : null;
  // Where it printed no page, what it printed is all there is to say of how it went.
  const printed = !page && output.trim() ? answerOf(output, [], how).sections : [];
  const path = noun === "pr" ? "pull" : "issues";
  if (verb === "create") {
    if (!title) return null;
    const state: State = given(c, "draft") || (noun === "pr" && given(c, "d")) ? "draft" : "open";
    const marks = noun === "pr" ? GLYPH : ISSUE;
    const made = page ? [{ kind: "records" as const, rows: [{ glyph: marks[state][0], hue: marks[state][1], id: `#${page.number}`, title, state: stateSaid(state), href: `https://github.com/${page.repo}/${path}/${page.number}` }] }] : factsSection(factRows([[col("title"), title]]));
    const { repo } = targetOf(c, "");
    return { subject: repo ? { text: repo, href: `https://github.com/${repo}` } : null, facts: facts(c, "title", "t", "body", "b", "draft", "d"), sections: [...made, ...wordsSection(body), ...printed], given: true };
  }
  const target = targetOf(c);
  const on = target.number ? target : (page ?? target);
  const subject = subjectOf(on, path);
  // Its words may have been given on a pipe, which no call keeps.
  return subject ? { subject, facts: facts(c, "body", "b", "edit-last"), sections: [...wordsSection(body), ...printed], given: true } : null;
}

/** The fields a `gh api` call sends, by the flags they come under. */
const FIELDS = new Set(["f", "F", "field", "raw-field"]);
/** An endpoint as it was asked for, less any key in its query. */
function endpointOf(said: string): string {
  const path = said.replace(/^https:\/\/api\.github\.com\//, "").replace(/^\//, "").slice(0, 300);
  const at = path.indexOf("?");
  if (at < 0) return path;
  const kept = path.slice(at + 1).split("&").filter((p) => !isSecret(p.split("=")[0]!));
  return kept.length ? `${path.slice(0, at)}?${kept.join("&")}` : path.slice(0, at);
}
function api(c: CliCall, output: string, how: Kept): View | null {
  const endpoint = endpointOf(c.words[1] ?? "");
  if (!endpoint || /\s/.test(endpoint)) return null;
  const sends = c.flags.some(([k]) => FIELDS.has(k) || k === "input");
  const method = (flagOf(c, "method") || flagOf(c, "X") || c.flags.map(([k]) => METHOD.exec(k)?.[1]).find(Boolean) || (sends || endpoint === "graphql" ? "POST" : "GET")).toUpperCase();
  const fields = c.flags.flatMap(([k, v]): Fact[] => {
    const eq = FIELDS.has(k) && v !== true ? v.indexOf("=") : -1;
    if (eq < 1 || v === true) return [];
    const name = v.slice(0, eq);
    const said = v.slice(eq + 1);
    // A whole text (a body, a query) is Raw's.
    return isSecret(name, said) || !said || said.length > 80 || said.includes("\n") ? [] : [{ k: labelOf(name), v: said }];
  });
  const answer = answerOf(output, jqColumns(jqOf(c)), how);
  const of = endpoint.split("?")[0]!.split("/").at(-1)!.toLowerCase();
  const rest = facts(c, "method", "X", "input", ...FIELDS).filter((f) => !/^X[A-Z]/.test(f.v));
  return {
    subject: { text: `${/^[A-Z]{3,7}$/.test(method) ? method : "GET"} ${endpoint}`, mono: true },
    facts: [...fields, ...rest],
    tally: answer.count ? [countOfWords(["list", of], answer.count), ...answer.same.map(alike)] : [],
    sections: answer.sections,
  };
}

/** Everything of gh's but the two lists. With nothing back, only what it was given is drawn. */
export function github(call: CliCall, output: string, how: Kept): View | null {
  if (call.program !== "gh") return null;
  const c = settled(call);
  const [noun = "", verb = ""] = c.words;
  if (noun === "api") return api(c, output, how);
  const said = !!output.trim();
  if (noun === "pr" || noun === "issue") {
    if (/^(?:create|comment|review)$/.test(verb)) return written(c, output, noun, verb, how);
    const path = noun === "pr" ? "pull" : "issues";
    const target = targetOf(c);
    if (verb === "merge") {
      const subject = subjectOf(target, path);
      return subject ? { subject, facts: facts(c, "body", "b", "t"), sections: said ? answerOf(output, [], how).sections : [] } : null;
    }
    if (!said) return null;
    const subject = subjectOf(target, path);
    const about = { ...(subject ? { subject } : {}), facts: facts(c, "comments") };
    if (verb === "view") {
      const view = ticket(output, how, noun, target);
      return view && { facts: about.facts, ...view };
    }
    if (noun === "pr" && verb === "checks") {
      const rows = checks(c, output, how);
      return rows && { ...about, ...ranView(rows) };
    }
    if (noun === "pr" && verb === "diff") {
      const view = diffView(output, how);
      return view && { ...about, ...view, facts: [...about.facts, ...(view.facts ?? [])] };
    }
    return null;
  }
  if (!said || (noun !== "run" && noun !== "release")) return null;
  const repo = isRepo(flagOf(c, "repo")) ? flagOf(c, "repo") : "";
  const asked = facts(c);
  const about = { ...(repo ? { subject: { text: repo, href: `https://github.com/${repo}` } } : {}), facts: asked };
  const page = (path: string, text: string): Subject | undefined => (repo ? { text: `${repo} ${text}`, href: `https://github.com/${repo}/${path}` } : undefined);
  if (noun === "run" && verb === "view" && (given(c, "log") || given(c, "log-failed"))) return { ...about, sections: [{ kind: "console", command: shellLine([call.program, ...call.argv]), output }] };
  if (noun === "run" && verb === "view") {
    const view = runView(output, how, repo);
    const id = /^\d{1,20}$/.exec(c.words[2] ?? "")?.[0];
    const subject = id ? page(`actions/runs/${id}`, id) : undefined;
    return view && { ...about, ...(subject ? { subject } : {}), ...view };
  }
  const view = noun === "run" && verb === "list" ? runList(c, output, how, repo, asked) : noun === "release" && verb === "list" ? releases(c, output, how, repo, asked) : noun === "release" && verb === "view" ? release(output, how) : null;
  return view && { ...about, ...view };
}

/** Whether a call's exit is what it found, not that it broke: gh ends `pr checks` by whether they passed, and `run view --exit-status` by how the run went. */
export const saysByExit = (call: CliCall): boolean => call.program === "gh" && ((call.words[0] === "pr" && call.words[1] === "checks") || (call.words[0] === "run" && call.words[1] === "view" && given(call, "exit-status")));
