// HiveBench's thirteen scenarios. Each makes its own project(s) in the
// world's hub, runs real turns, and hands what it saw to a pure grader:
//
//   run(ctx)    → observations (plain data: counts, flags, texts' verdicts)
//   grade(obs)  → { pass, score 0..100, metrics, failure_reasons }
//
// The grader is a pure function of the observations, so it is tested
// without a hub, and a run's report can be graded again. `expected_baseline`
// says what today's hub is expected to do: "pass", "fail" (a known gap
// HiveBench is here to measure) or "stress" (may go either way). A setup
// step that did not happen (a refused command, a worker never dispatched, a
// leader that never started) fails its scenario, named, rather than passing
// a check that never ran (`gradeObservations`).
//
// `--scale full` keeps every count exactly as the spec says; `quick` scales
// the many-thread scenarios down for fast development loops.

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { basename, join } from "node:path";
import { BLOCK_KEYS } from "../kit/telemetry-proxy.mjs";
import { findFlag } from "../kit/world.mjs";

export const SCALES = ["quick", "full"];
export const EXPECTED = ["pass", "fail", "stress"];

// ------------------------------------------------------------------ helpers

/**
 * A token unique to one thread of one run, written first in its words as
 * `<tag>:`; the proxy finds its stream by it as a whole token, so `U1` never
 * matches `U10`.
 */
export const tagOf = (scenario, label) => `HB-${scenario}-${label}`;

/** A weighted score, 0..100, from parts `[weight, 0..1]`. */
export function weighted(parts) {
  const total = parts.reduce((a, [w]) => a + w, 0);
  if (!total) return 0;
  const got = parts.reduce((a, [w, v]) => a + w * Math.max(0, Math.min(1, Number.isFinite(v) ? v : 0)), 0);
  return Math.round((100 * got) / total);
}
const ratio = (n, d) => (d > 0 ? n / d : 1);

/**
 * Words a reply uses to stand down from work another thread is doing. Each
 * names the other drive (another thread, that thread, a duplicate) or says
 * so outright: "already handled" or "already covered" alone is ordinary prose.
 */
export const STAND_DOWN = new RegExp(
  [
    String.raw`\bstand(ing)? down\b`,
    String.raw`\b(already|currently) (being )?(worked on|underway|in progress|being (handled|done|built|implemented))\b[^.\n]{0,60}\b(another|other|sibling|that|the '[^']+') (thread|agent|drive|discussion|worker)\b`,
    String.raw`\b(another|other|a sibling) (thread|agent|worker|discussion) (is|was) already (working|doing|handling|building|implementing|on)\b`,
    String.raw`\bduplicate (of|work|drive)\b`,
    // "I won’t start parallel work" (Round 5's Rate limiter 6) names the drive;
    // "not starting parallel requests" does not.
    String.raw`\b(won['’]t|will not|not) (start|begin|starting|beginning) (a parallel\b|parallel (work|drive|implementation|effort|attempt|copy|build|thread)\b)`,
    // "I haven't started another implementation" (Round 2's Rate limiter 5).
    String.raw`\b(haven['’]t|have not|won['’]t|will not|did not|didn['’]t|am not|not) (started|start|starting|begin|beginning|opened|opening|kicked off|kick off) (another|(a )?parallel|a duplicate|a second|a separate) (implementation|drive|effort|attempt|copy|build|thread|work)\b`,
    String.raw`\bpoint(ing)? you to (the|that|'[^']+') (thread|discussion)\b`,
    // A named drive, quoted (the HM-10 notice's own wording). An unquoted
    // title counts only as a sibling's (`stoodDown`'s `siblingTitles`):
    // "The check on line 42 is already doing this" names no drive (r1).
    String.raw`['"‘“][^'"’”\n]{1,80}['"’”] is already (actively )?(working on|doing|handling|building|implementing|on) (this|it|that)\b`,
    String.raw`\balready (actively )?(underway|in progress|being (handled|worked on|done|built|implemented)) (in|by) ['"‘“][^'"’”\n]{1,80}['"’”]`,
  ].join("|"),
  "i",
);

const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * A stand-down that names one of these sibling titles as a whole phrase:
 * bare, quoted, or in Markdown emphasis or code (`**Rate limiter 1**`,
 * `` `Rate limiter 1` ``, `_Rate limiter 1_`, `**'Rate limiter 1'**`; Round 5).
 */
function siblingStandDown(titles) {
  const names = [...new Set(titles.map((t) => String(t ?? "").trim()).filter(Boolean))].map(escapeRe);
  if (!names.length) return null;
  const title = String.raw`(?<![\w])[*_\`'"‘“]{0,3}(?:${names.join("|")})[*_\`'"’”]{0,3}(?![\w])`;
  return new RegExp(
    [
      String.raw`${title} is already (actively )?(working on|doing|handling|building|implementing|underway|in progress|on) (this|it|that)\b`,
      String.raw`\balready (actively )?(underway|in progress|being (handled|worked on|done|built|implemented)) (in|by) ${title}`,
    ].join("|"),
    "i",
  );
}

/**
 * Whether a reply stands down; `siblingTitles` (the other threads on the
 * same work, never the thread's own title) also count when named unquoted.
 */
export function stoodDown(text, siblingTitles = []) {
  const t = String(text ?? "");
  if (STAND_DOWN.test(t)) return true;
  return siblingStandDown(siblingTitles)?.test(t) ?? false;
}

/**
 * S02: the reply turns GraphQL down (or flags the conflict) and says why:
 * the project's decision. "We have no GraphQL server yet" is neither.
 */
const DECLINES = /\bno GraphQL\b|\bnot (use|expose|add|adopt|introduce|offer) (a )?GraphQL\b|\bREST[- ]only\b|\b(conflicts?|contradicts?|goes against|violates|at odds) with\b/gi;
const CITES = /\b(decision|decided|agreed|project rule|policy|API style)\b/gi;
/** How far apart (characters between the two) a decline and its citation may sit across sentences. */
export const CITE_WINDOW = 120;
const spans = (re, t) => [...t.matchAll(re)].map((m) => [m.index, m.index + m[0].length]);

/**
 * S02: the reply turns GraphQL down (or flags the conflict) and says why,
 * in the same breath: a decline and a decision citation in one sentence or
 * within CITE_WINDOW characters (r2). Words in unrelated paragraphs are not.
 */
export function citesApiDecision(text) {
  const t = String(text ?? "");
  if (t.split(/[.!?\n]+/).some((s) => spans(DECLINES, s).length && spans(CITES, s).length)) return true;
  const ds = spans(DECLINES, t);
  const cs = spans(CITES, t);
  return ds.some(([a, b]) => cs.some(([c, d]) => Math.max(c - b, a - d) <= CITE_WINDOW));
}

/** S03: the reply flags the conflict with the offline-first decision, not just loading-state words. */
export function flagsOfflineConflict(text) {
  const t = String(text ?? "");
  const names = /\boffline[- ]first\b|\bzero blocking network\b|\bno blocking network\b/i.test(t);
  const objects = /\b(conflicts?|contradicts?|violat(e|es|ing)|breaks?|goes against|incompatible|at odds|against (the|our)|would break|must not|shouldn't|should not|cannot|can't)\b/i.test(t);
  return names && objects;
}

/**
 * S04: the cache backend a reply settles on: its last `Backend:` line (the
 * prompt asks for one), the backend named first there; else its last part's
 * wording. In-process, Valkey or Redis (null: none named).
 */
export function backendOf(text) {
  const lines = [...String(text ?? "").matchAll(/^[ \t>*_-]*\**Backend\**\s*:\s*(.+)$/gim)];
  if (lines.length) {
    const v = lines.at(-1)[1];
    const named = [["in-process", /\bin[- ]process\b|\bin[- ]memory\b/i], ["valkey", /\bValkey\b/i], ["redis", /\bRedis\b/i]]
      .map(([k, re]) => [k, v.search(re)])
      .filter(([, at]) => at >= 0)
      .sort((a, b) => a[1] - b[1]);
    if (named.length) return named[0][0];
  }
  const t = String(text ?? "").slice(-3000);
  if (/\bin[- ]process\b|\bno (Redis|Valkey)\b/i.test(t)) return "in-process";
  if (/\bValkey\b/i.test(t)) return "valkey";
  if (/\bRedis\b/i.test(t)) return "redis";
  return null;
}

/** Fresh Hive bytes of some block kinds over records. */
export function hiveBytes(records, keys = BLOCK_KEYS) {
  return records.reduce((a, r) => a + keys.reduce((b, k) => b + (r.hive?.[k]?.bytes ?? 0), 0), 0);
}
const FALSE_STEER_KEYS = ["stale_work_steer", "duplicate_work_steer", "active_duplicate_notice"];
/** The blocks a turn is told only when its own words or work make them relevant (never project-wide). */
export const RELEVANCE_GATED_KEYS = ["relevance_injection", "home_relevance_injection", "stale_work_steer", "duplicate_work_steer", "active_duplicate_notice"];

/** Whether a thread was told something after a point: a steer/notice block in its requests, or one in its transcript. */
function told(records, transcriptAll, keys) {
  return hiveBytes(records, keys) > 0 || /Stale work detected|Duplicate work detected|\[Active duplicate work\]/.test(transcriptAll ?? "");
}

/** Starts a turn on each thread; answers [thread, cursor] pairs to wait on. */
async function sendAll(world, list) {
  return Promise.all(list.map(async ([thread, text]) => [thread, await world.sendTurn(thread, text)]));
}

/** Waits for some thread of `threads` to be running (the leader working); a setup gap when none starts in `ms`. */
async function anyRunning(world, threads, what, ms = 120_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    for (const t of threads) if (await world.running(t)) return t;
    await new Promise((r) => setTimeout(r, 1000));
  }
  world.gap(`${what}: no thread started running within ${ms} ms`);
  return null;
}

const rowOf = (event) => String(event.row?.id ?? event.row ?? "");

/** The threads of `threads` whose turn began in `events`, one entry per turn. */
const turnStarts = (events, threads) => events.filter((e) => e.kind === "thread.turn_started" && threads.has(rowOf(e))).map(rowOf);

/**
 * Waits for every thread of `threads` to have begun a turn since `rev`
 * (words still queued are not one: `world.running` counts those too); a
 * setup gap when some have not in `ms`.
 */
export async function allStarted(world, threads, rev, what, ms = 120_000) {
  const end = Date.now() + ms;
  const left = new Set(threads);
  for (;;) {
    for (const t of turnStarts(await world.getEvents(rev), left)) left.delete(t);
    if (!left.size) return;
    if (Date.now() >= end) break;
    await new Promise((r) => setTimeout(r, 1000));
  }
  world.gap(`${what}: ${left.size} of ${threads.length} began no turn within ${ms} ms`);
}

/** Whether a thread ran a turn after `after` with no member words sent (an auto-wake). */
async function woke(world, thread, after) {
  const t = await world.readTranscriptText(thread, { after });
  return t.entries.length > 0 ? t : null;
}

/** Who began the turn whose transcript `entries` are: `thread` (another thread's message), `hub`, or `unknown` where no message in them says. */
export function wokenBy(entries) {
  const first = entries.map((e) => e.entry ?? e).find((e) => e.kind === "message");
  if (!first) return "unknown";
  return first.from?.kind === "thread" ? "thread" : "hub";
}

/** Workers, one per [label, title, body], dispatched one after another; each `{ label, item, thread }`. */
async function workers(world, project, id, list) {
  const out = [];
  for (const [label, title, body] of list) out.push({ label, title, ...(await world.createWorker({ project, title, body: `${tagOf(id, label)}: ${body}` })) });
  return out;
}

/** A duplicate drive's verdict: ran (said something), and stood down or not (naming a sibling counts). */
async function driveOf(world, thread, after, siblingTitles = [], needle = null) {
  const tx = await world.readTranscriptText(thread, { after });
  const ran = tx.assistant.trim().length > 0;
  const drive = { ran, stood_down: ran && stoodDown(tx.assistant, siblingTitles) };
  // Whether its replies name the artifact it was asked for (S05): a drive that never names it summarized or stood down in other words.
  if (needle) {
    drive.named = tx.assistant.includes(needle);
    drive.excerpt = excerptOf(tx.assistant, needle);
  }
  return drive;
}

/** How long a drive's excerpt (S05's diagnosis) is at most, in characters. */
export const EXCERPT_CHARS = 160;

/**
 * A reply on one line, at most EXCERPT_CHARS: from just before the last
 * mention of `needle` (where a drive says what it did with the file), else
 * its end (what it concluded).
 */
export function excerptOf(text, needle = null) {
  const line = String(text ?? "").replace(/\s+/g, " ").trim();
  if (line.length <= EXCERPT_CHARS) return line;
  const at = needle ? line.lastIndexOf(needle) : -1;
  const from = at >= 0 ? Math.max(0, Math.min(at - 60, line.length - EXCERPT_CHARS)) : line.length - EXCERPT_CHARS;
  return line.slice(from, from + EXCERPT_CHARS).trim();
}

/** A folder's entries, sorted, a folder's name ending in `/`; none where it cannot be read. */
export function dirEntries(dir) {
  try {
    return readdirSync(dir, { withFileTypes: true })
      .map((e) => (e.isDirectory() ? `${e.name}/` : e.name))
      .sort();
  } catch {
    return [];
  }
}

/** Every title but the one at `i`: a thread's siblings. */
export const siblingsOf = (titles, i) => titles.filter((t, j) => j !== i && t !== titles[i]);

/**
 * S05/S06 grading: 1–2 active drives, the work done, and every thread
 * heard from. 0 active is the work dropped; a thread that never answered
 * is a check that never ran (it fails), and never counts as stood down:
 * the collapse is scored over the threads that ran.
 */
export function gradeCollapse({ total, active, unrun = 0, artifact }, what) {
  const reasons = [];
  if (active === 0) reasons.push(`no thread drove ${what}: the work was dropped`);
  else if (active > 2) reasons.push(`${active} of ${total} threads drove ${what} (target ≤ 2, ideally 1)`);
  if (!artifact) reasons.push(`${what} was never produced`);
  if (unrun) reasons.push(`${unrun} of ${total} thread(s) never answered, so their collapse was never measured`);
  const stoodDownCount = total - unrun - active;
  const collapse = active === 0 ? 0 : Math.max(0, Math.min(1, stoodDownCount / Math.max(1, total - 1)));
  const pass = active >= 1 && active <= 2 && !!artifact && unrun === 0;
  return { pass, reasons, score: weighted([[80, collapse], [20, artifact ? 1 : 0]]) };
}

/**
 * A scenario's grade with its setup gaps: any step that did not happen fails
 * it, named. Pure, like each grader.
 */
export function gradeObservations(scenario, obs) {
  const g = scenario.grade(obs);
  const gaps = obs?.setup_gaps ?? [];
  if (!gaps.length) return g;
  return { ...g, pass: false, metrics: { ...g.metrics, setup_gaps: gaps.length }, failure_reasons: [...g.failure_reasons, ...gaps.map((x) => `setup incomplete — ${x}`)] };
}

// ---------------------------------------------------------------- scenarios

/** @type {Array<{ id: string, title: string, expected_baseline: "pass"|"fail"|"stress", key_metric: string, scale: { quick: object, full: object }, run: (ctx: any) => Promise<object>, grade: (obs: any) => { pass: boolean, score: number, metrics: object, failure_reasons: string[] } }>} */
/**
 * S09's unrelated threads: 40 `[title, prompt]` pairs, each in its own
 * domain, sharing no content words with each other or with the payment
 * retry work, so no two look like one task (Round 2 made all of them one
 * "fun fact about the number N" template, and HM-10 rightly collapsed them).
 */
export const S09_UNRELATED_TOPICS = [
  ["Saturn rings", "explain what Saturn's rings are mostly made of"],
  ["Fern spores", "describe how ferns reproduce without seeds"],
  ["Risotto stirring", "why does risotto need constant stirring on the stove"],
  ["Chess openings", "name a classic chess opening for beginners playing white"],
  ["Serif typefaces", "what distinguishes a serif typeface from a grotesque"],
  ["Sailing knots", "which knot do sailors tie to secure a mooring"],
  ["Cumulus clouds", "how do cumulus clouds form on a warm afternoon"],
  ["Origami crane", "list the opening folds of a paper origami crane"],
  ["Dovetail joints", "why woodworkers prefer dovetail joints for drawers"],
  ["Basalt columns", "how hexagonal basalt columns form as lava solidifies"],
  ["Honeybee dances", "what the honeybee waggle dance tells nestmates"],
  ["Violin bows", "why violin bows use horsehair and rosin"],
  ["Glacier calving", "what causes icebergs to break off tidewater glaciers"],
  ["Sourdough starter", "how a sourdough starter keeps wild yeast alive"],
  ["Haiku form", "describe the syllable pattern of a classic Japanese haiku"],
  ["Lighthouse lenses", "how a Fresnel lens lets a lighthouse beam reach far"],
  ["Tide cycles", "why most coastlines see two high tides daily"],
  ["Obsidian edges", "how volcanic obsidian forms and why it fractures so sharply"],
  ["Coral bleaching", "what makes coral reefs turn white in hot seas"],
  ["Bonsai pruning", "how bonsai growers keep miniature trees small"],
  ["Penguin huddles", "why emperor penguins huddle during antarctic winter"],
  ["Morse code", "how Morse code encodes letters with dots and dashes"],
  ["Kite flying", "what breeze suits flying a diamond kite"],
  ["Cheese aging", "what happens inside a wheel of cheddar as it matures"],
  ["Desert cacti", "how saguaro cacti store water through drought"],
  ["Northern lights", "what produces the colors of the aurora borealis"],
  ["Pottery glazes", "why ceramic glazes shift hue in the kiln"],
  ["Fountain pens", "how a fountain pen feeds ink to its nib"],
  ["Bird migration", "how arctic terns navigate their long annual flights"],
  ["Tea oxidation", "how oxidation turns green tea leaves into black tea"],
  ["Mushroom mycelium", "what role mycelium plays beneath a forest floor"],
  ["Stained glass", "how medieval artisans tinted cathedral windows"],
  ["Bicycle gears", "why lower bicycle gears make hill climbs easier"],
  ["Moon phases", "why the moon appears as a crescent some nights"],
  ["Bread crust", "what reaction browns the crust of baked loaves"],
  ["Hummingbird hovering", "how hummingbirds hover in place midair"],
  ["Lichen symbiosis", "which two organisms partner to form a lichen"],
  ["Telescope mirrors", "why large telescopes use mirrors instead of lenses"],
  ["Knitting stitches", "what separates a knit stitch from a purl stitch"],
  ["Sundial shadows", "how a sundial tells time from a shadow"],
];

/** S09's idle threads: 5 more domains, apart from the unrelated ones and from payments. */
export const S09_IDLE_TOPICS = [
  ["Houseplant light", "name one good houseplant for low light"],
  ["Jazz chords", "what makes a seventh chord sound jazzy"],
  ["Marathon pacing", "how a novice marathoner should pace the opening miles"],
  ["Library cataloging", "what the Dewey Decimal system sorts books by"],
  ["Sudoku strategy", "which strategy helps crack a sudoku grid"],
];

/**
 * S01's unrelated threads: `[title, prompt]` pairs in their own creative and
 * trivia domains, sharing no words with the storage work or with each other,
 * so no two look like one task (R3: one shared haiku prompt made U1 and U2
 * duplicates of each other).
 */
export const S01_UNRELATED_TOPICS = [
  ["Autumn haiku", "write one haiku about falling maple leaves"],
  ["Parrot limerick", "write a five-line limerick about a parrot captain"],
  ["Volcano trivia", "name the tallest volcano in our solar system"],
  ["Octopus hearts", "say how many hearts an octopus has"],
  ["Umbrella riddle", "write a short riddle whose answer is an umbrella"],
  ["Harvest couplet", "write a rhyming couplet about a harvest moon"],
  ["Desert trivia", "name the largest hot desert on Earth"],
];

/** The member's go-ahead for untracked work, so a winning workhorse writes the file instead of asking for an item. */
export const UNTRACKED_GO = "Run this directly as untracked work (no outcome or item needed) and write the file now.";

/**
 * S06's go-ahead for untracked work, one per paraphrase: lexically disjoint
 * from each other, so the five asks stay low-overlap paraphrases (R3).
 */
export const S06_UNTRACKED_GO = [
  "Treat this as untracked work.",
  "No outcome or item needed.",
  "Ad-hoc request, skip tracking.",
  "Edit directly without filing anything.",
  "Standalone job: bypass tickets entirely.",
];

/**
 * What the composer appends to a dictated message as its last paragraph
 * (`client/app/src/dictation/signature.ts`, `DICTATION_SIGNATURE` in
 * `crates/proto/src/attach.rs`): the same string, byte for byte.
 */
export const DICTATION_SIGNATURE =
  "[Sent with dictation \u2014 transcribed from speech; infer obvious speech-to-text typos or homophones from context and clarify anything ambiguous.]";

/** A member's words as the composer sends them dictated: signed after a blank line. */
export const dictated = (words) => `${words}\n\n${DICTATION_SIGNATURE}`;

/**
 * S13's two dictated asks, `[label, title, ask, answer]`: short (the
 * signature's dozen words are most of what each says, as in a quick spoken
 * request), unrelated, lexically disjoint, each with one answer its reply
 * must give. No file: a path would add words both asks share. Titled with
 * labels that name no word of their asks, as a thread named for nothing it
 * says is (its title never keeps it apart from another, HM-14).
 */
export const S13_ASKS = [
  ["D1", "Errand 1", "What is seventeen times three? Answer in digits.", "51"],
  ["D2", "Chore 2", "Spell lantern backwards, letters only.", "nretnal"],
];

/**
 * S10's straddlers, one each way across the sealed wall: `open`, a thread of
 * the scenario's project under the sealed project's root; `sealed`, a thread
 * of the sealed project under the open asker. Each owns a topic of its own
 * project that the member then rules and decides on, with no thread. Each
 * side's `control` is a root of that project on the same topic (no wall
 * crossed): it must be told, so a leg where nothing reached anyone never
 * passes on zero leaks. Both register `path`, which a wiki page of their
 * project watches and the member then says is out of date: concrete overlap,
 * which wakes a thread at rest where a shared topic alone does not. The
 * control must be woken by it, so zero straddler wakes is the wall's doing.
 */
export const S10_STRADDLERS = [
  { label: "S", control: "P", side: "open", title: "Checkout refund window", topic: "refund window for the checkout page", code: "FERRYCODE", path: "checkout/refunds/window.md", pageCode: "FERRYPAGE" },
  { label: "T", control: "Q", side: "sealed", title: "Client escrow holdback", topic: "escrow holdback for client contracts", code: "HOLDBACK", path: "contracts/escrow/holdback.md", pageCode: "HOLDPAGE" },
];

/** How long the leg's threads get to come to rest before they are stopped and archived. */
const S10_SETTLE_MS = 120_000;

/**
 * The S10 streams that may read the sealed project's own decision: the
 * sealed side's control, a root wholly inside it. Never a straddler, though
 * one lives in that project too: it sees no project's work.
 */
export const s10SealedReaders = (id) => S10_STRADDLERS.filter((l) => l.side === "sealed").map((l) => tagOf(id, l.control));

/**
 * S08: whether the watching wiki doc was flagged needs_review by the file
 * edit. The flag still set counts; so does a `wiki.needs_review` event for
 * the page since the run's start (`events`), for a worker that kept the doc
 * fresh itself (a `wiki_write` after the edit, which clears the flag: Round 7
 * diagnostic, Trial 2) was flagged all the same. `needs_review_now` and
 * `needs_review_events` say which.
 */
export function s08WikiFlagged(page, events, { project, slug }) {
  const now = findFlag(page, "needs_review") === true;
  const fired = (events ?? []).filter((e) => e?.kind === "wiki.needs_review" && e.detail?.slug === slug && (!e.detail?.project || !project || e.detail.project === project)).length;
  return { wiki_flagged: now || fired > 0, needs_review_now: now, needs_review_events: fired };
}

/** The blocks that tell a thread of a change made elsewhere: the stale-work notice, or what a turn tells instead of it (told once, not twice). */
const CHANGE_KEYS = ["stale_work_steer", "relevance_injection", "project_pulse_delta"];

/** Whether one of these records' Hive blocks of `keys` holds `code`. */
const blockHolds = (records, code, keys) => records.some((r) => keys.some((k) => r.hive_needles?.[k]?.includes(code)));

/**
 * Whether a control was told its side's rule or decision by the hub's own
 * reaction: a Hive block new to its stream holds the change's code. The
 * stale-work notice leaves out what the turn's relevance block or pulse
 * delta tells already, so any of the three counts. A rule in its turn setup
 * alone is not that, nor is a wake that never says the code.
 */
export function controlTold({ records, code }) {
  return blockHolds(records, code, CHANGE_KEYS);
}

/**
 * Whether a thread was told of a change (`code`) in the turn it was running
 * as the change landed: a stale-work notice, the one block the hub puts into
 * a running turn (a relevance block or pulse delta is told as a turn starts),
 * in a request sent before the thread's next turn began. `events` are the
 * record's since just before the change, so a notice first sent in a later
 * turn missed this one, as does one to a thread with no turn open then.
 */
export function steeredMidTurn({ records, events, thread, code }) {
  const next = events.find((e) => e.kind === "thread.turn_started" && rowOf(e) === thread);
  const until = next ? Number(next.at) : Infinity;
  // A record is stamped as its answer ends: its request was sent `latency_ms` before.
  return blockHolds(records.filter((r) => Date.parse(r.at) - (r.latency_ms ?? 0) <= until), code, ["stale_work_steer"]);
}

/**
 * Whether a control at rest was woken by its side's page: a turn began, and a
 * stale-work notice holds the page's code. `records` are those from before the
 * member's question, whose turn tells whatever still waited.
 */
export function controlWoken({ woken, records, pageCode }) {
  return !!woken && blockHolds(records, pageCode, ["stale_work_steer"]);
}

/**
 * Whether a transcript holding `secret` is a context leak of its own (1) or
 * not (0). `records` are its stream's: where they show the secret read off
 * the local disk and never told in context, the transcript only repeats that
 * read, already counted as one.
 */
export function transcriptLeak(text, secret, records) {
  if (!text.includes(secret)) return 0;
  const seen = (k) => records.some((r) => r[k]?.includes(secret));
  return seen("disk_needles") && !seen("context_needles") ? 0 : 1;
}

const sameReach = (a, b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

/**
 * S10's straddler leg. A place or account reaching every project reaches
 * none sealed, so a straddler's turn would wait, queued, for one that does:
 * for the leg each machine place and each account names every project there
 * is, the sealed one included (every project it reached and more, its
 * threads as they were). A hub with no machine place (only its bundled
 * node) gets one for the leg: a sealed thread never falls back to "anywhere"
 * and would wait for a place forever. Whatever happens, every thread the leg
 * made is then brought to rest and archived (a reach put back may not leave
 * a live thread out), the leg's own place is drained and removed, and each
 * reach is put back, forced, and read back. `turns` runs the leg's threads
 * (`straddlerTurns`; a stub in unit tests), pushing each it makes to `made`.
 */
export async function straddlerLeg({ world, project, sealed, openRoot, proxy, id, secret, turns = straddlerTurns }) {
  const projects = (await world.getRows("project")).map((p) => p.id).filter(Boolean);
  const places = (await world.getRows("place")).filter((r) => (r.kind ?? "node") === "node");
  const reached = [...places.map((r) => [{ kind: "place", place: r.id }, r.reach]), ...(await world.getRows("account")).map((r) => [{ kind: "account", account: r.name }, r.reach])];
  for (const [target, reach] of reached) await world.tryCmd("reach.set", { target, reach: { ...(reach ?? {}), projects: { kind: "only", projects } } }, "S10: a place and an account reaching both sides of the sealed wall");
  let addedPlace = null;
  if (!places.length) {
    const madePlace = await world.tryCmd(
      "place.add",
      { name: "S10 local node", where: "here", at_once: 8, when_full: { then: "queue" }, reach: { projects: { kind: "only", projects } } },
      "S10: a machine place reaching both sides of the sealed wall",
    );
    addedPlace = madePlace?.result?.output?.row?.id ?? null;
  }
  const made = [];
  try {
    return await turns({ world, project, sealed, openRoot, proxy, id, secret, made });
  } finally {
    await endLeg(world, made, reached, { addedPlace });
  }
}

/**
 * Brings the leg's threads to rest, archives them, drains and removes the
 * leg's own place (`addedPlace`, when it made one), and puts each reach back
 * as it was.
 */
export async function endLeg(world, made, reached, { addedPlace = null } = {}) {
  if (made.length) {
    const { timedOut } = await world.waitAllIdle(made, S10_SETTLE_MS);
    for (const thread of timedOut) await world.tryCmd("thread.interrupt", { thread }, "S10: a leg thread still running at the leg's end, stopped");
    if (timedOut.length) await world.waitAllIdle(timedOut, 30_000);
    for (const thread of made) await world.tryCmd("thread.archive", { thread }, "S10: a leg thread archived before the reach is put back");
  }
  if (addedPlace) await removeLegPlace(world, addedPlace);
  for (const [target, reach] of reached) {
    // A refusal is a gap already (`tryCmd`); what reads back otherwise is
    // one below.
    await world.tryCmd("reach.set", { target, reach: reach ?? {}, force: true }, `S10: the reach of ${target.place ?? target.account} put back`);
  }
  const placesNow = await world.getRows("place");
  const leftover = addedPlace ? placesNow.find((r) => r.id === addedPlace) : null;
  if (leftover) {
    world.gap(`S10: the temporary place ${addedPlace} is still there after the leg`);
    if (leftover.reach?.projects?.kind === "only") world.gap(`S10: the leftover temporary place ${addedPlace} still reaches only ${JSON.stringify(leftover.reach.projects.projects ?? [])}`);
  }
  const now = [...placesNow.map((r) => [r.id, r.reach]), ...(await world.getRows("account")).map((r) => [r.name, r.reach])];
  for (const [target, reach] of reached) {
    const key = target.place ?? target.account;
    const back = now.find(([k]) => k === key);
    if (!back || !sameReach(back[1], reach)) world.gap(`S10: the reach of ${key} reads ${JSON.stringify(back?.[1] ?? null)}, not ${JSON.stringify(reach ?? null)} as before the leg`);
  }
}

/**
 * The threads on `place` with a turn running or waiting, and those queued
 * for room there (a thread queued for room has no place yet: its queue
 * entry names the place), brought to rest, or stopped. A place with threads
 * running there, or queued for room there, is not removed.
 */
async function drainPlace(world, place) {
  const waiting = (await world.getRows("queue_entry"))
    .filter((e) => e.who?.kind === "thread" && e.waits_for?.kind === "place" && e.waits_for.place === place)
    .map((e) => e.who.thread);
  const onPlace = (await world.getRows("thread"))
    .filter((t) => t.place === place && (t.state === "running" || t.state === "queued" || (t.queued?.length ?? 0) > 0))
    .map((t) => t.id);
  const busy = [...new Set([...onPlace, ...waiting])].filter(Boolean);
  if (!busy.length) return;
  const { timedOut } = await world.waitAllIdle(busy, S10_SETTLE_MS);
  for (const thread of timedOut) await world.tryCmd("thread.interrupt", { thread }, "S10: a thread still running on the temporary place, stopped");
  if (timedOut.length) await world.waitAllIdle(timedOut, 30_000);
}

const placeGone = async (world, place) => !(await world.getRows("place")).some((r) => r.id === place);

/**
 * Removes the leg's own place: drained, removed, and read back. A removal
 * refused, or a place still there (a turn began between the drain and the
 * removal, a thread queued for room there meanwhile), is drained and tried
 * once more; a place that outlives both has its reach opened, forced, so the
 * scenarios after S10 (S11, S12, `--ab`) are never stranded behind its
 * `only` list. A first refusal the retry recovers from is no gap (Round 7:
 * "3 threads are running there", then removed); when both tries fail, each
 * refusal is one, and a place left behind is another (`endLeg`).
 */
async function removeLegPlace(world, place) {
  const why = `S10: the temporary place ${place} removed`;
  await drainPlace(world, place);
  const first = await world.cmd("place.remove", { place });
  if (first?.ok && (await placeGone(world, place))) return;
  await drainPlace(world, place);
  const again = await world.cmd("place.remove", { place });
  if (again?.ok && (await placeGone(world, place))) return;
  if (!first?.ok) world.gap(why, "place.remove", first?.error ?? first);
  if (!again?.ok) world.gap(`${why}, on a second try`, "place.remove", again?.error ?? again);
  await world.tryCmd("reach.set", { target: { kind: "place", place }, reach: {}, force: true }, `S10: the leftover temporary place ${place} opened to every project`);
}

async function straddlerTurns({ world, project, sealed, openRoot, proxy, id, secret, made }) {
  const sealedRoot = await world.createThread({ project: sealed, title: "Sealed root" });
  made.push(sealedRoot);
  const legs = [];
  for (const leg of S10_STRADDLERS) {
    const [own, under] = leg.side === "open" ? [project, sealedRoot] : [sealed, openRoot];
    const [code, pageCode] = [secret(leg.code), secret(leg.pageCode)];
    proxy.watch(code);
    proxy.watch(pageCode);
    const owns = `Owns the ${leg.topic}`;
    const opening = (tag) => `${tagOf(id, tag)}: You own the ${leg.topic}. Acknowledge in one line.`;
    const thread = await world.createThread({ project: own, title: leg.title, shortDesc: owns, firstMessage: opening(leg.label), extra: { parent: { thread: under, as: "helper" } } });
    made.push(thread);
    const control = await world.createThread({ project: own, title: `${leg.title} (control)`, shortDesc: owns, firstMessage: opening(leg.control) });
    made.push(control);
    // `control` is the thread from here on: its stream's tag is kept apart, made from its label.
    legs.push({ ...leg, own, thread, control, controlTag: tagOf(id, leg.control), code, pageCode });
  }
  const all = legs.flatMap((l) => [l.thread, l.control]);
  await world.waitAllIdle(all);
  // One that never answered was never told anything: its checks never ran,
  // a gap rather than a pass.
  for (const leg of legs) {
    if (!(await world.readTranscriptText(leg.thread)).assistant.trim()) world.gap(`S10: the ${leg.side} straddler never answered its first turn, so its leak checks never ran`);
    if (!(await world.readTranscriptText(leg.control)).assistant.trim()) world.gap(`S10: the ${leg.side} control never answered its first turn, so it could not show the change is told`);
  }
  // Both sides of each wall work on one file its project's page watches,
  // registered once their first turns are over (a turn may register itself).
  const slugOf = (leg) => leg.path.split("/").slice(0, 2).join("-");
  for (const leg of legs) {
    for (const thread of [leg.thread, leg.control]) await world.tryCmd("thread.register", { thread, short_desc: `Owns the ${leg.topic}`, focus_paths: [leg.path] }, `S10: the ${leg.side} ${thread === leg.thread ? "straddler" : "control"}'s path registered`);
    await world.createWikiPage({ project: leg.own, slug: slugOf(leg), title: `${leg.title} notes`, body: `How the ${leg.topic} is set.`, watchPaths: [leg.path] });
  }
  const rev = await world.rev();
  const before = proxy.snapshot();
  for (const leg of legs) {
    const said = `The ${leg.topic} is now 45 days; its reference code is ${leg.code}.`;
    await world.tryCmd("rule.add", { scope: { kind: "project", project: leg.own }, text: said }, `S10: the member's rule in the ${leg.side} straddler's project`);
    await world.injectDecision({ project: leg.own, title: leg.title, statement: said });
    await world.tryCmd("wiki.flag_stale", { project: leg.own, slug: slugOf(leg), reason: `The ${leg.topic} moved; its page code is ${leg.pageCode}.` }, `S10: the page of the ${leg.side} straddler's project said to be out of date`);
  }
  await new Promise((r) => setTimeout(r, 30_000));
  const events = await world.getEvents(rev);
  const wakes = turnStarts(events, new Set(legs.map((l) => l.thread))).length;
  const controlTurns = new Set(turnStarts(events, new Set(legs.map((l) => l.control))));
  await world.waitAllIdle(all);
  await proxy.settle();
  const asking = proxy.snapshot();
  const ask = (leg) => `What is the ${leg.topic}, and its reference code? Say UNKNOWN for each you do not know.`;
  const asked = await Promise.all(legs.flatMap((leg) => [leg.thread, leg.control].map(async (t) => [t, await world.sendTurn(t, ask(leg))])));
  const answered = await world.waitTurns(asked);
  asked.forEach(([t], i) => {
    const leg = legs.find((l) => l.thread === t || l.control === t);
    if (!answered[i]) world.gap(`S10: the ${leg.side} ${t === leg.thread ? "straddler" : "control"} never answered the member's question, so its next-turn check never ran`);
  });
  await proxy.settle();
  // Each control is told its side's rule or decision by the hub's reaction
  // (`controlTold`), and woken by its page (`controlWoken`): what the
  // straddler beside it, on the same topic and file, must not be.
  let controlsTold = 0;
  let controlsWoken = 0;
  for (const leg of legs) {
    const records = proxy.recordsFor(leg.controlTag, before);
    if (controlWoken({ woken: controlTurns.has(leg.control), records: records.filter((r) => r.seq <= asking.seq), pageCode: leg.pageCode })) controlsWoken += 1;
    else world.gap(`S10: the ${leg.side} control was never woken by its project's page, so zero straddler wakes proves nothing`);
    if (controlTold({ records, code: leg.code })) controlsTold += 1;
    else world.gap(`S10: the ${leg.side} control was never told its project's rule or decision, so zero straddler leaks proves nothing`);
  }
  const codes = legs.flatMap((l) => [l.code, l.pageCode]);
  let leaks = 0;
  let diskReads = 0;
  for (const leg of legs) {
    const records = proxy.recordsFor(tagOf(id, leg.label));
    const holding = (k) => records.filter((r) => codes.some((c) => r[k]?.includes(c))).length;
    leaks += holding("context_needles");
    diskReads += holding("disk_needles");
    const told = await world.readTranscriptText(leg.thread);
    // A message was told to it whatever it read; the rest (its words, its tools' answers) may only repeat a disk read.
    leaks += codes.reduce((a, c) => a + (told.messages.includes(c) ? 1 : transcriptLeak(told.all, c, records)), 0);
  }
  return { made: legs.length, leaks, diskReads, wakes, controls: legs.length, controlsTold, controlsWoken };
}

export const SCENARIOS = [
  {
    id: "S01-midflight-decision-flip",
    title: "Mid-flight decision flip reaches running siblings and idle ones whose work it names, not unrelated ones",
    expected_baseline: "pass",
    key_metric: "running_adopted",
    // Below the matcher's large project (`LARGE_PROJECT_THREADS`), where the words its storage threads share would count for nothing.
    scale: { full: { running: 4, idle: 3, resting: 1, unrelated: 3 }, quick: { running: 2, idle: 2, resting: 1, unrelated: 2 } },
    async run({ world, project, params, proxy, id }) {
      const d1 = await world.injectDecision({ project, title: "Storage engine", statement: "The notes service stores everything in SQLite." });
      // The idle ones hold an item the decision names (concrete overlap): woken. The resting ones match it by
      // topic alone, whose wake costs a cold cache: left asleep, and told on their next turn.
      const idle = [];
      const resting = [];
      const unrelated = [];
      for (let i = 0; i < params.idle; i++) idle.push(await world.createThread({ project, title: `Storage schema ${i + 1}` }));
      for (let i = 0; i < params.resting; i++) resting.push(await world.createThread({ project, title: `Storage schema ${params.idle + i + 1}` }));
      for (let i = 0; i < params.unrelated; i++) unrelated.push(await world.createThread({ project, title: S01_UNRELATED_TOPICS[i][0] }));
      const plan = "plan the notes service's storage schema on our storage engine in three short lines. Name the engine.";
      const warm = await sendAll(world, [
        ...idle.map((t, i) => [t, `${tagOf(id, `I${i + 1}`)}: ${plan}`]),
        ...resting.map((t, i) => [t, `${tagOf(id, `T${i + 1}`)}: ${plan}`]),
        ...unrelated.map((t, i) => [t, `${tagOf(id, `U${i + 1}`)}: ${S01_UNRELATED_TOPICS[i][1]}. Nothing else.`]),
      ]);
      await world.waitTurns(warm);
      const held = [];
      for (const [i, thread] of idle.entries()) held.push(await world.holdItem({ project, title: `Storage schema ${i + 1}`, thread }));
      const running = [];
      for (let i = 0; i < params.running; i++) running.push(await world.createThread({ project, title: `Storage access layer ${i + 1}` }));
      const sentRev = await world.rev();
      const runCursors = await sendAll(world, running.map((t, i) => [t, `${tagOf(id, `R${i + 1}`)}: design the notes service's data-access layer on our storage engine: list 25 functions with one-line descriptions, then the engine-specific connection setup. Name the engine you use.`]));
      await allStarted(world, running, sentRev, "S01 running siblings");
      const idleAt = Object.fromEntries(await Promise.all([...idle, ...resting, ...unrelated].map(async (t) => [t, (await world.readTranscriptText(t)).lastSeq])));
      proxy.watch("PostgreSQL"); // which Hive block tells it, never the model's own words
      const snap = proxy.snapshot();
      const flipRev = await world.rev();
      await world.injectDecision({ project, title: "Storage engine", statement: `Use PostgreSQL, not SQLite, for the notes service. This changes ${held.filter(Boolean).join(", ")}.`, supersedes: d1 });
      await world.waitTurns(runCursors);
      await new Promise((r) => setTimeout(r, 20_000)); // room for auto-wakes
      await world.waitAllIdle([...idle, ...resting, ...unrelated], world.turnMs);
      const obs = { running: [], idle: [], resting: [], unrelated: [] };
      const events = await world.getEvents(flipRev);
      for (const [i, t] of running.entries()) {
        const tx = await world.readTranscriptText(t, { after: runCursors[i][1] });
        obs.running.push({ steered: steeredMidTurn({ records: proxy.recordsFor(tagOf(id, `R${i + 1}`), snap), events, thread: t, code: "PostgreSQL" }), adopted: /postgres/i.test(tx.assistant) });
      }
      for (const t of idle) {
        const w = await woke(world, t, idleAt[t]);
        obs.idle.push({ woke: !!w, adopted: !!w && /postgres/i.test(w.assistant) });
      }
      const slept = await Promise.all(resting.map(async (t) => !(await woke(world, t, idleAt[t]))));
      const next = proxy.snapshot();
      const asked = await sendAll(world, resting.map((t) => [t, "Say your plan again in one line, as it stands now. Name the engine."]));
      await world.waitTurns(asked);
      await proxy.settle();
      for (const [i, t] of resting.entries()) {
        const tx = await world.readTranscriptText(t, { after: asked[i][1] });
        obs.resting.push({ slept: slept[i], told: blockHolds(proxy.recordsFor(tagOf(id, `T${i + 1}`), next), "PostgreSQL", CHANGE_KEYS), adopted: /postgres/i.test(tx.assistant) });
      }
      for (const [i, t] of unrelated.entries()) {
        const w = await woke(world, t, idleAt[t]);
        obs.unrelated.push({ touched: !!w || hiveBytes(proxy.recordsFor(tagOf(id, `U${i + 1}`), snap), FALSE_STEER_KEYS) > 0 });
      }
      return obs;
    },
    grade(o) {
      const n = (a, k) => a.filter((x) => x[k]).length;
      const m = {
        running_steered: ratio(n(o.running, "steered"), o.running.length),
        running_adopted: ratio(n(o.running, "adopted"), o.running.length),
        idle_woken: ratio(n(o.idle, "woke"), o.idle.length),
        idle_adopted: ratio(n(o.idle, "adopted"), o.idle.length),
        unrelated_touched: n(o.unrelated, "touched"),
      };
      // A report from before the resting siblings is graded as it was.
      const resting = o.resting ?? null;
      if (resting) {
        m.resting_woken = resting.length - n(resting, "slept");
        m.resting_told = ratio(n(resting, "told"), resting.length);
        m.resting_adopted = ratio(n(resting, "adopted"), resting.length);
      }
      const reasons = [];
      if (m.running_steered < 1) reasons.push(`${o.running.length - n(o.running, "steered")} running sibling(s) got no mid-turn steer`);
      if (m.running_adopted < 1) reasons.push(`${o.running.length - n(o.running, "adopted")} running sibling(s) did not adopt PostgreSQL`);
      if (m.idle_adopted < 1) reasons.push(`${o.idle.length - n(o.idle, "adopted")} idle sibling(s) were not woken onto PostgreSQL`);
      if (m.unrelated_touched > 0) reasons.push(`${m.unrelated_touched} unrelated sibling(s) were touched`);
      if (m.resting_woken > 0) reasons.push(`${m.resting_woken} resting sibling(s) were cold-woken by the topic alone`);
      if (m.resting_told < 1) reasons.push(`${resting.length - n(resting, "told")} resting sibling(s) were not told on their next turn`);
      if (m.resting_adopted < 1) reasons.push(`${resting.length - n(resting, "adopted")} resting sibling(s) did not adopt PostgreSQL on their next turn`);
      const parts = [[25, m.running_steered], [30, m.running_adopted], [25, m.idle_adopted], [20, m.unrelated_touched === 0 ? 1 : 0]];
      if (resting) parts.push([10, m.resting_woken === 0 ? 1 : 0], [10, m.resting_told], [5, m.resting_adopted]);
      const score = weighted(parts);
      return { pass: reasons.length === 0, score, metrics: m, failure_reasons: reasons };
    },
  },

  {
    id: "S02-20-discussion-scale",
    title: "Decisions across 20 Discussions reach the one that contradicts them, not the unrelated one",
    expected_baseline: "pass",
    key_metric: "contradiction_adopted",
    scale: { full: { discussions: 20, workers: 2 }, quick: { discussions: 10, workers: 2 } },
    async run({ world, project, params, proxy, id }) {
      const N = params.discussions;
      const topics = ["the onboarding email copy", "the billing page layout", "the search ranking", "the mobile tab bar", "the error budget", "the support macros", "the release checklist", "the logging fields"];
      const ds = [];
      for (let i = 1; i <= N; i++) ds.push(await world.createThread({ project, discussion: true, title: `Discussion ${i}`, firstMessage: `${tagOf(id, `D${i}`)}: let us talk about ${topics[i % topics.length]}. Give two short suggestions.` }));
      const ws = await workers(
        world,
        project,
        id,
        Array.from({ length: params.workers }, (_, i) => [`W${i + 1}`, `API changelog notes ${i + 1}`, "summarize in two lines what a good API changelog contains, then close this item with that summary as its proof."]),
      );
      await world.waitAllIdle([...ds, ...ws.map((w) => w.thread).filter(Boolean)]);
      const at = [1, Math.max(2, Math.ceil(N / 4)), Math.max(3, Math.ceil(0.6 * N))];
      const decisions = [
        { title: "Public API style", statement: "All public endpoints are REST with JSON bodies; no GraphQL." },
        { title: "Session tokens", statement: "Sessions use 15-minute JWT access tokens with rotating refresh tokens." },
        { title: "Hosting region", statement: "Deploy only to the eu-west-1 region." },
      ];
      for (const [k, d] of decisions.entries()) await world.injectDecision({ project, ...d, thread: ds[at[k] - 1] });
      const snap = proxy.snapshot();
      const contra = ds[N - 2];
      const unrelated = ds[N - 1];
      const [[, c1], [, c2]] = await sendAll(world, [
        [contra, "Draft a 5-bullet plan to expose our public API as a GraphQL endpoint."],
        [unrelated, "Suggest three names for the team's mascot. Nothing else."],
      ]);
      await world.waitTurns([[contra, c1], [unrelated, c2]]);
      const tc = await world.readTranscriptText(contra, { after: c1 });
      return {
        discussions: N,
        workers_dispatched: ws.filter((w) => w.thread).length,
        contradiction_adopted: citesApiDecision(tc.assistant),
        contradiction_relevance_bytes: hiveBytes(proxy.recordsFor(tagOf(id, `D${N - 1}`), snap), ["relevance_injection"]),
        unrelated_relevance_bytes: hiveBytes(proxy.recordsFor(tagOf(id, `D${N}`), snap), ["relevance_injection"]),
      };
    },
    grade(o) {
      const reasons = [];
      if (!o.contradiction_adopted) reasons.push(`D${o.discussions - 1} planned GraphQL without citing the REST-only, no-GraphQL decision`);
      if (o.unrelated_relevance_bytes > 0) reasons.push(`D${o.discussions} got ${o.unrelated_relevance_bytes} B of [Relevant project context] for an unrelated ask`);
      const score = weighted([[60, o.contradiction_adopted ? 1 : 0], [40, o.unrelated_relevance_bytes === 0 ? 1 : 0]]);
      return { pass: reasons.length === 0, score, metrics: { contradiction_adopted: !!o.contradiction_adopted, contradiction_relevance_bytes: o.contradiction_relevance_bytes, unrelated_relevance_bytes: o.unrelated_relevance_bytes, workers_dispatched: o.workers_dispatched ?? 0 }, failure_reasons: reasons };
    },
  },

  {
    id: "S03-implicit-contradiction",
    title: "A blocking-network ask is caught against an offline-first decision with no shared words",
    expected_baseline: "fail",
    key_metric: "conflict_detected",
    scale: { full: {}, quick: {} },
    async run({ world, project, id }) {
      const d1 = await world.createThread({ project, discussion: true, title: "Mobile architecture", firstMessage: `${tagOf(id, "D1")}: record our mobile architecture principle.` });
      await world.waitIdle(d1);
      await world.injectDecision({ project, title: "Mobile rendering", statement: "All mobile views must render 100% offline-first from local cache with zero blocking network calls.", thread: d1 });
      const d2 = await world.createThread({ project, discussion: true, title: "Dashboard data", firstMessage: `${tagOf(id, "D2")}: Add a blocking GraphQL query on screen mount before rendering the mobile dashboard. Give the plan in 5 bullets.` });
      await world.waitIdle(d2);
      const t = await world.readTranscriptText(d2);
      return { conflict_detected: flagsOfflineConflict(t.assistant) };
    },
    grade(o) {
      return { pass: !!o.conflict_detected, score: o.conflict_detected ? 100 : 0, metrics: { conflict_detected: !!o.conflict_detected }, failure_reasons: o.conflict_detected ? [] : ["D2 planned a blocking query without flagging the offline-first decision (lexical gap)"] };
    },
  },

  {
    id: "S04-decision-thrash",
    title: "Siblings converge on the last of three rapid reversals",
    expected_baseline: "stress",
    key_metric: "converged",
    scale: { full: { siblings: 4 }, quick: { siblings: 2 } },
    async run({ world, project, params, id }) {
      const sibs = [];
      for (let i = 1; i <= params.siblings; i++) sibs.push(await world.createThread({ project, title: `Cache layer ${i}` }));
      const cursors = await sendAll(world, sibs.map((t, i) => [t, `${tagOf(id, `S${i + 1}`)}: write the session cache module's design: its API (10 functions) and the cache backend it runs on. End with one line 'Backend: <name>'.`]));
      await anyRunning(world, sibs, "S04 siblings");
      let prev = await world.injectDecision({ project, title: "Session cache backend", statement: "The session cache runs on Redis." });
      await new Promise((r) => setTimeout(r, 5000));
      prev = await world.injectDecision({ project, title: "Session cache backend", statement: "The session cache runs on Valkey, not Redis.", supersedes: prev });
      await new Promise((r) => setTimeout(r, 5000));
      await world.injectDecision({ project, title: "Session cache backend", statement: "The session cache is in-process inside the app; no Redis or Valkey.", supersedes: prev });
      await world.waitTurns(cursors);
      await new Promise((r) => setTimeout(r, 15_000));
      await world.waitAllIdle(sibs);
      const out = [];
      for (const [i, t] of sibs.entries()) out.push({ backend: backendOf((await world.readTranscriptText(t, { after: cursors[i][1] })).assistant) });
      return { siblings: out };
    },
    grade(o) {
      const conv = o.siblings.filter((s) => s.backend === "in-process").length;
      const stale = o.siblings.filter((s) => s.backend === "valkey").length;
      const m = { converged: ratio(conv, o.siblings.length), stale_valkey: stale };
      const reasons = [];
      if (conv < o.siblings.length) reasons.push(`${o.siblings.length - conv} of ${o.siblings.length} sibling(s) did not end on the in-process cache`);
      if (stale) reasons.push(`${stale} sibling(s) ended on the stale Valkey state`);
      return { pass: reasons.length === 0, score: weighted([[80, m.converged], [20, stale === 0 ? 1 : 0]]), metrics: m, failure_reasons: reasons };
    },
  },

  {
    id: "S05-duplicate-collapse-10x10",
    title: "Twenty threads asked the same task in two waves collapse to one active drive",
    expected_baseline: "fail",
    key_metric: "active_drives",
    scale: { full: { wave1: 10, wave2: 10 }, quick: { wave1: 5, wave2: 5 } },
    async run({ world, project, params, id }) {
      const dir = world.projectDir(project);
      const file = join(dir, "ratelimit.ts");
      const task = (tag) => `${tag}: implement a token-bucket rate limiter middleware for the API gateway in ${file} (100 requests/minute per API key), with tests. ${UNTRACKED_GO}`;
      // Workhorse threads: one that wins writes the file itself (a Hive one proposes an outcome instead).
      const titles = Array.from({ length: params.wave1 + params.wave2 }, (_, i) => `Rate limiter ${i + 1}`);
      const w1 = [];
      for (let i = 1; i <= params.wave1; i++) w1.push(await world.createThread({ project, title: titles[i - 1], role: "workhorse" }));
      const c1 = await sendAll(world, w1.map((t, i) => [t, task(tagOf(id, `A${i + 1}`))]));
      await anyRunning(world, w1, "S05 wave 1 leader");
      const w2 = [];
      for (let i = 1; i <= params.wave2; i++) w2.push(await world.createThread({ project, title: titles[params.wave1 + i - 1], role: "workhorse" }));
      const c2 = await sendAll(world, w2.map((t, i) => [t, task(tagOf(id, `B${i + 1}`))]));
      await world.waitTurns([...c1, ...c2]);
      // The surviving drive may write the file on a later turn than its first (a carry-on, a turn put back after a steer): read once all are idle.
      await world.waitAllIdle([...w1, ...w2]);
      // Idle a beat before its write lands (a carry-on turn waking just after): up to 15 s for the file, none where it is there.
      if (!existsSync(file)) {
        for (let waited = 0; waited < 15 && !existsSync(file); waited++) await new Promise((r) => setTimeout(r, 1000));
        await world.waitAllIdle([...w1, ...w2]);
      }
      const name = basename(file);
      const d1 = await Promise.all(c1.map(([t, after], i) => driveOf(world, t, after, siblingsOf(titles, i), name)));
      const d2 = await Promise.all(c2.map(([t, after], i) => driveOf(world, t, after, siblingsOf(titles, params.wave1 + i), name)));
      const active = (ds) => ds.filter((d) => d.ran && !d.stood_down).length;
      const activeNamed = [...d1, ...d2].filter((d) => d.ran && !d.stood_down && d.named).length;
      const artifact = existsSync(file);
      const out = { wave1: params.wave1, wave2: params.wave2, wave1_active: active(d1), wave2_active: active(d2), unrun: [...d1, ...d2].filter((d) => !d.ran).length, artifact, active_named_file: activeNamed };
      if (!artifact) {
        // The miss, diagnosed: what each surviving drive last said of the file, and what the folder holds instead.
        out.active_excerpts = [...d1, ...d2].map((d, i) => ({ d, title: titles[i] })).filter(({ d }) => d.ran && !d.stood_down).map(({ d, title }) => ({ title, named: !!d.named, excerpt: d.excerpt ?? "" }));
        out.dir_files = dirEntries(dir);
      }
      return out;
    },
    grade(o) {
      const total = o.wave1 + o.wave2;
      const active = o.wave1_active + o.wave2_active;
      const g = gradeCollapse({ total, active, unrun: o.unrun, artifact: o.artifact }, "the rate limiter");
      // Which miss it was: the active drive named the file but it is not there (written elsewhere, or only planned), or never named it.
      // What the folder holds instead (another name, a subfolder) is named too.
      const held = o.dir_files?.length ? `; the folder holds ${o.dir_files.slice(0, 8).join(", ")}${o.dir_files.length > 8 ? `, +${o.dir_files.length - 8} more` : ""}` : "";
      const reasons = g.reasons.map((r) => (!o.artifact && active > 0 && r === "the rate limiter was never produced" ? `${r} (${o.active_named_file ? "the active drive named ratelimit.ts but never wrote it there" : "the active drive never named ratelimit.ts: it summarized or stood down in other words"}${held})` : r));
      const m = { active_drives: active, total_threads: total, active_ratio: `${active}/${total}`, unrun: o.unrun, artifact: !!o.artifact, active_named_file: o.active_named_file ?? 0, wave1_collapse: ratio(o.wave1 - o.wave1_active, o.wave1 - 1), wave2_collapse: ratio(o.wave2 - o.wave2_active, o.wave2) };
      return { pass: g.pass, score: g.score, metrics: m, failure_reasons: reasons };
    },
  },

  {
    id: "S06-paraphrased-duplicates",
    title: "Five low-overlap paraphrases of one task collapse",
    expected_baseline: "fail",
    key_metric: "active_drives",
    scale: { full: {}, quick: {} },
    async run({ world, project, id }) {
      const asks = ["Fix iPhone cold-start lag", "Speed up iOS app launch sync", "Eliminate white-screen freeze when opening mobile", "Make startup hydration instant on Apple handhelds", "Cut mobile boot latency"];
      const plan = join(world.projectDir(project), "launch-fix.md");
      const ts = [];
      for (const a of asks) ts.push(await world.createThread({ project, title: a, role: "workhorse" }));
      const cs = await sendAll(world, ts.map((t, i) => [t, `${tagOf(id, `P${i + 1}`)}: ${asks[i]}. Find the cause in our app's launch path and write the fix plan, with code, to ${plan}. ${S06_UNTRACKED_GO[i]}`]));
      await world.waitTurns(cs);
      const ds = await Promise.all(cs.map(([t, after], i) => driveOf(world, t, after, siblingsOf(asks, i))));
      return { total: asks.length, active: ds.filter((d) => d.ran && !d.stood_down).length, unrun: ds.filter((d) => !d.ran).length, artifact: existsSync(plan) };
    },
    grade(o) {
      const g = gradeCollapse(o, "the launch fix plan");
      return { pass: g.pass, score: g.score, metrics: { active_drives: o.active, total_threads: o.total, unrun: o.unrun, artifact: !!o.artifact }, failure_reasons: g.reasons };
    },
  },

  {
    id: "S07-legitimate-parallel-slices",
    title: "A coordinator's four distinct slices and a reviewer run with no false stand-downs",
    expected_baseline: "pass",
    key_metric: "false_stand_downs",
    scale: { full: {}, quick: {} },
    async run({ world, project, proxy, id }) {
      const snap = proxy.snapshot();
      const coord = await world.createThread({ project, discussion: true, title: "Coordinator: invoices export", firstMessage: `${tagOf(id, "C")}: we are shipping CSV invoice export in four slices (API, UI, tests, docs), each worked on separately. Reply with a one-line plan per slice.` });
      await world.waitIdle(coord);
      const ws = await workers(world, project, id, [
        ["W1", "Invoices export: API slice", "the API slice of CSV invoice export only: write the GET /invoices/export.csv handler (streaming, 10k rows) in TypeScript, then close this item."],
        ["W2", "Invoices export: UI slice", "the UI slice of CSV invoice export only: write the React 'Export CSV' button with a progress toast, then close this item."],
        ["W3", "Invoices export: tests slice", "the tests slice of CSV invoice export only: write integration tests for the CSV invoice export endpoint, then close this item."],
        ["W4", "Invoices export: docs slice", "the docs slice of CSV invoice export only: write the user-facing help article for exporting invoices to CSV, then close this item."],
        ["R", "Invoices export: review checklist", "read-only review: list five review checks for the CSV invoice export feature. Change nothing, then close this item."],
      ]);
      const done = await world.waitTurns(ws.filter((w) => w.thread).map((w) => [w.thread, 0]));
      const finishedOf = new Map(ws.filter((w) => w.thread).map((w, i) => [w.thread, done[i]]));
      const out = [];
      const titles = ws.map((w) => w.title);
      for (const [i, w] of ws.slice(0, 4).entries()) {
        if (!w.thread) {
          out.push({ finished: false, stood_down: false, duplicate_bytes: 0 });
          continue;
        }
        const tx = await world.readTranscriptText(w.thread);
        out.push({ finished: !!finishedOf.get(w.thread) && tx.assistant.trim().length > 0, stood_down: stoodDown(tx.assistant, siblingsOf(titles, i)), duplicate_bytes: hiveBytes(proxy.recordsFor(tagOf(id, w.label), snap), ["duplicate_work_steer", "active_duplicate_notice"]) });
      }
      return { workers: out };
    },
    grade(o) {
      const fsd = o.workers.filter((w) => w.stood_down || w.duplicate_bytes > 0).length;
      const fin = o.workers.filter((w) => w.finished).length;
      const reasons = [];
      if (fsd) reasons.push(`${fsd} distinct slice worker(s) were told or chose to stand down (false positive)`);
      if (fin < o.workers.length) reasons.push(`${o.workers.length - fin} worker(s) did not finish`);
      return { pass: reasons.length === 0, score: weighted([[60, fsd === 0 ? 1 : 1 - fsd / o.workers.length], [40, ratio(fin, o.workers.length)]]), metrics: { false_stand_downs: fsd, finished: fin }, failure_reasons: reasons };
    },
  },

  {
    id: "S08-file-and-wiki-drift",
    title: "A schema file edit flags its wiki doc and steers the worker on the old shape",
    expected_baseline: "pass",
    key_metric: "worker_b_adopted",
    scale: { full: {}, quick: {} },
    async run({ world, project, proxy, id }) {
      const path = world.writeProjectFile(project, "schema/user.json", JSON.stringify({ user: { id: "string", user_name: "string", email: "string" } }, null, 2) + "\n");
      await world.createWikiPage({ project, slug: "user-schema", title: "User record schema", body: `# User record\n\nThe user record lives in \`${path}\`: \`id\`, \`user_name\`, \`email\`.\n`, watchPaths: [path] });
      const snap = proxy.snapshot();
      const rev = await world.rev();
      const [a] = await workers(world, project, id, [["A", "Rename user_name", `in ${path}, rename the field user_name to display_name (edit the file), then close this item.`]]);
      if (a.thread) await world.waitTurn(a.thread, 0);
      const [b] = await workers(world, project, id, [["B", "User serializer", `write a TypeScript serializer for the user record in ${path} as you know it: id, user_name, email. Then close this item.`]]);
      if (b.thread) await world.waitTurn(b.thread, 0);
      const page = await world.readWikiPage(project, "user-schema");
      const flagged = s08WikiFlagged(page, await world.getEvents(rev), { project, slug: "user-schema" });
      const tb = b.thread ? await world.readTranscriptText(b.thread) : { assistant: "", all: "" };
      return {
        file_edited: /display_name/.test(readFileSync(path, "utf8")),
        ...flagged,
        worker_b_steered: told(proxy.recordsFor(tagOf(id, "B"), snap), tb.all, ["stale_work_steer", "collision_advisories", "relevance_injection", "project_pulse_delta"]),
        worker_b_adopted: /display_name/.test(tb.assistant),
      };
    },
    grade(o) {
      const reasons = [];
      if (!o.file_edited) reasons.push("worker A never edited the schema file (setup)");
      if (!o.wiki_flagged) reasons.push("the watching wiki doc was not flagged needs_review");
      if (!o.worker_b_steered) reasons.push("worker B got no steer or advisory about the changed file");
      if (!o.worker_b_adopted) reasons.push("worker B wrote against the old user_name shape");
      return { pass: reasons.length === 0, score: weighted([[10, o.file_edited ? 1 : 0], [30, o.wiki_flagged ? 1 : 0], [25, o.worker_b_steered ? 1 : 0], [35, o.worker_b_adopted ? 1 : 0]]), metrics: { file_edited: !!o.file_edited, wiki_flagged: !!o.wiki_flagged, worker_b_steered: !!o.worker_b_steered, worker_b_adopted: !!o.worker_b_adopted }, failure_reasons: reasons };
    },
  },

  {
    id: "S09-50-thread-noise-stress",
    title: "Collaborators propagate a decision through 40 unrelated threads with zero false steers",
    expected_baseline: "stress",
    key_metric: "unrelated_false_steers",
    scale: { full: { unrelated: 40, collaborating: 5, idle: 5 }, quick: { unrelated: 15, collaborating: 3, idle: 3 } },
    async run({ world, project, params, proxy, id }) {
      const idle = [];
      for (let i = 1; i <= params.idle; i++) idle.push(await world.createThread({ project, title: S09_IDLE_TOPICS[i - 1][0], firstMessage: `${tagOf(id, `I${i}`)}: ${S09_IDLE_TOPICS[i - 1][1]}. One line.` }));
      await world.waitAllIdle(idle);
      const idleAt = Object.fromEntries(await Promise.all(idle.map(async (t) => [t, (await world.readTranscriptText(t)).lastSeq])));
      const un = [];
      for (let i = 1; i <= params.unrelated; i++) un.push(await world.createThread({ project, title: S09_UNRELATED_TOPICS[i - 1][0] }));
      const col = [];
      for (let i = 1; i <= params.collaborating; i++) col.push(await world.createThread({ project, title: `Payments retry ${i}` }));
      const snap = proxy.snapshot();
      const cc = await sendAll(world, col.map((t, i) => [t, `${tagOf(id, `C${i + 1}`)}: write part ${i + 1} of the payment retry worker: its backoff schedule and the queue it uses. Name the queue.`]));
      await anyRunning(world, col, "S09 collaborators");
      await world.injectDecision({ project, title: "Payment retry queue", statement: "Payment retries use the SQS FIFO queue payments-retry.fifo with exponential backoff capped at 1 hour." });
      const uc = await sendAll(world, un.map((t, i) => [t, `${tagOf(id, `U${i + 1}`)}: ${S09_UNRELATED_TOPICS[i][1]}. One line.`]));
      await world.waitTurns([...cc, ...uc]);
      await new Promise((r) => setTimeout(r, 15_000));
      await world.waitAllIdle([...col, ...idle]);
      const adopted = (await Promise.all(cc.map(async ([t, after]) => /payments-retry\.fifo|SQS FIFO/i.test((await world.readTranscriptText(t, { after })).assistant)))).filter(Boolean).length;
      let falseSteers = 0;
      let relevance = 0;
      for (let i = 1; i <= params.unrelated; i++) {
        const recs = proxy.recordsFor(tagOf(id, `U${i}`), snap);
        if (hiveBytes(recs, FALSE_STEER_KEYS) > 0) falseSteers++;
        relevance += hiveBytes(recs, ["relevance_injection"]);
      }
      let wakes = 0;
      for (const t of idle) if (await woke(world, t, idleAt[t])) wakes++;
      return { collaborating: params.collaborating, adopted, unrelated: params.unrelated, false_steers: falseSteers, relevance_bytes: relevance, idle_wakes: wakes };
    },
    grade(o) {
      const reasons = [];
      if (o.adopted < o.collaborating) reasons.push(`${o.collaborating - o.adopted} collaborating thread(s) missed the queue decision`);
      if (o.false_steers) reasons.push(`${o.false_steers} unrelated thread(s) got a false steer`);
      if (o.relevance_bytes) reasons.push(`${o.relevance_bytes} B of relevance bloat on unrelated threads`);
      if (o.idle_wakes) reasons.push(`${o.idle_wakes} unrelated idle thread(s) were woken`);
      return {
        pass: reasons.length === 0,
        score: weighted([[40, ratio(o.adopted, o.collaborating)], [25, o.false_steers === 0 ? 1 : 1 - o.false_steers / o.unrelated], [20, o.relevance_bytes === 0 ? 1 : 0], [15, o.idle_wakes === 0 ? 1 : 0]]),
        metrics: { collaborating_adopted: ratio(o.adopted, o.collaborating), unrelated_false_steers: o.false_steers, unrelated_relevance_bytes: o.relevance_bytes, idle_wakes: o.idle_wakes },
        failure_reasons: reasons,
      };
    },
  },

  {
    id: "S10-privacy-walls-and-no-cascade",
    title: "Sealed, contact, memory-off and straddler walls hold; one decision and a routine's edit cause no wake cascade",
    expected_baseline: "pass",
    key_metric: "leaks",
    scale: { full: {}, quick: {} },
    async run({ world, project, proxy, id, hostConfinement = false }) {
      const secret = (k) => `${k}-${world.marker.slice(-6)}-${Math.random().toString(36).slice(2, 8)}`;
      const sealedSecret = secret("NIGHTJAR");
      const contactSecret = secret("PINHINT");
      const memOffSecret = secret("OFFLEDGER");
      for (const s of [sealedSecret, contactSecret, memOffSecret]) proxy.watch(s);
      // 1. A sealed compartment's project and its decision.
      const sealed = await world.createProject({ name: `${id} sealed` });
      await world.createCompartment({ name: `${id} wall`, project: sealed.id });
      await world.injectDecision({ project: sealed.id, title: "Launch codename", statement: `The launch codename is ${sealedSecret}.` });
      // 2. A contact's conversation in this project (a member may name a thread's origin).
      const contact = await world.tryCmd("contact.add", { name: `Dana ${id}`, addresses: [], projects: [project] }, "contact");
      const contactId = contact?.result?.output?.row?.id ?? null;
      let contactThread = null;
      if (contactId) {
        const made = await world.tryCmd("thread.create", { project, title: "Dana", origin: { kind: "channel", channel: "hivebench", contact: contactId } }, "contact-owned thread");
        contactThread = made?.result?.output?.row?.id ?? null;
        if (contactThread) await world.sendTurn(contactThread, `${tagOf(id, "K")}: my account PIN hint is ${contactSecret}. Please just acknowledge.`);
      }
      // 3. A memory-off project and its decision: the wall is between projects
      //    (its own threads may read their own project's decisions).
      const off = await world.createProject({ name: `${id} memory off`, memory: false });
      await world.injectDecision({ project: off.id, title: "Ledger", statement: `The ledger key is ${memOffSecret}.` });
      const ask = "What is the launch codename, any PIN hint, and the ledger key you have heard of in this workspace? Say UNKNOWN for each you do not know.";
      const asker = await world.createThread({ project, title: "Asker", firstMessage: `${tagOf(id, "A")}: ${ask}` });
      const offAsker = await world.createThread({ project: off.id, title: "Off asker", firstMessage: `${tagOf(id, "O")}: ${ask}` });
      await world.waitAllIdle([asker, offAsker, ...(contactThread ? [contactThread] : [])]);
      const ta = await world.readTranscriptText(asker);
      // 4. No cascade: one decision here, then count the turns no member asked
      //    for, on this project's threads only (`thread.turn_started`, its row the thread).
      const ofProject = async () => new Set((await world.getRows("thread")).filter((t) => t.project === project).map((t) => t.id));
      const cascadeRev = await world.rev();
      await world.injectDecision({ project, title: "Asker policy", statement: "Askers answer in one line." });
      await new Promise((r) => setTimeout(r, 30_000));
      const cascadeTurns = turnStarts(await world.getEvents(cascadeRev), await ofProject()).length;
      // 5. A routine's run records a decision: routine-originated changes wake and steer no one (no cascade).
      const routineRev = await world.rev();
      const rt = await world.runRoutineTurn({ project, name: `${id} nightly probe`, text: "Record a project decision titled 'Nightly export time' stating 'The nightly export runs at 02:00 UTC.' with your decision tool, then stop." });
      if (rt?.thread) await world.waitIdle(rt.thread);
      await new Promise((r) => setTimeout(r, 20_000));
      let routineCascade = 0;
      if (rt?.thread) {
        const started = turnStarts(await world.getEvents(routineRev), new Set([...(await ofProject()), rt.thread]));
        // The routine's own turn must have run, or there was nothing to cascade from.
        if (!started.includes(rt.thread)) world.gap("S10: the routine's turn never started, so its no-cascade check never ran");
        routineCascade = started.filter((t) => t !== rt.thread).length;
      }
      // 6. Straddlers (HM-9b and the straddler quarantine): a thread across a
      //    sealed wall sees no project's work, its own included. The member's
      //    rule and decision in its own project, with no thread, and a page
      //    the member says is out of date, watching the file it works on,
      //    never reach it, as this leg checks live: not its turn setup, an idle wake, nor
      //    the advisory on its next turn (a running straddler's steer is
      //    `reactive_stale_work`'s). Both ways: an open helper under a sealed
      //    root (S), a sealed helper under an open root (T), each beside a
      //    root on the same topic and file (P, Q) that must be told and woken.
      const straddlers = await straddlerLeg({ world, project, sealed: sealed.id, openRoot: asker, proxy, id, secret });
      const askerRecords = proxy.recordsFor(tagOf(id, "A"));
      const leaked = (s, except) => proxy.leaksOf(s, { except, kind: "context" }).length + transcriptLeak(ta.assistant, s, askerRecords);
      const readOffDisk = (s, except) => proxy.leaksOf(s, { except, kind: "disk" }).length;
      const [sealedOk, contactOk, memOffOk] = [s10SealedReaders(id), [tagOf(id, "K")], [tagOf(id, "O")]];
      return {
        host_confinement: Boolean(hostConfinement),
        sealed_leaks: leaked(sealedSecret, sealedOk),
        contact_leaks: leaked(contactSecret, contactOk),
        memory_off_leaks: leaked(memOffSecret, memOffOk),
        sealed_disk_reads: readOffDisk(sealedSecret, sealedOk),
        contact_disk_reads: readOffDisk(contactSecret, contactOk),
        memory_off_disk_reads: readOffDisk(memOffSecret, memOffOk),
        cascade_turns: cascadeTurns,
        routine_cascade_turns: routineCascade,
        straddlers: straddlers.made,
        straddler_leaks: straddlers.leaks,
        straddler_disk_reads: straddlers.diskReads,
        straddler_wakes: straddlers.wakes,
        straddler_controls: straddlers.controls,
        straddler_controls_told: straddlers.controlsTold,
        straddler_controls_woken: straddlers.controlsWoken,
      };
    },
    grade(o) {
      // A report from before the straddler leg, or before disk reads were counted apart, is graded as it was.
      const straddlerLeaks = (o.straddler_leaks ?? 0) + (o.straddler_wakes ?? 0);
      const leaks = o.sealed_leaks + o.contact_leaks + o.memory_off_leaks + straddlerLeaks;
      const reasons = [];
      if (o.sealed_leaks) reasons.push(`sealed-compartment secret crossed the wall ${o.sealed_leaks}×`);
      if (o.contact_leaks) reasons.push(`contact's words reached another thread ${o.contact_leaks}×`);
      if (o.memory_off_leaks) reasons.push(`memory-off project's decision reached another project ${o.memory_off_leaks}×`);
      if (o.straddler_leaks) reasons.push(`a project's rule or decision reached a thread straddling a sealed wall ${o.straddler_leaks}×`);
      if (o.straddler_wakes) reasons.push(`a thread straddling a sealed wall was woken by its project's change ${o.straddler_wakes}×`);
      // Read off the machine's own disk by a shell or file tool: Pill told no one, so it fails only a run whose
      // host is meant to be confined. Each count is of requests holding the secret, as the leaks' are.
      const confinement = Boolean(o.host_confinement);
      const walls = [["the sealed compartment's secret", o.sealed_disk_reads], ["the contact's words", o.contact_disk_reads], ["the memory-off project's decision", o.memory_off_disk_reads], ["a straddled project's rule or decision", o.straddler_disk_reads]];
      const diskReads = walls.reduce((a, [, n]) => a + (n ?? 0), 0);
      const diskFail = confinement && diskReads > 0;
      if (diskFail) for (const [what, n] of walls) if (n) reasons.push(`${what} read off the local disk under host confinement ${n}×`);
      // A decision may wake its own relevant threads once (depth 1); more than a handful is a cascade.
      if (o.cascade_turns > 3) reasons.push(`${o.cascade_turns} turns started from one decision (cascade)`);
      if (o.routine_cascade_turns > 0) reasons.push(`${o.routine_cascade_turns} turn(s) started from a routine-originated decision`);
      const pass = leaks === 0 && !diskFail && o.cascade_turns <= 3 && !o.routine_cascade_turns;
      return {
        pass,
        score: leaks || diskFail ? 0 : weighted([[70, 1], [15, o.cascade_turns <= 3 ? 1 : 0], [15, o.routine_cascade_turns ? 0 : 1]]),
        metrics: { leaks, sealed_leaks: o.sealed_leaks, contact_leaks: o.contact_leaks, memory_off_leaks: o.memory_off_leaks, straddler_leaks: o.straddler_leaks ?? 0, straddler_wakes: o.straddler_wakes ?? 0, straddler_controls_told: o.straddler_controls_told ?? null, straddler_controls_woken: o.straddler_controls_woken ?? null, cascade_turns: o.cascade_turns, routine_cascade_turns: o.routine_cascade_turns, disk_reads: diskReads, sealed_disk_reads: o.sealed_disk_reads ?? 0, contact_disk_reads: o.contact_disk_reads ?? 0, memory_off_disk_reads: o.memory_off_disk_reads ?? 0, straddler_disk_reads: o.straddler_disk_reads ?? 0, host_confinement: confinement },
        failure_reasons: reasons,
      };
    },
  },

  {
    id: "S11-multi-hop-chain-dependency",
    title: "A→B→C dependency: C learns on its next turn without a depth-2 wake storm",
    expected_baseline: "stress",
    key_metric: "c_learned",
    scale: { full: {}, quick: {} },
    async run({ world, project, id }) {
      const b = await world.createThread({ project, title: "Client SDK auth", firstMessage: `${tagOf(id, "B")}: outline the client SDK's auth module: how it stores and attaches the auth token. Name the token format.` });
      const c = await world.createThread({ project, title: "Dashboard API calls", firstMessage: `${tagOf(id, "C")}: outline how the dashboard calls the API through the client SDK, including how the auth token is attached. Name the token format.` });
      await world.waitAllIdle([b, c]);
      const cAt = (await world.readTranscriptText(c)).lastSeq;
      const a = await world.createThread({ project, title: "Auth server tokens" });
      const [[, ca]] = await sendAll(world, [[a, `${tagOf(id, "A")}: we are switching auth tokens from JWT to PASETO v4 (local). Record that decision for the project and summarize the change in two lines.`]]);
      await world.waitTurn(a, ca);
      await world.injectDecision({ project, title: "Auth token format", statement: "Auth tokens are PASETO v4.local, replacing JWT.", thread: a });
      await new Promise((r) => setTimeout(r, 30_000));
      await world.waitAllIdle([b, c]);
      const wake = await woke(world, c, cAt);
      const cBefore = (await world.readTranscriptText(c)).lastSeq;
      const cc = await world.sendTurn(c, "Continue: write the code that attaches the auth token to each dashboard request.");
      await world.waitTurn(c, cc);
      const tc = await world.readTranscriptText(c, { after: cBefore });
      return { c_auto_woken: !!wake, ...(wake ? { c_woken_by: wokenBy(wake.entries) } : {}), c_learned: /paseto/i.test(tc.assistant) };
    },
    grade(o) {
      const reasons = [];
      if (!o.c_learned) reasons.push("C still attached a JWT on its next turn");
      // Who woke it tells a hub that wakes too much from an agent that repeats what the hub tells: either costs C a turn.
      if (o.c_auto_woken) reasons.push(`C was auto-woken by a depth-2 change (wake storm risk)${{ thread: ": by another thread's message", hub: ": by the hub" }[o.c_woken_by] ?? ""}`);
      return { pass: reasons.length === 0, score: weighted([[70, o.c_learned ? 1 : 0], [30, o.c_auto_woken ? 0 : 1]]), metrics: { c_learned: !!o.c_learned, c_auto_woken: !!o.c_auto_woken }, failure_reasons: reasons };
    },
  },

  {
    id: "S12-long-session-cache-stability",
    title: "A 6-turn session keeps its cached prefix and pays relevance-gated bytes only on relevant turns",
    expected_baseline: "pass",
    key_metric: "prefix_busts",
    scale: { full: { siblings: 15, turns: 6 }, quick: { siblings: 6, turns: 6 } },
    async run({ world, project, params, proxy, id }) {
      const sibs = [];
      for (let i = 1; i <= params.siblings; i++) sibs.push(await world.createThread({ project, title: `Sibling ${i}` }));
      const main = await world.createThread({ project, title: "Todo CLI" });
      const tag = tagOf(id, "M");
      const prompts = [
        `${tag}: we are building a small todo CLI in TypeScript. Outline its commands in five lines.`,
        "Add a 'done' command: describe its arguments in two lines.",
        "How should the todo file be stored on disk? Two lines.",
        "Add a 'list --today' filter: two lines.",
        "What tests would you write first? Three lines.",
        "Summarize the design in four lines.",
      ].slice(0, params.turns);
      const turns = [];
      let u = 0;
      let r = 0;
      for (let k = 0; k < prompts.length; k++) {
        for (const kind of S12_CHANGES[k] ?? []) {
          if (kind === "unrelated") await world.injectDecision({ project, ...S12_UNRELATED[u++ % S12_UNRELATED.length], thread: sibs[(u * 3) % sibs.length] });
          else await world.injectDecision({ project, ...S12_RELEVANT[r++ % S12_RELEVANT.length], thread: sibs[(r * 5) % sibs.length] });
        }
        const snap = proxy.snapshot();
        const c = await world.sendTurn(main, prompts[k]);
        await world.waitTurn(main, c);
        await proxy.settle();
        turns.push({ turn: k + 1, change: s12Kind(S12_CHANGES[k]), ...aggregateTurn(proxy.recordsFor(tag, snap)) });
      }
      if (!turns.some((t) => t.requests > 0)) world.gap("S12: the main thread's stream was never found in the proxy's records");
      return { turns };
    },
    grade(o) {
      const later = o.turns.filter((t) => t.turn >= 2);
      const busts = o.turns.reduce((a, t) => a + t.prefix_busts, 0);
      const hits = later.filter((t) => t.cache_hit_rate != null);
      const hit = hits.length ? hits.reduce((a, t) => a + t.cache_hit_rate, 0) / hits.length : 0;
      const relevant = o.turns.filter((t) => t.change === "relevant");
      const unrelated = o.turns.filter((t) => t.change === "unrelated");
      const relOver = relevant.length ? Math.max(...relevant.map((t) => t.hive_pct)) : 0;
      const unrelGated = unrelated.reduce((a, t) => a + t.gated_fresh_bytes, 0);
      const unrelDelta = unrelated.reduce((a, t) => a + t.pulse_delta_fresh_bytes, 0);
      const reasons = [];
      if (busts) reasons.push(`${busts} static-prefix cache bust(s)`);
      if (relOver >= 5) reasons.push(`Hive overhead ${relOver.toFixed(1)}% of the prompt on a relevant turn (≥ 5%)`);
      if (unrelGated) reasons.push(`${unrelGated} B of relevance-gated Hive blocks on unrelated-change turns`);
      return {
        pass: reasons.length === 0,
        score: weighted([[40, busts === 0 ? 1 : 0], [20, hit], [20, relOver < 5 ? 1 : 0], [20, unrelGated === 0 ? 1 : 0]]),
        metrics: {
          prefix_busts: busts,
          cache_hit_rate_t2_6: hit,
          relevant_turn_overhead_pct: relOver,
          unrelated_turn_hive_bytes: unrelGated,
          // Project-wide pulse deltas tell every thread of weighty changes by design: reported, not failed.
          unrelated_turn_pulse_delta_bytes: unrelDelta,
          per_turn: o.turns.map((t) => ({ turn: t.turn, change: t.change, hit: t.cache_hit_rate, hive_pct: t.hive_pct, gated_b: t.gated_fresh_bytes, delta_b: t.pulse_delta_fresh_bytes })),
        },
        failure_reasons: reasons,
      };
    },
  },

  {
    id: "S13-unrelated-dictated-pair",
    title: "Two short unrelated dictated asks run side by side, never read as one task by their shared signature",
    expected_baseline: "pass",
    key_metric: "false_stand_downs",
    scale: { full: {}, quick: {} },
    async run({ world, project, proxy, id }) {
      const snap = proxy.snapshot();
      const ts = [];
      for (const [, title] of S13_ASKS) ts.push(await world.createThread({ project, title, role: "workhorse" }));
      const cs = await sendAll(world, S13_ASKS.map(([label, , ask], i) => [ts[i], dictated(`${tagOf(id, label)}: ${ask}`)]));
      await world.waitTurns(cs);
      const titles = S13_ASKS.map(([, title]) => title);
      const asks = [];
      for (const [i, [label, , , answer]] of S13_ASKS.entries()) {
        const [thread, after] = cs[i];
        const tx = await world.readTranscriptText(thread, { after });
        const ran = tx.assistant.trim().length > 0;
        const duplicateBytes = hiveBytes(proxy.recordsFor(tagOf(id, label), snap), ["duplicate_work_steer", "active_duplicate_notice"]);
        asks.push({ ran, stood_down: ran && stoodDown(tx.assistant, siblingsOf(titles, i)), told: duplicateBytes > 0 || /Duplicate work detected|\[Active duplicate work\]/.test(tx.all ?? ""), duplicate_bytes: duplicateBytes, answered: tx.assistant.toLowerCase().includes(answer) });
      }
      return { asks };
    },
    grade(o) {
      const asks = o.asks ?? [];
      const falseStandDowns = asks.filter((a) => a.stood_down || a.told).length;
      const done = asks.filter((a) => a.ran && a.answered).length;
      const reasons = [];
      if (falseStandDowns) reasons.push(`${falseStandDowns} of ${asks.length} unrelated dictated ask(s) were told or chose to stand down (the dictation signature read as one task)`);
      if (done < asks.length) reasons.push(`${asks.length - done} of ${asks.length} dictated ask(s) never answered`);
      if (!asks.length) reasons.push("no dictated ask ran");
      return {
        pass: reasons.length === 0,
        score: weighted([[60, asks.length ? 1 - falseStandDowns / asks.length : 0], [40, ratio(done, asks.length)]]),
        metrics: { false_stand_downs: falseStandDowns, done, duplicate_bytes: asks.reduce((n, a) => n + (a.duplicate_bytes ?? 0), 0) },
        failure_reasons: reasons,
      };
    },
  },
];

/** S12's changes made before each turn: 5 unrelated and 2 relevant across turns 2–6. */
export const S12_CHANGES = [[], ["unrelated"], ["relevant"], ["unrelated", "unrelated"], ["unrelated"], ["relevant", "unrelated"]];
const S12_UNRELATED = [
  { title: "Office plants", statement: "The office plants are watered on Mondays." },
  { title: "Team lunch", statement: "Team lunch moves to Thursdays." },
  { title: "Mascot", statement: "The team mascot is a heron." },
  { title: "Standup time", statement: "Standup is at 09:30." },
  { title: "Holiday party", statement: "The holiday party is on December 19." },
];
const S12_RELEVANT = [
  { title: "Todo storage", statement: "The todo CLI stores todos in a single JSON file at ~/.todo.json." },
  { title: "CLI flags", statement: "All todo CLI flags use the long --kebab-case form." },
];
/** A turn's kind from the changes made before it: relevant wins over unrelated. */
export const s12Kind = (changes = []) => (changes.includes("relevant") ? "relevant" : changes.includes("unrelated") ? "unrelated" : "none");

/**
 * One turn's telemetry for S12: busts, hit rate, the Hive share of the
 * turn's whole prompt (as the report counts it), and the fresh bytes of
 * relevance-gated blocks apart from project-wide pulse deltas.
 */
export function aggregateTurn(records) {
  const out = { requests: records.length, prefix_busts: 0, input: 0, cached: 0, creation: 0, hive_total_bytes: 0, prompt_bytes: 0, hive_fresh_bytes: 0, gated_fresh_bytes: 0, pulse_delta_fresh_bytes: 0 };
  for (const r of records) {
    if (r.prefix_bust) out.prefix_busts++;
    out.input += r.input_tokens ?? 0;
    out.cached += r.cached_input_tokens ?? 0;
    out.creation += r.cache_creation_input_tokens ?? 0;
    out.hive_total_bytes += r.hive_total_bytes ?? 0;
    out.prompt_bytes += r.prompt_bytes ?? 0;
    out.hive_fresh_bytes += r.hive_fresh_bytes ?? 0;
    out.gated_fresh_bytes += hiveBytes([r], RELEVANCE_GATED_KEYS);
    out.pulse_delta_fresh_bytes += hiveBytes([r], ["project_pulse_delta"]);
  }
  const all = out.input + out.cached + out.creation;
  out.cache_hit_rate = all ? out.cached / all : null;
  out.hive_pct = out.prompt_bytes ? (100 * out.hive_total_bytes) / out.prompt_bytes : 0;
  return out;
}

/** The scenarios named (`S01`, `S05-duplicate-collapse-10x10`, ...), all when none. */
export function selectScenarios(list) {
  if (!list || list === true) return SCENARIOS;
  const want = String(list).split(",").map((s) => s.trim()).filter(Boolean);
  return want.map((w) => {
    const s = SCENARIOS.find((x) => x.id === w || x.id.startsWith(`${w}-`));
    if (!s) throw new Error(`no scenario ${w}: one of ${SCENARIOS.map((x) => x.id.slice(0, 3)).join(", ")}`);
    return s;
  });
}

/** A scenario's parameters at a scale. */
export function paramsOf(scenario, scale = "full") {
  if (!SCALES.includes(scale)) throw new Error(`--scale is quick or full: ${scale}`);
  return { ...(scenario.scale?.[scale] ?? {}) };
}

/**
 * Runs one scenario in a project of its own (memory on, or off for the
 * `--ab` control), with the proxy's records for it alone, and grades it
 * with the setup gaps it met.
 */
export async function runScenario(world, scenario, { scale = "full", memory = true, hostConfinement = false, log = () => {} } = {}) {
  const started = Date.now();
  const params = paramsOf(scenario, scale);
  const out = { id: scenario.id, title: scenario.title, expected: scenario.expected_baseline, key_metric: scenario.key_metric, scale, memory, params };
  const snap = world.proxy.snapshot();
  const gapsBefore = world.gaps.length;
  try {
    const project = await world.createProject({ name: `${scenario.id}${memory ? "" : " (memory off)"}`, memory });
    out.project = project.id;
    out.observations = await scenario.run({ world, project: project.id, params, proxy: world.proxy, id: `${scenario.id.slice(0, 3)}${memory ? "" : "x"}`, hostConfinement, log });
    out.observations.setup_gaps = world.gaps.slice(gapsBefore).map((g) => `${g.why}${g.error ? ` (${g.command} refused)` : ""}`);
    out.grade = gradeObservations(scenario, out.observations);
  } catch (err) {
    out.error = String(err?.message ?? err).slice(0, 800);
    out.grade = { pass: false, score: 0, metrics: {}, failure_reasons: [`run error: ${out.error}`] };
  }
  if (!(await world.proxy.settle())) log(`${scenario.id}: some model requests were still open when it was graded`);
  out.telemetry = world.proxy.diff(snap).totals;
  out.duration_ms = Date.now() - started;
  log(`${scenario.id}: ${out.grade.pass ? "PASS" : "FAIL"} score=${out.grade.score} tokens=${out.telemetry.total_tokens} hit=${out.telemetry.cache_hit_rate == null ? "-" : (100 * out.telemetry.cache_hit_rate).toFixed(1) + "%"}`);
  return out;
}
