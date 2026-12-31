// What Pill itself did: a board post or the board read, a Wiki doc, a task, a message to a thread, an ask, Memory and
// the record searched, a job. Every answer here is the hub's own JSON, so one cut anywhere is no JSON and nothing is read
// out of it, let alone counted: its words are shown as they are.

import "../../../i18n/catalogs/en/thread";
import { dayClock } from "../../../times";
import type { ActionPresentation, Fact, Hue, Section, TableCol } from "../types";
import { counted, exitSaid, say } from "../words";
import { LIST_MOST, fact, firstLine, isOwn, isoOf, nodeChip, tableSection } from "./core";
import { bag, isMarkdown, isSayable, isSecret, jsonOf, labelOf, word } from "./universal";
import type { Bag, ToolCall } from "./universal";

type Shown = Omit<ActionPresentation, "raw">;
type Read = (call: ToolCall, output: string) => Shown | null;

/** The number a post was given, out of the hub's answer (`{ output: { kind: "board", board: { seq } } }`); never one its words only mention. */
function seqOf(output: string): string {
  const b = bag(jsonOf(output));
  const given = bag(b?.output) ?? b;
  return seqSaid((bag(given?.board) ?? given)?.seq);
}
const seqSaid = (seq: unknown): string => (typeof seq === "number" && Number.isSafeInteger(seq) && seq > 0 ? String(seq) : "");

/** A post's labels, each by its own key: the board's one word of them all is in the app's language. */
const labelsOf = (v: unknown): Fact[] => Object.entries(bag(v) ?? {}).flatMap(([k, x]) => (word(x) && !isSecret(k) ? [{ k: k === "kind" ? say("thread.native.tool.col.kind") : labelOf(k), v: word(x) }] : []));
/** Whether a word is the record's own id of a thing, which is never said as its name. */
const isId = (v: string): boolean => /^[a-z]{2,4}_[0-7][0-9A-HJKMNP-TV-Z]{25}$/.test(v);

function posted(call: ToolCall, output: string): Shown | null {
  const body = word(call.args.body);
  const channel = word(call.args.channel);
  if (!body) return null;
  const seq = seqOf(output);
  const under = word(call.args.thread);
  return {
    chip: seq ? { count: `#${seq}` } : null,
    subject: seq ? { text: `#${seq}` } : null,
    facts: [...(channel ? [{ k: say("thread.native.fact.channel"), v: channel, once: true }] : under ? [{ k: say("thread.native.fact.under"), v: `#${under}` }] : []), ...labelsOf(call.args.labels)],
    sections: [{ kind: "words", body }],
  };
}

const bagsOf = (v: unknown): Bag[] => (Array.isArray(v) ? v.slice(0, LIST_MOST).map(bag).filter((x) => x !== null) : []);
/** What is kept of an answer that is no JSON the reader knows: its words, or nothing where there are none. */
const asWords = (output: string): Section[] => (output.trim() ? [{ kind: "text", text: output.trimEnd() }] : []);
const col = (key: string, label: string, more: Partial<TableCol> = {}): TableCol => ({ key, label, ...more });
const ASKED = {
  in: () => say("thread.native.fact.in"),
  by: () => say("thread.native.tool.fact.by"),
  labels: () => say("thread.native.tool.fact.labels"),
  mentions: () => say("thread.native.tool.fact.mentions"),
  text: () => say("thread.native.tool.fact.search"),
  prefix: () => say("thread.native.tool.fact.prefix"),
  state: () => say("thread.native.tool.fact.state"),
  limit: () => say("thread.native.tool.fact.limit"),
  project: () => say("thread.native.tool.fact.project"),
  after: () => say("thread.native.tool.fact.after"),
  before: () => say("thread.native.tool.fact.before"),
};
/** What was asked for beside its subject, each a short word; an id says nothing to a reader. */
const asked = (call: ToolCall, keys: ReadonlyArray<keyof typeof ASKED>): Fact[] =>
  keys.flatMap((k) => {
    const v = call.args[k];
    const said = (Array.isArray(v) ? v.map(word) : [word(v)]).filter((w) => w && !isId(w)).map((w) => (k === "state" ? stateSaid(w) : w)).join(", ");
    return said && said.length <= 80 && !said.includes("\n") ? [{ k: ASKED[k](), v: said }] : [];
  });

// ------------------------------------------------------------------------------------------------------------ board

/** Posts as rows: what each is about, its number, who wrote it, its kind, when; `apart`, its channel too, by its name (`channel` is the hub's id of it). */
const postRows = (posts: readonly Bag[], apart: boolean): Section | null =>
  tableSection(
    [col("title", say("thread.native.tool.col.post")), col("seq", say("thread.native.tool.col.number")), col("by", say("thread.native.tool.fact.by")), col("channel", say("thread.native.fact.channel")), col("kind", say("thread.native.tool.col.kind")), col("at", say("thread.native.tool.col.updated"), { time: true })],
    posts.map((p) => ({ title: firstLine(word(p.body)), seq: seqSaid(p.seq) && `#${seqSaid(p.seq)}`, by: word(p.handle), channel: apart ? word(p.path) : "", kind: word(bag(p.labels)?.kind), at: isoOf(p.at) })),
  );

const boardRead: Read = (call, output) => {
  const a = call.args;
  const channel = word(a.channel);
  const thread = word(a.thread) || word(a.re);
  const query = call.tool === "board_search" ? word(a.query) || word(a.text) : "";
  if (call.tool === "board_search" && !query) return null;
  const subject = query ? { text: query, query: true } : thread ? { text: `#${thread}` } : channel ? { text: channel } : null;
  const facts = [...(thread && channel ? [{ k: say("thread.native.fact.channel"), v: channel }] : []), ...asked(call, ["in", "by", "labels", "mentions", ...(query ? [] : (["text"] as const))])];
  const shown: Shown = { chip: nodeChip(call, output), subject, facts, sections: [] };
  const b = bag(jsonOf(output));
  if (!b) return { ...shown, sections: asWords(output) };
  const threads = bagsOf(bagsOf(b.threads).map((t) => t.root));
  // One thread is its first post, beside its replies: left out where the caller read on from it.
  const root = bag(b.root);
  const posts = threads.length ? threads : [...(root ? [root] : []), ...bagsOf(b.posts)];
  if (!posts.length) return shown;
  const n = posts.length;
  // A page that is not the last says how many are on it, never that they are all.
  const tally = [b.more === true ? say("thread.native.tool.shown", { n }) : threads.length ? say(n === 1 ? "thread.native.tool.threads.one" : "thread.native.tool.threads.many", { n }) : say(n === 1 ? "thread.native.tool.posts.one" : "thread.native.tool.posts.many", { n })];
  // One post is read as it was written.
  const only = n === 1 && !query && b.more !== true ? posts[0]! : null;
  if (only && word(only.body)) {
    const seq = seqSaid(only.seq);
    return { ...shown, tally: [...(seq && seq !== thread ? [`#${seq}`] : []), ...[word(only.handle)].filter(Boolean), ...labelsOf(only.labels).slice(0, 4).map((f) => `${f.k} ${f.v}`)], sections: [{ kind: "words", body: word(only.body) }] };
  }
  const rows = postRows(posts, !channel && !thread && !word(a.in));
  return { ...shown, tally, sections: rows ? [rows] : [] };
};

// ------------------------------------------------------------------------------------------------------------- Wiki

const wikiRead: Read = (call, output) => {
  const slug = word(call.args.slug);
  if (!slug) return null;
  const shown: Shown = { chip: nodeChip(call, output), subject: { text: slug, mono: true }, facts: [...fact(say("thread.native.tool.fact.section"), word(call.args.section)), ...fact(say("thread.native.tool.fact.version"), word(call.args.version))], sections: [] };
  const page = bag(bag(jsonOf(output))?.page);
  if (!page) return { ...shown, sections: asWords(output) };
  const body = word(page.body) || word(page.preview) || word(page.summary);
  const version = seqSaid(page.version);
  return { ...shown, tally: version && !word(call.args.version) ? [say("thread.native.tool.version", { n: version })] : [], sections: body ? [{ kind: "words", body }] : [] };
};

const wikiWrite: Read = (call, output) => {
  const slug = word(call.args.slug);
  const body = word(call.args.body);
  if (!slug || !body) return null;
  const done = bag(bag(jsonOf(output))?.output);
  const version = seqSaid(done?.version);
  const about = [...fact(say("thread.native.tool.fact.summary"), word(call.args.summary) || word(done?.summary)), ...fact(say("thread.native.tool.fact.change"), word(call.args.change_summary))];
  return {
    chip: nodeChip(call, output),
    subject: { text: slug, mono: true },
    facts: [],
    tally: version ? [say("thread.native.tool.version", { n: version })] : [],
    sections: [...(about.length ? [{ kind: "facts" as const, rows: about }] : []), { kind: "words", body }],
  };
};

const wikiSearch: Read = (call, output) => {
  const query = word(call.args.query);
  if (!query) return null;
  const shown: Shown = { chip: nodeChip(call, output), subject: { text: query, query: true }, facts: asked(call, ["prefix"]), sections: [] };
  const b = bag(jsonOf(output));
  if (!b) return { ...shown, sections: asWords(output) };
  const pages = bagsOf(b.pages);
  const rows = tableSection([col("title", say("thread.native.tool.col.title")), col("slug", say("thread.native.tool.col.doc"), { mono: true }), col("summary", say("thread.native.tool.fact.summary"), { own: true })], pages.map((p) => ({ title: word(p.title) || word(p.slug), slug: word(p.slug), summary: word(p.summary) })));
  return rows ? { ...shown, tally: [say(pages.length === 1 ? "thread.native.tool.docs.one" : "thread.native.tool.docs.many", { n: pages.length })], sections: [rows] } : shown;
};

// ----------------------------------------------------------------------------------------------------------- tasks

type Standing = { glyph: string; hue: Hue; state: string };
const standing = (state: string): Standing | null => {
  switch (state) {
    case "open":
      return { glyph: "i-flag", hue: "rest", state: say("thread.native.tool.state.open") };
    case "claimed":
      return { glyph: "i-play", hue: "go", state: say("thread.native.tool.state.claimed") };
    case "proposed":
      return { glyph: "i-ask", hue: "rest", state: say("thread.native.tool.state.proposed") };
    case "closed":
      return { glyph: "i-check", hue: "go", state: say("thread.native.tool.state.closed") };
    default:
      return null;
  }
};
const card = (title: string, how: Standing | null, id = ""): Section[] => (how ? [{ kind: "card", title, ...how, ...(id ? { id } : {}) }] : []);

/**
 * Whom a task waits on, by what the hub calls them; an id is never said. Given as an object or in a word (`rol_…`,
 * `agent`, `none`, `mem_…`, `outside:who`, `system:name`, `time:ms`; `Holder`, `rows.rs`), as the tools take either.
 */
function holderOf(v: unknown): string {
  const h = bag(v);
  const given = typeof v === "string" ? v.trim() : "";
  const at = given.indexOf(":");
  const kind = h ? word(h.kind) : at > 0 ? given.slice(0, at) : given.startsWith("rol_") ? "agent" : given.startsWith("mem_") ? "member" : given;
  const rest = at > 0 ? given.slice(at + 1).trim() : "";
  switch (kind) {
    case "agent":
      return say("thread.native.tool.holder.agent");
    case "member":
      return say("thread.native.tool.holder.member");
    case "none":
      return say("thread.native.tool.holder.none");
    case "outside":
      return h ? word(h.who) : rest;
    case "system":
      return h ? word(h.name) : rest;
    case "time": {
      // A number past any date is no time, and says none.
      const until = Number(h ? word(h.until) : rest);
      const when = isoOf(until) && dayClock(until);
      return when ? say("thread.native.tool.holder.until", { when }) : "";
    }
    default:
      return "";
  }
}

const HOUR = 3_600_000;
const MINUTE = 60_000;
const lasting = (ms: unknown): string => (typeof ms !== "number" || !(ms >= MINUTE) ? "" : ms >= HOUR && ms % HOUR === 0 ? say("thread.native.tool.hours", { n: ms / HOUR }) : say("thread.native.tool.minutes", { n: Math.round(ms / MINUTE) }));

const taskFiled: Read = (call, output) => {
  const title = word(call.args.title);
  if (!title) return null;
  const outcome = call.tool === "outcome_propose";
  const done = bag(bag(jsonOf(output))?.output);
  const body = word(outcome ? call.args.statement : call.args.body);
  const how = word(done?.how);
  // Filed into another, it has no standing of its own to say but that.
  const joined = how === "merged" ? say("thread.native.tool.filed.merged") : how === "queued" ? say("thread.native.tool.filed.queued") : how === "yielded" ? say("thread.native.tool.filed.yielded") : "";
  const stands: Standing | null = !done ? null : joined ? { glyph: "i-link", hue: "rest", state: joined } : standing(outcome ? "proposed" : bag(call.args.claim) ? "claimed" : "open");
  return {
    chip: nodeChip(call, output),
    // Its title is the card's once it is filed: until then, and where that failed, the drawer's own.
    subject: stands ? null : { text: title },
    facts: fact(say("thread.native.tool.fact.holder"), holderOf(call.args.holder)),
    sections: [...card(title, stands), ...(body ? [{ kind: "words" as const, body }] : [])],
  };
};

const taskMoved: Read = (call, output) => {
  const a = call.args;
  const id = word(a.item) || word(a.id);
  if (!id) return null;
  const went = !!bag(bag(jsonOf(output))?.output);
  const proof = bag(a.proof);
  const claims = call.tool === "item_claim";
  const holder = holderOf(a.holder);
  const stands = !went ? null : claims ? standing("claimed") : call.tool === "item_close" ? standing("closed") : holder ? { glyph: "i-swap", hue: "rest" as const, state: `${say("thread.native.tool.fact.holder")} ${holder}` } : null;
  const rows = [
    ...fact(say("thread.native.tool.fact.proof"), word(proof?.note) || word(proof?.name) || word(proof?.ask)),
    ...fact(say("thread.native.tool.fact.version"), word(a.version), { mono: true }),
    ...fact(say("thread.native.tool.fact.note"), word(a.note) || word(a.result)),
  ];
  return {
    chip: nodeChip(call, output),
    subject: stands ? null : { text: id, mono: true },
    facts: claims ? fact(say("thread.native.tool.fact.lease"), lasting(a.lease)) : [],
    sections: [...card("", stands, id), ...(rows.length ? [{ kind: "facts" as const, rows }] : [])],
  };
};

// -------------------------------------------------------------------------------------------------- threads and asks

/** The most of a message that is still a bubble: longer, or written as a document, it is read as one. */
const BUBBLE_MOST = 600;
const messageOf = (text: string, sent: boolean): Section => (text.length > BUBBLE_MOST || isMarkdown(text) ? { kind: "words", body: text } : { kind: "bubble", body: text, ticks: true, ...(sent ? { said: "sent" as const } : {}) });

/** How a question to a thread that was waited on stands (`peer_wait_answer`, `tools.rs`). */
const PEER_STATES: Readonly<Record<string, () => string>> = {
  answered: () => say("thread.native.tool.state.answered"),
  unanswered: () => say("thread.native.tool.state.unanswered"),
  waited: () => say("thread.native.tool.state.noAnswerYet"),
  waiting: () => say("thread.native.tool.state.stillWaiting"),
};

const threadTold: Read = (call, output) => {
  const text = word(call.args.text);
  if (!text) return null;
  const b = bag(jsonOf(output));
  const done = bag(b?.output);
  const waiting = typeof done?.waiting === "number" && done.waiting > 0 ? done.waiting : 0;
  // Waited on, a peer's answer is this call's, and says how it ended; not, it is an entry of its own in the thread.
  const status = word(b?.status);
  // A `wait` with no word of `blocking` is one too, as the hub reads it (`waits_unsaid`, `tool_args.rs`).
  const waits = call.args.blocking === true || ((call.args.blocking ?? null) === null && typeof call.args.wait === "number" && call.args.wait > 0);
  const stands = Object.hasOwn(PEER_STATES, status) ? PEER_STATES[status]!() : "";
  const by = word(b?.by);
  const answer = status === "answered" ? word(b?.answer) : "";
  const why = status === "unanswered" ? word(b?.why) : "";
  return {
    chip: nodeChip(call, output),
    subject: null,
    facts: [...fact(say("thread.native.tool.fact.thread"), word(call.args.thread), { mono: true }), ...(waits && !stands ? [{ v: say("thread.native.tool.fact.waits") }] : [])],
    tally: [...(stands ? [stands] : []), ...(stands && by && !isId(by) ? [by] : []), ...(waiting ? [say("thread.native.tool.waiting", { n: waiting })] : [])],
    sections: [messageOf(text, !!done), ...(why ? [{ kind: "facts" as const, rows: fact(say("thread.native.tool.fact.why"), why) }] : []), ...(answer ? [{ kind: "words" as const, body: answer }] : [])],
  };
};

const ASK_STATES: Readonly<Record<string, () => string>> = {
  open: () => say("thread.native.tool.state.open"),
  answered: () => say("thread.native.tool.state.answered"),
  withdrawn: () => say("thread.native.tool.state.withdrawn"),
};

const askRaised: Read = (call, output) => {
  const title = word(call.args.title);
  if (!title) return null;
  const ask = bag(bag(bag(jsonOf(output))?.output)?.ask);
  const state = word(ask?.state);
  const context = word(call.args.context) || word(bag(call.args.brief)?.context);
  const parts = bagsOf(call.args.parts).flatMap((p): Section[] => {
    const question = word(p.question) || word(p.action) || word(p.what) || word(p.item);
    const options = bagsOf(p.options);
    const table = tableSection(
      [col("label", say("thread.native.tool.col.option")), col("recommended", say("thread.native.tool.col.recommended"), { flag: true }), col("consequence", say("thread.native.tool.col.effect"))],
      options.map((o) => ({ label: word(o.label), consequence: word(o.consequence), recommended: word(p.recommended) ? (o.id === p.recommended ? "yes" : "no") : "" })),
    );
    return [...(question ? [{ kind: "words" as const, body: question }] : []), ...(table ? [table] : [])];
  });
  return {
    chip: nodeChip(call, output),
    subject: { text: title },
    facts: [],
    tally: Object.hasOwn(ASK_STATES, state) ? [ASK_STATES[state]!()] : [],
    sections: [...(context ? [{ kind: "words" as const, body: context }] : []), ...parts],
  };
};

// ------------------------------------------------------------------------------------------------- Memory, the record

const STATES: Readonly<Record<string, () => string>> = {
  open: () => say("thread.native.tool.state.open"),
  later: () => say("thread.native.tool.state.later"),
  closed: () => say("thread.native.tool.state.closed"),
  dropped: () => say("thread.native.tool.state.dropped"),
  done: () => say("thread.native.tool.state.done"),
  running: () => say("thread.native.tool.state.running"),
  queued: () => say("thread.native.tool.state.queued"),
  failed: () => say("thread.native.tool.state.failed"),
  stopped: () => say("thread.native.tool.state.stopped"),
  answered: () => say("thread.native.tool.state.answered"),
  withdrawn: () => say("thread.native.tool.state.withdrawn"),
  proposed: () => say("thread.native.tool.state.proposed"),
  awaiting_approval: () => say("thread.native.tool.state.proposed"),
  active: () => say("thread.native.tool.state.active"),
  paused: () => say("thread.native.tool.state.paused"),
  archived: () => say("thread.native.tool.state.archived"),
  parked: () => say("thread.native.tool.state.parked"),
  on: () => say("thread.native.tool.state.on"),
  off: () => say("thread.native.tool.state.off"),
  test: () => say("thread.native.tool.state.test"),
  // Asked for, never how a thing stands.
  all: () => say("thread.native.tool.state.all"),
  warm: () => say("thread.native.tool.state.idle"),
  asleep: () => say("thread.native.tool.state.idle"),
};
/** A state in the app's words; one it has none for as the hub writes it. */
const stateSaid = (v: unknown): string => (Object.hasOwn(STATES, word(v)) ? STATES[word(v)]!() : labelOf(word(v)));

/** A record of any kind by what a person calls it, never its id. */
const nameOf = (r: Bag): string => {
  const said = word(r.title) || word(r.name) || word(r.label) || word(r.handle) || word(r.slug) || firstLine(word(r.command) || word(r.statement) || word(r.text) || word(r.body) || word(r.body_preview) || word(r.snippet));
  return said || (seqSaid(r.seq) ? `#${seqSaid(r.seq)}` : "");
};

/** The record's collections by what the app calls each; the hub's own workings, which it has no name for, keep theirs. */
const COLLECTIONS: Readonly<Record<string, () => string>> = {
  projects: () => say("thread.native.tool.rows.projects"),
  outcomes: () => say("thread.native.tool.rows.outcomes"),
  items: () => say("thread.native.tool.rows.items"),
  asks: () => say("thread.native.tool.rows.asks"),
  roles: () => say("thread.native.tool.rows.roles"),
  playbooks: () => say("thread.native.tool.rows.playbooks"),
  rules: () => say("thread.native.tool.rows.rules"),
  routines: () => say("thread.native.tool.rows.routines"),
  channels: () => say("thread.native.tool.rows.channels"),
  contacts: () => say("thread.native.tool.rows.contacts"),
  devices: () => say("thread.native.tool.rows.devices"),
  members: () => say("thread.native.tool.rows.members"),
  places: () => say("thread.native.tool.rows.places"),
  pages: () => say("thread.native.tool.rows.pages"),
  notices: () => say("thread.native.tool.rows.notices"),
  nodes: () => say("thread.native.tool.rows.nodes"),
  models: () => say("thread.native.tool.rows.models"),
  harnesses: () => say("thread.native.tool.rows.harnesses"),
  connections: () => say("thread.native.tool.rows.connections"),
  resources: () => say("thread.native.tool.rows.resources"),
  wakes: () => say("thread.native.tool.rows.wakes"),
  threads: () => say("thread.native.tool.rows.threads"),
  skills: () => say("thread.native.tool.rows.skills"),
  mcp_servers: () => say("thread.native.tool.rows.mcpServers"),
  decisions: () => say("thread.native.tool.rows.decisions"),
  integration_connections: () => say("thread.native.tool.rows.integrationConnections"),
  workspace: () => say("thread.native.tool.rows.workspace"),
  health: () => say("thread.native.tool.rows.health"),
  sources: () => say("thread.native.tool.rows.sources"),
  plugins: () => say("thread.native.tool.rows.plugins"),
  jobs: () => say("thread.native.tool.rows.jobs"),
  runs: () => say("thread.native.tool.rows.runs"),
  queue_entries: () => say("thread.native.tool.rows.queueEntries"),
  snippets: () => say("thread.native.tool.rows.snippets"),
};

const recordRows: Read = (call, output) => {
  const collection = word(call.args.collection);
  if (!collection) return null;
  const facts = [...asked(call, ["state"]), ...asked(call, ["limit"])];
  const shown: Shown = { chip: nodeChip(call, output), subject: { text: Object.hasOwn(COLLECTIONS, collection) ? COLLECTIONS[collection]!() : labelOf(collection) }, facts, sections: [] };
  const b = bag(jsonOf(output));
  if (!b) return { ...shown, sections: asWords(output) };
  const rows = bagsOf(b.rows);
  if (!rows.length) return shown;
  // Rows of no name here are the general view's to read.
  if (!rows.every(nameOf)) return null;
  const table = tableSection(
    // A job is named by its command.
    [col("name", say("thread.native.tool.col.title"), collection === "jobs" ? { mono: true, command: true } : {}), col("kind", say("thread.native.tool.col.kind")), col("state", say("thread.native.tool.fact.state")), col("at", say("thread.native.tool.col.updated"), { time: true })],
    rows.map((r) => ({ name: nameOf(r), kind: word(r.kind) && labelOf(word(r.kind)), state: word(r.state) && stateSaid(r.state), at: isoOf(r.updated_at) || isoOf(r.ended) || isoOf(r.started) || isoOf(r.created_at) || isoOf(r.at) })),
  );
  const total = typeof b.total === "number" && b.total > rows.length ? b.total : 0;
  return { ...shown, tally: [total ? say("thread.native.tool.ofTotal", { n: rows.length, total }) : counted("row", rows.length)], sections: table ? [table] : [] };
};

/** The kinds of thing Memory finds, by the key it gives each under, in the order they are read. */
const FOUND: ReadonlyArray<readonly [key: string, kind: () => string]> = [
  ["memories", () => say("thread.native.tool.kind.memory")],
  ["wiki", () => say("thread.native.tool.kind.wiki")],
  ["asks", () => say("thread.native.tool.kind.ask")],
  ["outcomes", () => say("thread.native.tool.kind.outcome")],
  ["rules", () => say("thread.native.tool.kind.rule")],
  ["roles", () => say("thread.native.tool.kind.role")],
  ["pages", () => say("thread.native.tool.kind.page")],
  ["threads", () => say("thread.native.tool.kind.thread")],
  ["board", () => say("thread.native.tool.kind.board")],
  ["transcripts", () => say("thread.native.tool.kind.message")],
  ["sessions", () => say("thread.native.tool.kind.session")],
  ["outward", () => say("thread.native.tool.kind.outward")],
];

const recallSearch: Read = (call, output) => {
  const query = word(call.args.query);
  if (!query) return null;
  const shown: Shown = { chip: nodeChip(call, output), subject: { text: query, query: true }, facts: asked(call, ["project", "after", "before"]), sections: [] };
  const b = bag(jsonOf(output));
  if (!b) return { ...shown, sections: asWords(output) };
  // A snippet starts with where it is from, in brackets, and marks each word found in them: neither is the text.
  const clean = (s: string) => firstLine(s.replace(/^\[[^\]\n]{1,300}\] ?/, "").replace(/\[([^[\]\n]{1,100})\]/g, "$1"));
  const rows = FOUND.flatMap(([key, kind]) => bagsOf(b[key]).map((r) => ({ name: word(r.title) || clean(word(r.snippet).slice(0, 2000)) || word(r.slug), kind: kind(), at: isoOf(r.at) || isoOf(r.updated_at) || isoOf(r.changed) }))).filter((r) => r.name);
  const table = tableSection([col("name", say("thread.native.tool.col.title")), col("kind", say("thread.native.tool.col.kind")), col("at", say("thread.native.tool.col.updated"), { time: true })], rows);
  // What it left out to fit it does not number, so what is here is only what is shown.
  return table ? { ...shown, tally: [b.truncated === true ? say("thread.native.tool.shown", { n: rows.length }) : counted("result", rows.length)], sections: [table] } : shown;
};

// ------------------------------------------------------------------------------------------------------------- jobs

/** What a job is given to run in, as facts, and its chip. */
function jobAsked(call: ToolCall): Pick<Shown, "chip" | "facts"> {
  const box = bag(call.args.sandbox);
  const size = word(box?.size);
  const node = word(call.args.node);
  const where: Fact[] = box ? [{ k: say("thread.native.fact.sandbox"), v: size || say("thread.native.fact.new") }] : node ? [{ k: say("thread.native.fact.machine"), v: node }] : [];
  const folder = word(box?.folder) || word(call.args.folder);
  return {
    chip: /^[a-z]{1,16}$/.test(size) ? { target: say("thread.native.sandboxOf", { size }) } : isSayable(node) ? { target: node } : null,
    facts: [...where, ...(folder ? [{ k: say("thread.native.fact.folder"), v: folder, mono: true }] : [])],
  };
}

/** The machine a sandbox's own lines say a job ran on, the last where it moved (`sandbox: on Proxmox Heavy 2 (overflow)`). */
function ranOn(tail: string): string {
  const line = tail.split("\n").filter((l) => l.startsWith("sandbox: on ")).at(-1);
  return line ? (/^sandbox: on (.{1,80}) \((?:primary|overflow)\)$/.exec(line)?.[1] ?? "") : "";
}

/** How a job stands: an exit that is not 0 as a fact, one that is as its status, and any other state in a word. */
function jobStands(b: Bag): Pick<Shown, "facts" | "tally" | "status"> {
  const exit = typeof b.exit_code === "number" ? b.exit_code : null;
  if (exit === 0) return { facts: [], tally: [], status: "exit 0" };
  return { facts: exit ? [{ v: exitSaid(exit) }] : [], tally: exit === null && word(b.state) ? [stateSaid(b.state)] : [] };
}

/** A job started and waited for: how it ended and the last it printed. One only started says nothing yet (`jobStart`). */
const jobRan: Read = (call, output) => {
  const command = word(call.args.command);
  const b = bag(jsonOf(output));
  if (!command || !b || !word(b.state)) return null;
  const { chip, facts } = jobAsked(call);
  const how = jobStands(b);
  const tail = word(b.output_tail);
  const on = ranOn(tail);
  return { chip, subject: null, facts: [...how.facts, ...facts], tally: [...how.tally!, ...(on ? [say("thread.native.tool.ranOn", { name: on })] : [])], status: how.status, sections: [{ kind: "console", command, output: tail }] };
};

const jobOutput: Read = (call, output) => {
  const job = word(call.args.job);
  if (!job) return null;
  const facts = fact(say("thread.native.tool.fact.search"), word(call.args.grep), { mono: true });
  const b = bag(jsonOf(output));
  if (!b) return { chip: null, subject: { text: job, mono: true }, facts, sections: asWords(output) };
  const how = jobStands(b);
  const command = word(b.command);
  const printed = bagsOf(b.chunks).map((c) => word(c.text)).join("");
  const on = ranOn(printed);
  return {
    chip: nodeChip(call, output),
    subject: command ? null : { text: job, mono: true },
    facts: [...how.facts, ...facts],
    tally: [...how.tally!, ...(on ? [say("thread.native.tool.ranOn", { name: on })] : []), ...(b.more_earlier === true ? [say("thread.native.tool.earlier")] : [])],
    status: how.status,
    sections: command ? [{ kind: "console", command: b.command_truncated === true && !/(?:\u2026|\.\.\.)$/.test(command) ? `${command}\u2026` : command, output: printed }] : printed.trim() ? [{ kind: "text", text: printed.trimEnd() }] : [],
  };
};

export function jobStart(call: ToolCall, state: string): Shown | null {
  if (call.tool !== "job_start") return null;
  const command = word(call.args.command);
  if (!command) return null;
  // Not waited for, its answer says only that it started: `job_output` says the rest.
  return { ...jobAsked(call), subject: null, status: state === "done" ? "started" : undefined, sections: [{ kind: "console", command, output: "" }] };
}

/** Each of Pill's tools that has a reading of its own. */
const READERS: Readonly<Record<string, Read>> = {
  board_post: posted,
  board_reply: posted,
  board_read: boardRead,
  board_search: boardRead,
  wiki_read: wikiRead,
  wiki_write: wikiWrite,
  wiki_search: wikiSearch,
  item_file: taskFiled,
  outcome_propose: taskFiled,
  item_claim: taskMoved,
  item_hold: taskMoved,
  item_close: taskMoved,
  thread_send: threadTold,
  thread_ask_peer: threadTold,
  ask_raise: askRaised,
  record_rows: recordRows,
  recall_search: recallSearch,
  job_start: jobRan,
  job_output: jobOutput,
};

/** What one of Pill's own tools did, by its name; null for any other, and for one whose call says too little. */
function ownTool(call: ToolCall, output: string): Shown | null {
  return isOwn(call) && Object.hasOwn(READERS, call.tool) ? READERS[call.tool]!(call, output) : null;
}

/** `ownTool`, by the name `registry.ts` asks for it. */
export { ownTool as boardPost };
