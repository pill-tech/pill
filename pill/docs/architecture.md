# pill.dev architecture

Version 0.1, 17 Nov 2026. Three code studies of the engine (its surface, its sync, its boxes) are
folded in. What they read in code but nobody has run yet is marked **(measure)** and listed at
the end.

One word is changing. What this document calls an agent program (the thing an agent runs in)
is, in the product, a **harness** (18 Nov). The text below still says program in most places.

## What it has to do

One person, later a small team, directs agents across many projects. The system keeps a record
of everything still owed and comes to a person only for decisions.

It is a general product. Nothing in it is tuned to one person, one kind of work or one tool;
what is particular to a person lives in their own rules, roles, routines and connections. The
project's rules are in `../README.md`.

Targets the design is sized for:

| What | Target |
| --- | --- |
| Threads in a workspace | 10,000 and up; a thread at rest costs storage only |
| Threads running at once | 300 across 20 or more machines |
| Events into the hub | 2,000 a second sustained, 10,000 in bursts |
| Open items in a project | 5,000; closed items are unbounded |
| Switch project, thread or page on any client | under 100 ms at p95, with no network round trip |
| Client cold start to usable | under 1 s from its local copy |
| A streamed word, machine to screen | under 150 ms on a local network |
| Send while offline | queued on the device, delivered on reconnect |

These are release gates, run as tests, on an iPad as well as a desktop.

## Three parts

```
 clients                     hub                               nodes
 web, phone, desktop   <-->  one per workspace, always on  <-->  one per machine or box
 local copy, one socket      the record, thread index,          engine + node agent,
                             transcripts, queue, MCP            agent processes, files, jobs
```

Each part restarts alone. A hub restart does not stop a running thread. A client reload does not
touch the hub. A node can vanish and its threads continue elsewhere by handoff.

**One install by default.** A person installs one thing and starts one thing: the hub, which
starts and watches a node on the same machine, already trusted, with nothing to pair and no
code to type. That machine is the first place, and someone who never adds another never
meets the words hub or node. The two come apart whenever wanted: a hub can run with no node
(a server that only holds the record and hands work to other machines), a node can dial a
hub elsewhere, and a hub that began with its own node can have it switched off without
anything else changing.

### Node

One per place that can run work: this computer, a virtual machine on it, a server, a cloud box.

- Runs the thread engine (the Zeron fork) with no interface, in its local scope: no account, no
  Zeron cloud, its own sync switched off.
- The node is one binary of ours that links the engine and drives it in process, the way
  upstream's own app does. In process is the only way to reach two things the engine's local
  protocol does not offer: its ordered run journal, and the hook that adds our MCP server and
  environment to every agent run. Neither needs a change to an upstream file.
- The node dials out to the hub and keeps one connection. Nothing dials in, so a box behind a
  firewall works and a node needs no public address.
- It holds what must be local: agent processes, terminals, working folders, worktrees, jobs.
- It carries its own skills and tool servers. They are not kept in the hub: what a machine can
  do is that machine's, and a node reports what it carries so work can be placed where the
  needed tool is.
- It runs the agent programs the hub delivers, at the versions the hub names, and holds no
  provider account of its own.
- The engine has no single stream that is ordered, complete and resumable. The node builds one
  from two: the transcript watch (messages, text, a short line per tool call; resumable) and the
  run journal (ordered, with full tool input and output, but no user messages). It merges them
  into one list of entries per thread.
- Every entry gets a per-thread sequence number on the node and is kept there until the hub
  acknowledges it. After a disconnect the node resumes from the last acknowledged number.
  Delivery is at least once; the hub drops repeats by (thread, sequence).
- A live thread costs one agent program process and one small MCP process beside the engine.
  Measured with the real programs: an idle Claude Code thread holds about 120 MB that is its
  own, an idle Codex thread about 33 MB, and the engine adds about 6 open files and under 1 MB
  for each. The engine ends an idle thread's processes after a set time (10 minutes unless
  told otherwise), and keeps at most 8 idle threads' processes at once
  (`ZERON_MAX_IDLE_SESSIONS`; `0` lifts the cap): past it, the one idle longest is ended
  first, unless background work, a background agent, a wait, a queued message or a call
  still holds it. An ended thread costs nothing; its next turn starts the program again in
  about 2 s and resumes its session. The idle time and the cap decide how many processes a
  machine holds, so the node sets the idle time for each place. The node raises the open-file limit at start. If one engine still
  cannot carry a machine's `at once`, the node runs more than one engine. Stopping an engine
  takes about 1.2 s for each live thread.
- The engine is not the durable copy of anything. Measured: it writes to disk about once a
  second, and a crash inside that second loses the write, a whole new thread included, and
  leaves the turn's agent processes running with no parent. So the node forwards entries as
  they happen, the hub's copy is the one that counts, and after an engine crash the node stops
  the orphaned processes and puts back any thread the hub knows and the engine lost. A crash
  in the middle of a turn is milder: the thread comes back with the turn marked as cut short.
  Left alone, the engine then runs that turn again by itself (measured with both real
  programs: two more model requests each, and the command a second time). The design wants
  otherwise: a cut turn goes back through the queue like any turn, so a paused project stays
  paused and nobody pays for a repeat they did not ask for. The node gets this with no change
  to the engine: before it puts the engine together it marks every session a crash left as
  stopped, with the engine's own marker for a turn a person stopped, and the engine then
  brings nothing back. (Tried on a server box: nothing started by itself, and a turn asked
  for afterwards ran. Being built.)
- The engine does not notice a turn that has stopped making progress. The node does, and
  reports it, so the item shows as Stuck.
- A subagent on another provider is a separate child thread, made with the engine's own tool.
  Measured with the real programs in both directions (a Claude Code thread starting a Codex
  helper, and the reverse): it works, and the helper's end reaches its parent with no help
  from the hub. Three things are ours to put right, and the node does all three with no change
  to the engine. The helper's answer arrived twice, as a message and as the tool's return,
  and once that made the two programs answer each other in a loop: the node keeps the tool's
  return as the one path, gives the helper a header of its own that says its answer goes back
  by itself, and refuses a helper's message to the thread that started it. With a Codex
  parent the tool call did not always show as returned: the node marks it when the engine
  does not. And the engine does not mark a parent as having a running helper: the node
  reports the helper with its parent.
- A helper is a thread like any other, so the hub decides whether it may start. The node
  holds the helper's first run and asks the hub, which makes its row, checks its role and how
  many run at once, and gives it a token of its own; a refusal goes back to the parent as
  the tool's error. Without its own token a helper's model requests would be counted and
  bound as its parent's. A token lasts for a turn, so each later task a helper is given is
  asked for the same way. The hub answers at once with one of three: it may start, it may
  not (with the reason), or it is queued, and then the node holds it until the hub says, or
  until the asking turn ends, when the node withdraws the question. A task given while the
  token still stands (the helper works, or did a moment ago) needs no leave, but the thread
  that asks may have moved to another machine: the node asks the hub that alone, and starts
  nothing without its yes (a hub from before this is not asked, and the token is enough). In
  a cloud sandbox that yes, like leave, is only for a helper the asking thread itself
  started. An agent's answer to another thread's question, a yes to an approval among them,
  and its stop of another's turn wait for the same yes, and are refused with a hub from
  before this. Such an answer is for the turn that asked alone: should that end while the
  hub is asked, the answer begins no other. One given to a turn that has ended already is a
  task for its thread, held as any other, and refused from a helper to the thread that
  started it. With no words in it, or to a question no longer open, it would begin nothing,
  so it is refused without asking the hub.
  Hearing nothing for 30 s counts as a refusal. The engine's tool for starting a helper
  cannot name a role, so such a helper is in the role of the thread that started it; a
  thread that wants another role uses the hub's own command for starting a thread.
- **How an action comes up.** Each agent program can be told to ask before it acts, and what
  it asks reaches the node the same way whatever the program. The node sends it to the hub
  as an entry and gives the program the hub's answer. Leave to act goes to the judge, which
  answers by itself when the role and the rules allow and raises an ask for a person when
  they do not. A question the agent puts itself becomes an ask. While either is open the turn
  does not count as quiet. How much a program must ask is its role's `asks_first`. What a
  thread does through the hub's own commands (a draft that goes outside, a spend, an action
  on a connection) needs none of this: the hub checks those against the gates itself.
- **The hub's commands are a thread's tools.** The node adds one tool server of its own to
  every run. It offers the list the hub sent for that thread, passes each call to the hub and
  returns the answer; the node knows none of the tools. A call in flight when the connection
  drops is sent again under the same id, a call with no turn running is refused, and a
  program is never made to ask a person before calling one, since the hub decides each call.
- **Files and their search are the node's.** The Files screen picks which place to browse
  (a fixed list: the places this person may reach, with whether each is up), and every read
  and search runs on that place's node, so nothing is copied to the hub to be searched. The
  node searches by itself on Linux, macOS and Windows alike: names by walking the folder
  (respecting `.gitignore` and the like) and contents with a built-in matcher of the ripgrep
  kind, streaming matches back as they are found and stopping when the person leaves. Where
  the system has its own index (Spotlight on macOS, Windows Search, `plocate` on Linux) the
  node may use it to answer a name search faster, and falls back to its own search when the
  index is missing, stale or does not cover the folder; nothing has to be installed for
  search to work.
- **Every action reads in plain words.** The engine's own tools and the hub's each have a
  label a person can read; the raw name is kept in the action's detail.
- **Steer and interrupt mean the same on every program**, which the programs do not give by
  themselves. Measured: a steer stopped one program's running command and began a new turn,
  while the other took it in after the command; an interrupt ended one program's command,
  while the other's ran on behind a turn that had ended. So the node holds a steer until
  the action in progress has returned, and tells the hub which messages it holds; with no
  action running it goes at once, and if the turn ends first it starts the next. Two seconds
  after an interrupt the node ends whatever the turn started that is still alive, tells the
  hub what it ended, and keeps the program itself warm.
- The node reports how much of its context a thread has used, and the limit, as the program
  says them. Neither real program says outright that it compacted, so the node records a
  compaction when use falls to 70% or less of what it was.
- With the node's switches on, neither real program, the engine nor the tool bridge reaches
  anything but the one address for model requests: every connection and every name looked up
  was traced. One program fetched its list of add-ons from a code host at every start until a
  line in its settings turned that off. Such a line is part of the program's `settings` in
  the record: it is data, and nothing of the kind ships.
- What the node adds, measured: streamed text is gathered for 50 ms so a frame carries a few
  words, which costs 43 ms at the median; everything else leaves in under 2 ms. After the hub
  was away for ten minutes while a turn kept running, 12,659 pieces arrived whole and in
  order within 2 s of its return. The node's own share is 18 to 27 MB and one open file.

### Hub

One always-on service per workspace. It is the only writer of shared state and the only address
a client or an outside agent needs.

- **The record**: projects, outcomes and their parts, items still owed, things, rules, asks,
  roles, places, the queue.
- **Thread index**: one small row for every thread on every node (where, state, model, role,
  title, last line, last sequence number).
- **Transcripts**: the durable copy of every live thread. Nodes are disposable; the hub is not.
- **Scheduler**: timed and event wakes, routines, placement, the queue, leases on claimed
  items, and holding a paused project's work.
- **Accounts and model requests**: every provider account of the workspace, and the one door
  every model request goes through. See "Accounts and model requests" below.
- **Gateways**: clients (sync), nodes, agents (MCP and model requests), channels (iMessage
  first).
- **Judge and rules**: checks an action against the project's gates and the members' rules
  before it happens. The system's own jobs (judging, recall, writing down speech, naming
  threads) are roles of the workspace, each with a model.

**How it is built.** One program, `pill-hub`. A single writer owns the record and forces each
commit to disk before the caller is answered, because the hub acts on the answer.
Transcripts are a store of their own beside the record. Pieces are written in groups (every
50 ms unless set), and a piece is acknowledged to its node only when its group is on disk.
Repeats are dropped. A gap is never papered over: the hub drops the node's connection so the
node sends again, at most twice for a thread, and if the piece still does not come it marks
the thread, posts a notice and leaves the later pieces with the node until it does. One node
is dropped for gaps at most four times in five minutes, over all its threads; past that, a
gap is marked at once and the connection stays up. These counts start over when the hub
restarts, but a marked gap stays marked, so it is not tried again. Nothing is sent to a node
before the write it depends on
is safe. Live text is different: it goes out to the clients that have the thread on screen
as it arrives, ahead of the write, since the node still holds whatever the hub has not
acknowledged. Commands come in through one local socket, which MCP and the CLI sit on; a
caller is checked there by who owns the socket and by the key or token it shows. With no
judge yet, whatever a program asks leave for becomes an ask for a person.

On one computer with nothing else, the hub starts its own node (two programs, since the engine
and the record link different versions of SQLite; one command, one service, one update) and
the client talks to the hub on localhost. Adding a second machine means starting a node
there and pairing it.

### Clients

A rule of the interface: a fixed set of options gets a control (a model, an effort, a switch,
an order); anything open-ended (a new rule, routine, role, channel rule) is made by asking.
Its `Add` opens a new discussion with Hive (or a new thread outside
projects) with the request begun in the composer, and the agent answers with a `change` ask
that makes it when accepted. No form tries to hold what a sentence says better.

Where pill.dev writes the request itself (an agent brief: a connector to build, OpenCode's
config to edit, a playbook to change), it is one shared part: the new thread opens with the
brief in the thread itself as its first message, not yet sent, readable in full, with the model
picker under it set to the workspace's default model and effort for such work; the person
may change either, and nothing runs until they press Start. The same is true of every part
of the interface: one design per job (one model picker, one switch, one ask, one helper,
one place picker, one search window), used everywhere that job appears.

The workspace has a default model and effort, set in System; a new thread outside projects,
an agent brief and a new project's roles start from it.

**Where settings live.** Two homes, never mixed. Everything system-wide opens from the
bottom left of the sidebar (the workspace's name) as one modal, a sheet on a phone: System,
Rules, Memory, Playbooks, Accounts, Harnesses, Places, Connections, Channels, Devices. A
project's settings are a page in the project, from its menu, with its roles and its own
rules as parts of it. The sidebar itself holds Home (at its top; the logo goes there too),
projects and their discussions, threads, and what runs by itself; no settings.

**Health.** One mark at the bottom left of the sidebar says whether the system is well, and
opens three parts: **Recall** (how far it is behind the running transcripts, and whether it is
answering), **Harnesses** (each added harness working or not, and its provider's errors in the
last hour), **Places** (each hub and node up, or away since when). The mark is quiet when all
is well and takes the fault colour only for a fault, with the fault named beside it in a few words. The hub works it out and sends it as one
small row of the feed.

One web client. On the desktop and on iOS it runs in a thin shell over the system web view
(no bundled browser, no Node process). Each client keeps its own copy of what it shows and draws
only from that copy.

## The record

The record needs things a merge-anything document cannot give: one agent claims an item and the
others see it taken; two items on the same thing merge or queue; the queue has one order. So
the hub is authoritative and serializes writes.

- **Commands in, events out.** Every change is a command with a caller-chosen id (so a retry is
  harmless), an actor, and optional preconditions. The hub validates it, appends events and
  updates the tables in one transaction, and returns the new revision.
- **One writer per workspace**, group-committed every few milliseconds. Readers never block it.
- **Storage**: SQLite in WAL mode, one database per workspace, behind a `RecordStore` trait.
  A busy real project's volume (4,500 items in three weeks) is small for it. A server database can sit behind
  the same trait if a hosted, many-workspace deployment needs it. Not built now.
- **Revisions**: one increasing number per workspace. Every row carries the revision that last
  changed it. This is what clients sync on.
- **One command set, three faces.** The interface, MCP and the CLI call the same commands. The
  command list lives in one crate; the MCP tools, the TypeScript client and the CLI are
  generated from it. A feature that exists in the interface but not in MCP cannot be written.

Main tables: `projects`, `outcomes` (a parent makes it a part; rank is a sortable key),
`items` (holder, what closes it, what it waits on, round, state), `things` and `item_things`
(kind, source, normalized key), `rules`, `asks`, `roles`, `threads`, `wakes`, `places`,
`queue`, `pages`, `notes`, `members`, `devices`, plus `events` as the append-only history.

Rules the hub enforces, because no single agent can:

- **Claim**: an item is held by one holder. A thread claims with a lease; the lease renews while
  the thread is alive; when it lapses the item reopens and a wake fires.
- **Same thing, one conversation**: filing an item looks up items on the same thing. The
  outcome is merge, queue behind, or yield, and it is recorded on both.
- **Closing**: an item closes only when its proof arrives. An outcome is done when nothing under
  it is open.
- **Waiting**: an item can wait on a time, an event, another item, or a free place or model.
  Waiting is data in the hub, so nothing polls.

## Threads at scale

A thread is a row in the index and a transcript in the hub. It needs a process only while a
turn runs. That is what lets the count be large: thousands of threads at rest cost disk, and
the number running at once is set by the nodes.

States: `running` (a process on a node), `warm` (process alive, idle), `asleep` (no process;
resumes from the harness's own session), `queued` (wants a turn, waiting for a place or model),
`parked` (its box is stopped).

**A turn**: a message, a wake or an agent's request asks for a turn. If the thread is warm it
goes straight to its node. Otherwise the scheduler picks a place (the project's switches and
order, then the owner's rule, then the first place with room), admits it against the place's
and the model's limits, or queues it. Queue order: fair across projects, then outcome rank,
then age; a thread a person is waiting on goes first. A queued thread holds nothing.

**Moving**: a thread continues on another place by handoff: a new segment starts there with a
handoff note and a pointer to the earlier transcript. The index row stays the same thread.

**Transcripts**: an append-only list of entries per thread. The kinds are: messages
and replies, thinking, one entry per action with its state, what a turn
changed, pages shown inline, helpers, asks, notices, and the entries that mark what happened to
the thread itself (compaction, handoff, status). Streaming text and thinking are appended to
the open block and coalesced on the node at about 50 ms. (Measured: the engine's own
transcript watch passes streamed text on every 120 ms, so 50 ms needs the node to read the
stream before that watch does.) An action's output is stored beside
the transcript and fetched when someone opens it. The hub stores settled blocks and fans live
deltas out from memory. Storage sits behind a `TranscriptStore` trait: one SQLite file to
start, split by thread when one writer is not enough.

**Past sessions** (what a person did in an agent program before, or anywhere else) are a
`source`: a folder on a node, indexed where it lies by the node that has the files. Every
session in it goes to the hub whole: its row, then all its entries, a long one in parts, and
after a change only what was added (a session being written to at most every 3 s). The hub
keeps them in its own store and indexes all they say, so search, memory, recall and reading a
session run on the hub and go on when the node is away; only a session the hub does not hold
whole yet is read from its node. The person's files are never copied as files: the hub keeps
the entries, each long part cut at 256 KiB, and an entry still over 1 MiB as a note that says
so. Setup offers two kinds. What this machine's node
finds: each agent program's own folder of sessions, read by that program's entry, so no
program is named in the product (but for one part, `session_roots.rs` in the node: where the
hub offers `onboarding_memory_import`, it knows the other folders a few programs' sessions are
in, a second home or one an app like Orca keeps). And a folder in pill.dev's open session format
(`sessions-format.md`), into which any history can be written; the same document carries a
prompt a person can hand to an agent to do the writing. Both can be added later too. A past
session is for Memory only: it is found by search (`recall.search`) and by a question about
past work, and opens to be read (`recall.read`). It is never continued as a thread, and the
person's own file is never written to. Past sessions are not rows of the thread index, so
tens of thousands of them cost a client nothing. Measured on 18 Nov: 10,000 sessions of
either real program are listed (folder, first message, title) in under 0.7 s. Built and
measured on 19 Nov: the node keeps its own index of each source (a harness's layout of its
sessions is data in the harness's settings, so no harness is named in code), indexes 10,000
sessions in 0.6 to 1.6 s, and sends a changed session's row to the hub in about 50 ms. A cold
disk (19 Nov): 100,000 sessions (4.5 GB) indexed in 22 s, 65 MB of node memory, a 133 MB
index; a change to one session reaches the hub in about 40 ms however large the folder.

An older node could make a thread that went on from a copy of a past session. None is made
now. What such a node kept of them (the `continued` rows of its `sessions.sqlite3`) is only
looked after until those threads are removed, and left out of the index. A copy the node
placed as a file (in the harness's folder of sessions, or in the thread's folder) is put back
for the thread's turns and taken away when the thread is archived or removed. A copy the
harness took into its own store by its own command stays there when the thread is archived,
and is taken out only when the thread is removed, where the harness has a command for it.

Setup asks a node what it has: each supported harness, installed or not, its version, and
its own folder of sessions counted (not indexed) in under a second. A harness is installed by
its own published command, which is data in its settings; on a clean box each of the three
installed in 8 to 12 s.

**Live load**: the hub streams a thread's deltas only to clients that have it on screen. For
every other thread it updates the index row at most once a second and sends index changes to
clients in 100 ms batches. So 300 running threads cost a client about ten small frames a
second, not 300 streams.

## Hive, discussions and threads

In a project a person talks to **Hive**. It is a role like any other (a model, a program,
what it may do), and it is not one thread: every discussion in a project is with Hive, as
many at once as the person opens. A discussion is named from its first message, as a thread
is, and the person or Hive may rename it. In each one Hive works from everything the project
has: its files, its memory, its past discussions and its threads. Recall keeps up with running
work within seconds, so Hive sees every session that is working now; when it needs a session
closer than that (one it is steering or waiting on) it reads that session's transcript as it
is written. A project starts with Hive and a **workhorse** and nothing else; other roles are
made as the project goes. Making a project: its name, Hive's model and the workhorse's model,
and then Hive opens the first discussion by asking what the project is for, and says that
roles such as a writer or a reviewer can be added by asking.

Setting up pill.dev needs a place, a harness (from the supported list: Claude Code, Codex,
OpenCode) and an account. After that a person starts a thread or makes a project; nothing
about roles is asked at setup.

A thread inside a project is called a **discussion**; outside any project it is a **thread**.
They are the same row and the same machinery: asks, things owed, pages, routines, the queue,
search. The two words tell a person where they are. A thread with no project is not a lesser
thing waiting to be filed: nothing in the product needs a project, no screen describes such
a thread by what it lacks, and no agent moves one into a project.

A discussion does not have to lead to an outcome. What Hive does with what a person says in
one, in this order:

1. **It is about an outcome that exists.** Hive reads the outcome (its statement, what is
   owed, what is stuck) and answers. Nothing is filed.
2. **It is new work that belongs under an outcome that exists.** Hive files it there without
   asking and says so in the discussion in one line that names the outcome, so the person
   can move it or drop it.
3. **It is small**: a report, a dashboard, a question, one change. Hive does it in the
   discussion. No outcome is made, and anything still owed is owed by the discussion.
4. **It is large or has stages**: many things owed, several roles, days of work, something
   to check before the next part. Hive offers an outcome, with a title and a first
   statement, and makes it only if the person accepts. If they decline, the work goes on in
   the discussion and it is not offered again for that work.

So an outcome exists only because a person said yes to it. Its parts are Hive's to make. An
outcome has no target date and Hive forecasts none.

**Nobody picks a role.** A thread outside projects has no role: the person picks its model,
its effort and its place, or takes what is set. In a project the person always talks to
Hive, and Hive's model is set once, on the roles. Every other role's work in a project is
started by Hive. A person can open that work and say something in it, but never chooses who
does it.

A discussion stays with Hive. Hive is the head of every discussion and the project's
coordinator: it reads and understands what is relevant (past sessions, memory, files, the
sessions running now), decides for the other agents, talks to the person, and is the only one
that raises an ask to them. Whether something goes to the person is Hive's decision, except
where the person's own rules say `ask me first`: those always reach the person, raised by
Hive.

The work is done by subagents. Any agent may start subagents of any role of the project,
Hive and workhorses alike (a workhorse may start a reviewer or a tester), within the rule that
a subagent may do no more than the agent that started it, except Hive's. Subagents run inside
the discussion or under an outcome; in the discussion they show as helpers, each with its
state, nested under whoever started them, and their results come back up to Hive, which
answers. A workhorse does what Hive says and leaves the decisions to Hive: when it needs one,
or needs the person, it asks Hive, not the person. The person can open a subagent to watch it
or say something to it, but the discussion's composer always speaks to Hive.

Hive is one of many: each discussion has its own Hive thread, and Hive is also called on by
agents. So every Hive thread sees what the others are doing (their discussions' subjects,
what they have started, what they hold) and works with that: it does not start what another is
already doing, and it hands over to the Hive thread that owns a piece of work rather than
duplicating it. One coordinating mind, many threads.

## Sync: why switching is instant

The client never waits for the network to draw. It reads from its own copy; the network only
keeps that copy current.

- **Always on the device**: every project, outcome and part, every open item's row, every ask,
  the whole thread index, rules, places and the queue. For 10,000 threads and 5,000 open items
  this is a few megabytes.
- **Kept warm**: the last screenful of every thread that has an ask, every project's Hive, threads
  the person opened in the last day, and the busiest threads in the current project. The hub
  pushes these as they change.
- **On demand**: older transcript pages, closed items, search. One request each, then cached.
  A thread never opened on this device paints its header from the index at once and its
  last screenful in one round trip.
- **Protocol**: one WebSocket, binary frames. The client says the last revision it has per
  collection; the hub sends row changes since then, then live changes. Thread views subscribe
  and unsubscribe as they enter and leave the screen.
- **Writes**: applied to the local copy at once and sent as commands; the hub's answer confirms
  or corrects. Offline, commands wait in a queue on the device.
- **Storage on the device**: a normalized store in a worker, saved to the browser's database.
  The interface reads through fine-grained subscriptions, so one changed row repaints one row.
- **Long threads**: block-level virtual list with remembered heights; only what is on screen
  exists in the page.

**How the feed is built.** A crate of its own, `pill-sync`, which the hub hands each client
connection to; the frames are defined in `pill/crates/proto/src/client.rs`. A frame is one
JSON object behind two bytes (a version, and flags), deflated when it is 512 bytes or more: a
browser reads that with what it ships, and rows keep the one shape commands already have. The
feed keeps its own copy of the rows in memory and reads the record once for each batch, not
once for each client, so fifty clients cost what one does.
A client too far behind is answered from that copy, then from the record, then sent the
collections whole. Kept warm is bounded at 64 threads for a client (24 with asks, 16 Hive
threads, 16 opened in the last day, 8 busiest in the project on screen), and their new
pieces go at most once a second. A screenful is a thread's last 400 stored pieces or 64 KiB.
Streamed text of one block is joined on the wire. What an action was given and returned is
never pushed: it is asked for. A client that takes nothing for 2 s, or whose queue fills,
has its live frames dropped and is caught up again when it reads; nobody else waits for it.
Commands from one client are applied one at a time in the order sent, and a repeat of an id
gets the first answer. The exception is `channel.pair_finish`: it changes nothing and may be
held up to 20 s for a pairing claim, so it is answered on a lane of its own, and a held one
never holds up the rest. It sees what earlier commands did only once they are answered, so a
client asks it only after `channel.pair_start` has answered.

**Why not the engine's own sync.** The engine can sync a thread as one merge-anything document
through upstream's hosted service. We do not use it, for four reasons found in the code: a
thread's document loads whole or not at all and reaches tens of megabytes, so it cannot give
the windows that instant switching needs; there is no browser client for it; running the
service ourselves is unsupported and tied to one cloud's runtime; and upstream is moving to
relaying threads without storing them, where our hub must store them. The cost of this choice:
upstream's phone apps cannot be clients of our hub, and sending while a machine is away is
ours to build (the hub's queue and wakes already do it).

## Coordination

The aim is the least ceremony that still gets everything done. Agents coordinate through the
record and through each other's sessions, not through meetings with Hive.

**The record is the plan.** An outcome's open tasks, who holds each, what proves each done
(`closes_on`) and what each waits on are the plan, written down where every agent and every
screen reads it. Nobody reports status: the record already says it. Claims stop two agents
doing one task; filing the same thing twice joins the first task (`item.file`); waits make
order without anyone watching.

**Agents talk directly.** Any agent may read any session of the project as it is written and
ask it a question. When a workhorse wants to know what another session is doing, or has an
implementation question for it, it reads that session first; if the answer is not there, it
asks that session directly. The question reaches it at its next step (as a steer does, never
cutting a step short), it answers in a line or two, and the answer comes back into the
asker's turn. An asleep session is woken for it. Hive is not in that loop and is not told.
What goes to Hive is only what is Hive's: a decision that changes what the outcome is, who
does what, or the order of work; anything for the person; anything that goes outside.

**Discussions are windows, not queues.** No outcome is kept by a thread. A discussion
the person opens hears only the person, the answers to its own asks and the replies to its own
peer questions. Everything about the project's work (a task closed, stuck or sent back, a wait
resolved, a new report joined, a lease lapsed, an agent's question) is told to a hidden,
one-shot Hive check-in, which reacts and is archived once its turn ends with nothing left in it.
Any discussion, old or new, can answer for or steer any outcome from the shared record, Memory
and the project's pulse, without owning it. Each Hive thread sees a short line per other Hive
thread (its subject, what it has running), read from the index, which costs no model request.

**Wakes are events, batched.** Hive does not poll. The hub gathers what one check-in is told
into one message and gives it to it in one turn. What the hub can settle by rule wakes nobody
(a task closed with its proof, and the next one waiting on it starts).

**Follow-through is filed, not remembered.** Whenever Hive knows something must happen later,
it files that as a task at once, waiting on what it needs: "tell the person who reported it,
once the fix is on dev" is a task held by an agent, waiting on the fix task, that closes when
the message is sent. When the fix closes, the hub wakes it; nobody has to remember. Everything
that goes outside (a reply, a ticket, an update to another team) is a task whose proof is
the thing having happened (the message sent, the ticket's state read back by its
connection), so an outcome is not done while anything it promised is still owed. An outcome
closes only when its last task does, and the person is offered the close.

**Plans change.** The plan is the open tasks, so changing it is changing them: Hive adds,
drops, re-holds or re-orders tasks as facts arrive (the root cause is found; the fix is in
someone else's area; the person now wants it handled another way). What the person says that
should hold next time becomes a rule (their words, as always); what changes this outcome only
changes its tasks. Each change is a line in the outcome's history, so the person sees why the
plan is what it is.

**Playbooks.** A playbook is how this workspace handles one kind of work: a bug report, a
release, a new customer. It is written guidance plus the usual tasks (each with its role,
proof and gate) and the loops in them. Hive starts an outcome from the playbook that fits and
then adapts it: tasks that do not apply are dropped with a reason, new ones added. Playbooks
are made and changed by asking (Hive proposes one with a `change` ask after handling the same
kind of work by hand a few times, or the person asks). Nothing about any one workspace's
playbooks is built in: a customer email or a ticket in a given tracker is a step a workspace
wrote, never a feature.

**Loops.** A loop is a task that goes round until its proof arrives: a workhorse's change and
a reviewer that sends it back until it clears; a test rerun until it passes. Each return is a
new `round` on the same task, with the reason, and the loop is shown as one task with its
round count, not as a pile of tasks. There is no cap on rounds; a loop that stops moving is
stuck like anything else and wakes Hive, in a hidden check-in.

**Routines** start work without anyone typing (a sweep of a chat tool, a weekly report, a
check a task waits on); see "Routines and connections". What a routine finds is filed like
anything else and joins open work on the same thing.

**Asking the person.** When it is not clear who should handle something, Hive asks the person
once, with a choice; answering `always` makes it a rule, so the same question is not asked
again.

## Places and providers

A place is anywhere a node can run. A provider is a local plugin that creates boxes. The
contract is fixed: `Create`, `Reach`, `Run`, `Save`, `Stop`, `Wake`, `Room`, `Delete`. Built
in: a virtual machine on this computer, a container, and boat.dev for cloud boxes. A new
service is a new plugin; the service does not change.

A plugin for another service is made by an agent, not by a form. `Your own connector` opens a
new thread whose first message is the brief: the contract, the service's name, and the steps
to attach. pill.dev ships the primitives the agent builds on: the contract as a typed
interface with a stub to fill in, a conformance test that runs every call against the real
service (a box made, reached, run in, saved, stopped, woken, measured and deleted, with the
caller-chosen id retried once), and an attach step. The agent writes the plugin, asks for the
service's key through the accounts flow (never in the thread), runs the test until it passes,
and raises a `change` ask to attach it. Accepted, the hub installs it (`provider.install`)
and it is offered in `Add place` like a built-in one. A plugin that fails the test cannot be
attached.

The engine gives us none of this. Its cloud boxes are run by upstream's hosted service, not by
the engine, and that service's provider interface is narrower than ours: it cannot report an
address (`Reach`) or capacity (`Room`), saves only as part of stopping, and runs a command only
as one buffered call. So the contract and the life of a box are ours. Three things are taken
from its design: `Create` carries a caller-chosen id so a retry cannot make two boxes; `Wake`
can refuse with a typed reason (data expired, disk too small); and a provider must be able to
list its boxes with their state and usage, so the hub can find boxes nobody owns and show what
each costs. Whether that is a ninth call or part of `Room` is decided when the first two
providers are written.

How a provider keeps a box's contents safe (how often it saves, whether it will stop a box it
has not saved) is the provider's own business, and is not part of this product.

Jobs are ours too. The engine has no command that outlives its thread or runs somewhere else:
its terminals end when it exits, and it never removes a worktree it made. The node runs jobs
and terminals itself, keeps them alive across an engine restart, and removes a thread's
worktree and its `pill/<thread>` branch when the thread is removed (an archived thread keeps
them, since it can be brought back). A worktree whose folder went away while its branch stayed
is made again on that branch.

A thread that edits, started in a folder, gets a worktree of its own there; one whose role only
reads shares the folder. `thread.create` with `worktree: false` has one that edits work in the
folder itself. It is for a folder already set apart for that thread, so it must be named and is
never where its starter works: the folder the starter was given (by any name, or one that holds
it), or the starter's own folder in Pill's state, where its worktree is. Forks and the threads it
starts do not take it. Such a thread never runs in an Isolated VM, which would share the folder in
to be written: the record, the hub and the node each refuse it. Leave to run a command or change a
file there is the member's to give, as it is for a reader, never the Hive's.

The record tells folders apart by their paths alone. A folder inside the starter's is allowed,
because a worktree may be nested there, so a plain subfolder of the starter's checkout is allowed
too; a link that leads to the starter's folder is not seen either. Name neither.

Each place has a limit (`at once`) and a choice when full: queue (the work is held until the
place has room), go to the next place, or queue for a set time and then go. A provider that queues on its own side reports its position through
`Room`. A model has a limit too and uses the same queue.

A box gets only what the project sends with the work: folders (shared with a local machine,
synced to a remote one), chosen credentials (delivered for the life of the box), and
connections it can reach itself. Things that live on the owner's computer stay there; a thread
away hands that step to a subtask here.

## Routines and connections

A routine is anything that starts work without someone typing: a sweep of a chat tool, a
weekly report, a check an item is waiting on. The hub's scheduler runs it. A routine that
reads does so through a connection.

A connection is a way to read from or act on one outside tool: a chat tool, a mailbox, a
tracker. **No connection ships with the product.** A thread makes one when it is first needed,
the way an agent writes any small program, and from then on it belongs to the workspace.

A connection has two parts:

- **A reader**: a plain program that takes settings and a position, and returns what is new
  (each entry with a lasting id, who, when, the text, a link, a kind) and the next position.
  It may use whatever its node carries: a command, a tool server, a skill, or the tool's own
  interface with a stored secret. It can also act (send a message, change a state) when a
  thread is allowed to.
- **A declaration**, written by the same thread: what it can read, and for each the options a
  person may set, with their choices; what kinds of thing and event it reports; what it can
  do; and what it needs to reach the tool (a tool on the node, and its credentials).
  Credentials are whatever the tool takes, declared as fixed kinds the interface knows how to
  draw: a key, a key and a secret, a token, a username and password, an address, any other
  named field (secret or not), a browser sign-in with its authorize address and scopes (the
  hub or the local helper catches the return), or a device code. The thread that writes the
  reader chooses them; the person fills them in once; the hub stores them and tests them with
  the reader's test run before the connection is used.

The interface knows nothing about any tool. It draws a connection's options from its
declaration, so a tool nobody had thought of gets the same screens as the first one. Everything
that is the same for every routine is the hub's and is written once: when it runs, how far it
looks back, quiet hours, where it stopped, the test state, the log of runs, missed and failed
runs, and filing what was read.

A reader runs as a job on a node: the connection's place, by default the node on the hub's own
machine. For each run the hub sends the reader's settings, its position and the credentials it
declared, for that run only; the node runs it in its own folder with nothing else it holds,
cuts it after ten minutes, and returns the entries and the next position, which the hub files.
A connection test is the same run in the test state.

A reader is trusted the way a routine is. A new or changed one runs in the test state first,
and the hub checks what a person cannot see: that ids last from one read to the next, that
reading twice returns nothing twice, and that the position only moves forward. The hub keeps
the connection's credentials and its state, so a failed sign-in shows on every item that waits
on it. A reader that breaks because its tool changed is `broken`, which is a different state
from `sign_in`: one needs a person, the other needs a thread to repair it.

Two cheaper and dearer ways to the same end exist, and Hive chooses: a routine with a
reader costs no model request on a run that finds nothing new; a routine that only starts a
turn ("look at the chat and tell me") needs no reader at all but pays for a model every time.

What keeps routines safe is enforced by the hub, not by each routine: a routine can file
items, post in a thread and set wakes, and nothing else; it never sends anything outside; a
run never sets off another routine; a run is cut after ten minutes. What a routine reads is
filed through the same `item.file` as everything else, so news about a thing that already has
an open item joins that item.

A routine can run in a test state: it reads, records what it would have filed, and files
nothing. That is how one is tried before it is switched on, and how a rule that acts alone is
watched before it is trusted.

## Agents and outside callers

The hub serves MCP. A thread gets a token when it starts that names the thread, its role and
its project, so every tool call has a known caller and scope. Outside agents and the CLI get
their own tokens with their own grants. The engine's own tools stay as they are; the hub's
server and the thread's environment are added to every run through the engine's run hook,
in process, with no patch.

Skills and tool servers belong to the node, not to the workspace. Each node carries its own,
and they are looked after where they live. Each agent program reads its settings from its own
folder, in its own format; the node writes them there before a run, pointing the program at
three things: the node's own skills and tool servers, the hub's MCP server, and the hub for
model requests. So a skill added to a node is available to every thread on that node, whatever
agent program it runs on, and to no thread elsewhere. A box uses whatever skills and tool
servers its image carries. A box that carries none still works: it gets the settings that point
at the hub and nothing more.

**OpenCode's providers and its config.** OpenCode can use any provider, so adding one is
three fixed steps, not a sign-in. The person gives a provider's API address and key (picking a
provider from models.dev fills the address and the request format, or they type their own),
and the key is tested before it is added: it becomes an account in the hub like any other.
Then they choose which of that provider's models to use, from models.dev's list (context,
output, price, reasoning, tool calls shown), or add a custom model by its id and limits. Those
choices are the OpenCode harness's model list in the picker.

Anything more complex (a provider that needs its own options, headers or package, model
variants) is done by asking: `Edit OpenCode's config` opens a thread with an agent briefed on
OpenCode's config and on these rules. The config the agent edits is the workspace's and lives
in the hub, not on any machine, because every node runs OpenCode and none may hold a key. The
agent raises a `change` ask with the before and after; on accepting, the hub checks it against
OpenCode's schema and has one node run it (`opencode models` lists what was meant, one request
answers) before it applies, and keeps every version so one can be put back. Secrets in it are
references to the hub's accounts; a literal key is refused. Before each run the node writes
OpenCode's config from it into pill.dev's own folder for OpenCode (never the person's own
OpenCode config on that machine), with every provider's address pointed at the hub and the
thread's token as its key. The hub's gateway sends each request on to the provider's real
address in the provider's own format, adding the account's key, so a provider no one planned
for works without the gateway knowing its format.

Rules and a role's text are different: they are the workspace's, kept in the record, and reach
every thread wherever it runs. A thread is given only the rules about how to work whose scope
matches its project and role, held to a set size. Standing approvals are read by the judge
when an action comes up and are never put in a thread. What agents work out for themselves is not
kept as rules or as notes of its own: it stays in the transcripts, and recall finds it. Memory
is three things: a question about past work, the questions lately asked of it, and the past
sessions it reads, which the hub holds whole, so memory answers from them with their node
away.

**Memory can be off for a project.** A project's settings have `Memory`, on by default. Off
means three things, all enforced by the hub, not left to the agent: the project's transcripts
are not indexed for recall (what was indexed is dropped, after a change ask that says how
much); a question to memory from anywhere does not find this project's sessions; and the
project's own threads, Hive included, get no memory tool and no recall of other projects. Past
sessions added as sources follow the same switch. Turning it back on indexes from that moment,
or from the start if the member says so. The project's files, rules and its threads' own
transcripts are unaffected: the work goes on, nothing is remembered across it.

**Every setting is a tool.** Settings are not a kind of thing only the interface can change.
Each one, system and project alike (creating a project, naming and renaming, the icon,
pausing, stopping, archiving, asks-you-first, stuck-if-silent, places in order, roles and
their models, rules, memory, what is sent with the work, playbooks, routines, accounts,
harnesses, places, connections, channels, devices, the default model), is a command on the
record with a schema, and the hub's MCP server offers every such command as a tool generated
from the same schema the settings screens are drawn from. So nothing can be set by hand that
an agent cannot set when asked, and a new setting is a tool the day it exists. The caller's
token scopes them: a thread reaches its own project's settings; Hive its project's, and the
system's through a change ask; an outside caller only what its grant names. A change an agent
makes because the member asked for it in that thread applies at once; one it decides on by
itself goes through `Asks you first` like any other action. Secrets (keys, sign-ins) are only
ever references, never values in a call. Every change is kept in the record with who made it
and why, and can be put back.

**Decision models.** Some questions only need deciding, not writing: does this past session
bear on this turn, can Hive answer this ask itself, which role takes this item, is this thread
stuck or just slow, does this need the member now. pill.dev asks those of a decision model
(Jev is the first), which returns a probability per question in under a second, at a fraction
of a cent. Any provider that speaks OpenRouter's decisions standard can be added by base URL
and key reference. The decision model is a workspace setting; without one, a small chat model
answers the same questions.

**Work across projects.** Projects are walls for settings and memory, not for work. Any
thread can message or ask a thread in another project of the workspace, start a Hive
discussion there, or make one of its items wait on an item there: a Marketing task can hold
an Engineering one. Each is an ordinary action in the target project, so it goes through that
project's `Asks you first`, counts in its waits and `behind`, and is kept in the record, under both
projects, with who did it and from where.

The engine has no way to add text to an agent's system prompt. A role's text and the rules in
scope therefore reach the agent as the opening of its thread and through the hub's MCP server.
If that proves too weak, the alternative is a small patch in each provider driver, and those
files change 16 to 20 times a month upstream.

## Accounts and model requests

**One account or one API provider per harness (Dec 2026).** This replaces the pooled
accounts described below. Pools, rotation, ordering, caps, expiry-aware and quota-aware routing,
API fallback and prioritize-to-unlock are gone. A member who wants several accounts runs a
router of their own (9router, cliproxyapi) and adds it as a custom API provider.

- Each harness runs on exactly one of: its own account (Claude Code, Codex, Antigravity), or one
  API provider (any harness that speaks the provider's wire; OpenCode, Pi and others only this
  way). `harness.set_auth` sets it; `Workspace.routing.harnesses` keeps it; `accounts.list`
  reads it back as `harness_auth`. One sign-in per provider: a second is refused.
- **Per-harness models (Dec 2026).** Several harnesses can share one source (an API provider,
  pill-router, or a sign-in) and each turns models on or off for itself alone with
  `harness.set_model` / `harness.set_models` (`enabled: null` goes back to the source's switch).
  `Workspace.routing.harness_models` keeps it as `[harness][source][model] -> on`, the source
  being `account`, `pill_router` or `api:<provider>`; it is left out when empty, so older records
  read as they did. The source's own switch (an account's catalog, pill-router's models) stays
  shared and untouched: a model a harness has no word on goes by it. An account's `models` is
  what its catalog has on plus what a harness routed to it turned on for itself, and the gateway
  withholds from every other harness on it what it has off (`AccountView.withheld`). Routing,
  the picker, Dictation, role checks and system jobs read it through
  `pill_proto::api::harness_allows_model_on_source`. A choice goes with its provider, its
  harness, or pill-router when they are removed or disconnected.
- The hub keeps every API provider's key and base URL. A node gets only the gateway's address
  and the thread's token; the gateway swaps the token for the provider's key and passes the
  request on, counting usage. A sign-in is never sent through the gateway, and there is no Cloud
  Code (cloudcode-pa) proxying.
- On its own account, a harness runs its unmodified client straight against its provider. The
  hub keeps the refresh token and hands the turn's node a grant before each turn and again about
  ten minutes before it lapses (`StartTurn.auth`, `HubFrame::Grant`, `crates/hub/src/grants.rs`):
  Claude Code's `claudeAiOauth` in `$CLAUDE_CONFIG_DIR/.credentials.json` and Codex's
  `$CODEX_HOME/auth.json`, each with the access token alone and an empty refresh token;
  Antigravity's `$GEMINI_HOME/antigravity-acp/acp_token.json` and `settings.json`. The node
  writes them 0600 and atomically, keeps aside whatever sign-in of its own it held, and puts it
  back when a grant is revoked (`crates/node/src/grants.rs`). Its settings drop the gateway's
  variables and files (`HarnessSettings.account`).
- A grant is taken back (`revoked`) when the harness moves to an API provider, its account is
  removed or signed out, or its node runs no turn on it for twelve hours. The hub looks at the
  grants out every minute and at once on `harness.set_auth` or a change to an account. Every
  turn of an account harness not running on a grant carries a revoke first, so a node the hub
  forgot about (it restarted, or the node was away) is still cleared. A turn never waits on a
  renewal unless its token has already lapsed. The node writes a grant only inside that harness's
  own home, and refuses (never overwrites) a credentials file it cannot read as a JSON object.
- Antigravity can run on an account leased from pill-router's pool instead of a sign-in the hub
  keeps. With `PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL` set (`http://` only to loopback, private
  or tailnet hosts) and a key in `PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY` or the hub secret
  `antigravity-grant-broker-key`, every Antigravity turn in account mode (or with nothing set
  up) runs on a lease for its node: `POST /v1/grants/antigravity` with
  `{model, session: "node:<id>", min_validity_secs: 1800, exclude_accounts}`
  (`crates/hub/src/grant_broker.rs`). The runner asks for it off its loop (`Msg::Leased`), one
  request per node at a time, so a slow router holds up no other thread. Threads on a node share
  its lease while it has 30 minutes left (29 for one just leased), at the same grant version, so
  their processes keep running; a lease the router hands back unchanged keeps its version too.
  The grant's `acp_token.json` holds the access token, its
  `expiry`, an optional `project_id`, and an empty `refresh_token`, `client_id` and
  `client_secret` (`from_authorized_user_info` needs the keys present). No refresh token or
  client secret leaves the router. Each grant names the account `pill-router:<id>` and has a
  version above every earlier one, seeded from the clock. The upkeep never leases again: it only
  takes back a lease whose node is idle or off it, and the next turn leases anew.
  A router that says to wait (429 with `Retry-After`, 503 with no eligible account, a 5xx or no
  answer) holds the turn within the retry budget (`PILL_HUB_RETRY_*`); a refusal (401, a 403
  `model_not_allowed`, `permission_error`/`subscription_refusal`, Google's refusal) refuses it
  with why. Each turn is tagged with the message, account, token, model and session it ran on. A
  turn of that message that fails on a limit or refused token is reported once to
  `POST /v1/grants/antigravity/feedback` with that lease's `account_id` and `access_token`
  (`rate_limited` or `unauthorized`); a stopped turn, or one that ran on no lease, never is.
  Google's 403 `PERMISSION_DENIED`/`TOS_VIOLATION` is reported as `rate_limited` for 86400
  seconds, so the router locks the account. The node's lease is dropped, the report is awaited,
  and the turn is tried again on a new lease with every account it failed on in
  `exclude_accounts`, at most four times at once (`grants::MOST_ROTATIONS`). A broker that cannot
  lease refuses the turn; Antigravity never falls back to a sign-in on the node.
  Antigravity's server reads `acp_token.json` once when its process starts. So before a turn, the
  node ends that thread's Antigravity process if the token it started on differs from the one
  now placed (compared by digest), and the next run resumes the session in a new process
  (`grants::stale_process`). A grant the node renews itself (one with a refresh token) never ends
  it. What a thread's process started on is forgotten when the thread ends or is archived.
  A turn is handed its node's lease as it is while it has 29 minutes left, so a lease that crosses
  30 minutes between the runner's look and the grant is never leased again inline. A lease is
  stamped as used when it is taken, so the upkeep never takes back a fresh lease of an idle node
  before its turn is on it. A turn with no message of the hub's (one the node began itself) is
  never reported.
  At each start the hub tells the record whether a broker is set (`hub.antigravity_broker`).
  With one, the record keeps one sign-in row, `pill-router-antigravity`, marked `leased`, with no
  credential, serving the `gemini-*` models in `providers/google-antigravity.json`. The Claude
  and GPT models that descriptor also lists stay Claude Code's and Codex's, so a model never
  runs in two harnesses because of the lease. Those Gemini models are up and
  `auth_ready`/`could_run` hold for Antigravity like any sign-in's, so the composer offers them
  and Settings shows Antigravity as Via pill-router. Only the hub makes, changes or removes the
  row: a member's sign-in, update, removal or model refresh of it is refused. Switching it or its
  models off, and an id a member gave a model, are kept across starts. It holds no secret. The
  gateway never reads, renews or reads limits of it (`AccountView::leased`), it is never a
  Naming or Memory account, and its turns still lease per node as above. An API provider chosen
  for Antigravity still wins.
  Switched off, it leases nothing: the upkeep takes back every node's lease, and each
  Antigravity turn on its account is refused with why and the node's grant taken back, never
  run on a sign-in of the node's. A leased row with no broker set is refused the same way.
  A Google sign-in the record already held stays while the broker is set, but the leased row
  comes first for Antigravity (`sign_in_of`); that sign-in is Antigravity's again once the
  broker is unset.
  With the broker unset, the next start removes the row as an account removal does, except that
  its models are not pruned: one only it served stays, off with no account, and every role,
  fallback, default and thread naming it is kept. Set again, those models are up at once.
- Removing an API provider leaves the harnesses on it in API mode with no provider: their turns
  are refused until the member picks another provider or the account. Records from before this change
  keep their per-family `api_only` and `oauth_only` choices as harness auth.
- Usage windows and saved resets stay, read and spent for the one account.

The rest of this section describes the earlier pooled design and is kept for its history.

A workspace usually has more than one account with a model provider: several subscriptions,
a key or two. The hub holds all of them, and every model request from every agent program, on
every node and in every box, goes to the hub. Nothing that runs an agent holds a provider
account.

**What the hub holds.** An account is a sign-in or a key with one provider. Its secret stays in
the hub's store, encrypted, and is never sent to a client, a node or a box. Only the hub reads
it: refreshing a sign-in, reading usage and spending a saved reset all happen inside the hub,
never in a second program holding a copy. For each account the hub keeps:

- its state: working, needs signing in again, limited, or switched off, with the cause and the
  time it ends where there is one. A limit can apply to the whole account or to one model.
- which models it can serve, and its plan as the provider names it.
- its limits as windows. A provider reports each as a share used and a reset time, not as an
  amount, and the shares of two accounts on different plans are not comparable. So the hub
  works out what each plan's window is worth from its own record of what was spent against
  it, and pools accounts by that worth. Every figure is shown with its age, and the last good
  reading is kept when a read fails.
- its saved resets, where the provider gives them: what each clears, whether using it also
  restarts the week, when it expires.

How to sign in, how to read usage and what a saved reset does differ by provider, so each
provider is a plugin that reports these in one shape. No provider plugin ships with the
product. Some of what such a plugin reads is not a published interface and can change without
notice; whether to rely on it, and whether a provider's terms allow an account to be used this
way, is the owner's decision for each provider, made knowingly.

**How a request travels.** An agent program is given one address for model requests: the hub.
It sends the request in its provider's own format, with the token its thread was started with,
so the program itself needs no change. The hub knows from the token which thread, role and
project is asking. It picks an account, sends the request on, and streams the answer back as it
arrives.

**How an account is picked.**

- A thread is bound to one account for its whole life, unless that account cannot serve it.
  Providers keep what they have read of a thread, and some of its reasoning, per account, so a
  move costs money and time and can change what the model remembers.
- If the account is locked for a short while, the request waits for it, up to a set time,
  instead of moving.
- If it is locked for long, signed out or switched off, the thread moves to another account
  that serves the same model, between requests and never in the middle of one. The move is an
  entry in the thread. A request is in the middle once any part of its answer has been passed
  to the program; before that the gateway may pick again, within three sends and one move.
- An account speaks one request format. A thread runs in one agent program at a time, so it
  speaks one format at a time and is bound within it. When a fallback puts the thread in
  another program it is bound again, and the handoff entry already says so.
- An address that does not answer is not held against its account. After three failures in a
  row the account is passed over where another can serve, one request every few seconds still
  tries it, and its first answer lifts this. A model is `down` after three in a row of: could
  not connect, cut before an answer, a server error. A slow answer never counts.
- Without a provider plugin a status is read plainly. A refused key: one renewal, then
  `sign_in`. Payment needed (402): a lock on that model only, never the whole account, for
  10 min doubling to 1 h per 402 in a row (a 402 already in flight while the lock is on
  changes nothing); a passing key test lifts it. Too many requests: a lock for the
  time given, or 30 s doubling to 5 min. A server error is the provider's. Any other refusal
  is the request's fault and is never held against the account. A plugin may read more.
- A new thread goes to the account whose unused share is closest to being lost: the most room
  left per hour until its reset. An account at a short limit is skipped. An account whose
  usage is not yet known gets one thread to learn it. An account that is billed by use is
  taken only when no other is left, unless the owner orders them otherwise.
- A model has no limit of its own: roles and places set how much runs at once. A model with
  no usable account is not up, and its state says why (limited until a time, sign-in needed,
  off): its threads fall back as their role says, or wait in the queue.
- The forecast of when the room runs out uses this same picker on a copy of the accounts, so
  it cannot drift from what the hub really does.

**What a person can do, from any client.** Add an account, sign one in again, switch one off,
set the order, remove one. The same screen shows every account's usage, when each limit
resets, and how long the pooled room will last at the present rate.

Signing in takes one of three shapes, and a provider's plugin says which it supports:

- **Paste**: the hub gives a link; the person signs in on any device and pastes back the code
  or address the provider shows. Works from a phone.
- **Device code**: the person enters a short code on the provider's site; the hub waits.
  Nothing to paste.
- **Local return**: the provider sends the browser back to a fixed address on the machine the
  browser is on. A small helper on that machine, a node or the desktop shell, catches it and
  passes the result to the hub. A phone cannot do this one.

A sign-in in progress is a short-lived row, so it can be started on one device and finished on
another. When an account needs signing in again the hub raises one ask, not one per thread;
the ask carries the shape to use and withdraws itself when the account is back.

Two things are both loosely called a reset, and they are kept apart. A **saved reset** is
something the provider grants: spending one clears a window, and depending on the provider
the week either keeps its old end or starts again from that moment, which changes what it is
worth. Spending is a command a member gives, sent so that a retry cannot spend twice; the hub
can say when it would be best spent, and can be told to spend it then by itself. A **warm-up**
is a tiny request sent just after a window ends so the next one starts early; it is optional
and off unless asked for.

**What the hub records.** For each request: its thread, role, project, account and model, the
counts by kind, what it would have cost, its status, where an error came from, how many
attempts it took, and how long it waited and ran. Never the text of a request or an answer
(the transcript is the record of what was said), never a credential, and no log without a
stated size and age at which it is cut. A member can turn on keeping the text for one thread,
for a stated time, to find a fault.

**Agent programs.** The hub also decides which agent programs the workspace runs and at which
version, and delivers them to every node and box. A node installs what it is told and reports
what it has. An update is a change the owner makes once, in one place, and can undo. Which
program runs a thread follows from its role: a model is run by a program that has a name for
it, and the role names the program where more than one could. A program brings its own
picture, and a client shows that picture wherever it shows which program a thread runs in.
Each program has one table of settings the node writes before a run: the hub's address,
the thread's token as its key, how long to wait, the names of the models, and its own
telemetry and self-update switched off. An agent program can also hold a sign-in of its own in its home
folder. The node checks before each run that none is present or in use, and has a self-test
that reports any request a program sends to a provider directly.

Measured with two real programs, neither ever signed in: each completes a turn with only an
address and a key. But one address takes more than the address. One program makes side calls
to its vendor, and a second model request each session to name it, until one switch turns both
off. The engine checks two outside hosts for newer versions of the programs, which the hub
makes pointless by delivering them. The other program fetches a list from a code host. None
of this is needed for a turn: with everything but the one address blocked, both programs
still answered. So the settings table carries those switches, and the node blocks the rest.
A thread is always created with a title, because otherwise the engine spends a second run
naming it, and for one program asks for a model by a name of its own choosing, which fails for
a minute and a half where that name is not served.

**What the gateway must do.** A program that sits between an agent and a model fails in its
own ways. These are requirements, each tested:

- A request's deadline is kept by something that does not depend on the loop carrying the
  data. A stuck worker is noticed from outside, restarted, and its connections closed.
- Every loop that reads a stream looks at the clock itself, gives way to others, and holds a
  bounded amount. Nothing waits for an unbounded opening part of a stream before passing it on.
- Nothing is written to disk in step with a request. Usage is written in batches and counted
  elsewhere.
- Time is measured from the moment a connection is accepted, with the wait before work began
  recorded apart.
- A slow answer is not retried and does not lock an account. When the caller leaves,
  everything for that request stops. Retries and moves have a budget.
- An error says where it came from, the hub or the provider, and a provider's error passes
  through unchanged. A fault in a request is not held against the account. "No room" is never
  answered as "not found": a short lock waits, a long one answers "try again after".
- Waiting times form one chain: the agent program waits longer than the hub, and the hub
  longer than the provider. During a long silence the hub sends something to keep the line
  open, and the thread shows that an answer is arriving and how much so far.
- Liveness is answered off the data path, within every caller's own deadline.
- One refresh of a sign-in runs at a time, and a result never overwrites a newer one.
- The gateway is its own process or loop, apart from everything else the hub does, and can be
  restarted without a thread losing its account.
- Every request carries a token, and it is checked on every address the hub listens on, its
  own machine's included. The hub listens only where the owner set it to.

**How it is built.** The gateway is a program of its own, `pill-gateway`, that the hub starts
and restarts. It asks the hub for six things and keeps nothing else: whose token this is; the
accounts, and which one a thread is bound to; an account's credential and its renewal; a
secret by name; somewhere to report a model's state and that an answer is arriving; somewhere
to write its records in batches. It listens only on the addresses it is given and checks the
token on each, liveness included, which has a token of its own. A thread's token is good for
model requests only while the hub has a turn open for that thread, so a program that wakes by
itself between turns is refused and its processes can stay warm. One bounded exception: for 60
seconds after a turn ends cleanly (`POST_TURN_SIDE_GRACE_MS`), the hub says the token is in its
post-turn grace (`Whose::SideGrace`), and the gateway serves it a request beside the turn alone
(`Route::Side`: Codex's `/v1/responses/compact`, a count of tokens), so a harness compacting in
the background as its turn ends is not refused. Every other request in the grace is refused
`401 turn_closed`, as between turns. The grace ends at once when the thread is ended, parked
or held, when a new turn opens, and never begins after a turn the hub refused, stopped or cut.
It reaches a linked gateway only where both ends speak the link feature `side_grace`; one that
does not is told the thread is closed, and the gateway never remembers the grace, asking the
hub again each time. It speaks plain HTTP/1.1 and
leaves TLS to the hub's edge. A request goes on as the program sent it, with three things
changed: the key, the model's name at that provider, and one header that asks for the answer
unpacked so its sizes can be read. Every request is recorded once, refused ones too: thread,
account, model, sizes, times and how it ended, never the text.

The gateway and the rest of the hub talk over one local socket. The gateway keeps in memory
the tokens, accounts and bindings it has been told, and the hub keeps them fresh, so a request
waits on the hub only the first time a token is seen. The rest of the hub can therefore
restart without cutting a model's answer: while it is away the gateway goes on serving the
threads it knows, holds its records in a bounded queue, makes no new binding, and answers a
token it has never seen with "try again", never with a refusal.

The hub listens on that socket and the gateway connects. A thread's first request asks the
hub one question, whose answer carries the thread's binding; a later request asks none. An
account's credential is a second question, once for each account, because a secret crosses
only when it is needed. A binding is made in the gateway and told to the hub afterwards, so
the hub is on the path of a first request once and not twice. A hub that is there but has
not answered in 2 s is treated as away. While it is away the gateway holds up to 65,536
records and counts any it drops; when it is back the gateway says what it holds, sends what
it queued, and takes the hub's word on every token.

**Provider descriptors.** What the hub knows of a provider is data, not code: one JSON file per
provider in `providers/` (Claude, Codex, Google Antigravity), built into the hub and
overridden by a file of the same name in `<hub data>/providers/` or in `PILL_HUB_PROVIDERS_DIR`.
A descriptor gives the format, the address, the OAuth client and its token endpoint (which also
make the list of hosts a sign-in may be renewed at, besides `PILL_HUB_TOKEN_HOSTS`), how a
pasted auth file is read, how limits are read, the models and the plans with their worth. No
descriptor file holds a client secret: one whose file has none is given it at load from
`PILL_HUB_<ID>_CLIENT_SECRET` (the id upper-cased, dashes as underscores; Antigravity's is
`PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET`), the hub's environment first (an empty value is
none), else the value the hub was built with (`option_env!`; official builds have it, and
`build-release.sh` refuses a release without it). A hub with neither cannot sign a new account of
that provider in; sign-ins it holds keep the client they were made with. The hub takes these
variables out of what its node and the node's children inherit. The
`providers.list` read shows them without any client's id or secret.

**Google subscriptions.** Antigravity is signed in by the hub itself (Gemini CLI is no longer
supported: a descriptor of it is left out, and at each start the hub drops its `acp.gemini`
harness, its sign-ins and what names them, taking a wait on such a sign-in off its work with
the reason): OAuth with
PKCE, the flow kept in the encrypted store under `signin:<account>` until it ends. The member
opens the link (`SignInLink`) and pastes back the address the browser landed on, or a helper
catches it; the `state`, a single code or error, and Google's issuer are checked. The person is
kept only as a SHA-256 of the provider and Google's id for them, so one person is signed in once
per provider; their email is never read out. The account's Cloud Code project is then found
(`loadCodeAssist`, onboarding waited for at most twice, never made up) and kept with the sign-in.
Requests in the Gemini API's format go to Cloud Code's `v1internal` endpoints: the gateway adds
the envelope (`model`, `project`, `request`) as bytes around the body, sends the provider's own
client's identity headers and nothing else of it, and takes the envelope off the answer event by
event. Limits are read every 5 minutes by the hub (`retrieveUserQuota`, Antigravity's model
summaries), and sooner when the gateway says a "try later" came while the windows looked free.
A third 429 within a minute while the windows say there is room locks the account for 15
minutes. A 403 that refuses the project limits the account for 10 minutes and the hub looks for
the project again, at most hourly. Sign-ins due to lapse within 30 minutes are renewed ahead,
every 5 minutes.

**What is left out on purpose.** Choosing a model by asking another model; changing a request
to save words; providers reached by driving a browser. And presenting a request as coming
from a provider's own program when it does not: an agent program's requests pass through as
that program sent them.

**What this costs.**

- Every streamed word now passes through the hub. With 300 streams at once the gateway adds
  0.01 to 0.05 ms to the median piece and 1 to 3 ms at the 99th percentile, so the target of
  150 ms from a model's word to the screen is not at risk from this step.
- With 300 threads running, the hub carries a few hundred long streams at once. 300 take about
  52 MiB, 1,244 open files and an eighth of one processor; 1,000 take about 135 MiB and a
  third of a processor. The usual limit of 1,024 open files is too low for that, so the
  gateway raises its own when it starts.
- When the hub is down, no thread anywhere gets a model's answer. A node used to be able to
  finish its turn alone and catch up later; with accounts in the hub it cannot. The hub is
  already the one part that must be up, and this makes that plainer.
- A provider is described by data here as everywhere: how to sign in, how to read usage, what
  a limit looks like. A new provider, client version or model is a descriptor change.

## Channels

A channel is an adapter in the hub: messages in become thread messages, asks go out and answers
come back. iMessage is the first. Routing rules are per workspace, each with a switch;
"anyone else" off means no reply and no thread. The assistant people talk to in a channel has a
name the owner chooses.

An adapter declares what its channel can do beyond text: send a file, show a card with
controls, ask the other person for something the channel can supply. A thread may use what is
declared and nothing else. Starting a fresh conversation with a contact, by a word from them or
on a schedule, is a channel setting.

## Pages

A page is a web page an agent makes or opens, stored by the hub in versions, shown beside its
thread, with one note layer (type, highlight, draw, voice). A note is an item owed until it is
addressed. An ask is a small page.

A page can also be shown inline in a thread's reply, as tall as its content. Before showing one
the agent checks it: it gets back a picture of the page, the height it needs and any errors.
A page runs apart from the app: it cannot read the app's data, and it opens a link only on the
person's own action.

Agents can work a page as a person would: open it, read what is on it, click, type, and record
what happened. The same tools drive any web page, so checking a site or filling a form needs
no second tool.

## Trust

- A workspace is the boundary. Members have roles; channel contacts are guests of a rule.
- Devices and nodes are paired and hold their own keys. All traffic is encrypted.
- Credentials live in a store on the hub, encrypted with a key in the system keychain. A box
  receives only the ones selected, and they go when the box is deleted.
- Provider accounts are the exception to "selected": they are never handed out at all. A node
  or a box holds only its thread's token for the hub, which stops working when the thread ends
  or the node is unpaired.
- Agents cannot open the hub's own files. Everything they read comes through commands and
  queries. When work truly needs the stored data itself, a member answers an ask and the hub
  hands over a read-only copy.
- No telemetry and no undocumented network calls. Pill's own default update checks and runtime
  downloads are listed in [`SECURITY.md`](../../SECURITY.md); every other call is one the owner
  configured. The engine has no telemetry, analytics or crash reporting. It does make four kinds of
  call nobody asked for, and the node deals with each:

  | Call | When | What the node does |
  | --- | --- | --- |
  | Release check and provider-compatibility list, from upstream's server | 20 s after start, then hourly | Points the engine's server address at the hub, which answers "nothing new" |
  | Hosted model list, from upstream's server | When models are listed | Off once the address is not upstream's |
  | Update probes for each agent program (package registries, vendor sites) | At start, then every 6 hours | Sets each one's update policy to off; updates become a visible setting of the place |
  | A model run to title each new thread, on the owner's provider account | Once per thread | No switch exists. The node sets the title itself; if the engine still runs it, this is a patch or a request upstream **(measure)** |

  Everything else the engine can call (account usage, pull request lookups, plugin installs)
  happens only when asked, and the node does not ask unless a person or an agent does.

## The fork

- Upstream's tree stays as it is. Our code lives in `pill/`. Patches to upstream files are
  tracked by the maintainers, each with its reason, and kept as few as possible.
- `main` is ours: upstream plus `pill/`. Upstream is the git remote `upstream` and is merged
  into `main` weekly. Our remote is `origin`.
- Upstream's GitHub workflows stay in the tree but Actions are switched off on our repository,
  so their release and deploy jobs never run for us. Our own checks will live under `pill/`.
- No patch to an upstream file is needed for a first version, as long as the node is our own
  binary that links the engine.
- Upstream moves fast: 1,337 commits in the 30 days to 17 Nov 2026, with 50 to 74 a month in
  each of the engine's four largest files. Its wire types only ever gain fields, and a second
  upstream interface depends on them, so they are the stable surface. Its Rust API is not
  stable. So every call the node makes into the engine goes through one small module of ours;
  a weekly merge can then break that module and nothing else.
- The node is its own small binary crate over the engine library. Measured: it builds from
  514 crates with no interface library, against 903 for upstream's engine binary, and comes to
  73 MB. It must also answer the `mcp` subcommand, which is how the engine's own tools reach an
  agent.
- Licences to carry in our notices: MIT for the code, CC BY for the icon set, OFL and GUST for
  the fonts, an Apache notice for one adapted provider driver, and Zlib for one small hashing
  crate that the SQLite binding brings in. Our own crates take only MIT, Apache-2.0 and Zlib
  dependencies.

## Layout

```
pill/
  crates/
    proto/      commands, events, rows, wire frames; generates MCP tools, TS types, CLI
    record/     the record: validation, reducers, SQLite store, change feed
    hub/        gateways (client, node, MCP, model requests, channels), accounts, scheduler,
                queue, judge, transcripts
    gateway/    the gateway for model requests, a program of its own, and its link to the hub
    sync/       the feed to clients: rows since a revision, live changes, a thread's pieces
    node/       node agent: drives the engine, sequences and uploads events, jobs, files.
                A workspace of its own: the engine and the record link different SQLite
                versions, and one workspace can link only one
    providers/  plugin host and the built-in providers
    cli/        `pill`: up, hub, node, pair, status, and every command
    sim/        load simulator: fake nodes and clients for the scale gates
  client/       the web client: sync engine, local store, screens
  shells/       desktop and iOS wrappers over the system web view
  docs/
```

Rust for hub and node (shared types with the engine, one runtime). TypeScript for the client.

## Build order

1. **Foundation.** Engine runs with no interface; measured. Node agent drives it; a Claude
   thread starts a Codex subagent. `proto`, `record` and a hub that accepts one node.
2. **Sync and the thread screen.** Client sync engine and local store; rail, project column,
   thread view on web, iPad and desktop. Gate: switching under 100 ms with 10,000 threads
   loaded from the simulator.
3. **The record in use.** Outcomes, items, asks, rules, Hive; their MCP tools; Needs you
   and the "since" view. Gate: the simulator replays a project of that size.
4. **Places.** Provider host, local virtual machine, queue, a second machine.
5. **Pages, channels, voice, memory sources.**
6. **Three workspaces** (software, documents, a campaign) as the generality test; an agent
   carries a real project across through MCP.

The simulator comes in step 1 and every later step runs against it.

## Asked of the engine

Changes to upstream files that would each remove a guess or a cost. None is made: every one
is the owner's to decide, and each that is made is recorded with its reason.

| Change | What it removes |
| --- | --- |
| Make whether a turn is still to be brought back readable from outside | The node waits 3 s after a crash to learn that a turn never began |
| A program's installed version in the engine's list of programs | The node finds the version out by itself |
| A mark on a question that says it is leave to act | The node reads it from the question's wording |
| What a tool call returned, for calls other than commands | A refused call shows as failed with no reason unless the node adds it |
| An entry for a compaction, with its summary | The node infers one from a fall in context use and has no summary |

A switch that leaves a cut turn cut was on this list. It is off it: the node gets the same
with the engine's own marker for a stopped turn.

## Settled by the code studies

1. The engine runs with no interface and no account, and our binary can link it and drive it.
2. It has no ordered, complete, resumable stream; the node builds one from two.
3. Our MCP server and environment are added to every run with no patch. Role text is not.
4. Its cloud box design is a hosted service with a narrower interface; the contract is ours.
5. Its unasked network calls are four, each dealt with above. It has no telemetry.
6. Its own sync is not used; the hub's log is what clients sync.

## Measured (17 Nov 2026, release build, on a server box, with a stand-in agent)

| What | Result |
| --- | --- |
| Engine with no interface, empty: ready, memory | 30 to 40 ms, 36 MB |
| The engine's own cost for 1, 10 and 50 turns running at once | 45, 54 and 88 MB; 0.3, 1.2 and 5.4% of one core |
| 1,000 threads at rest in one engine: ready, memory | about 100 ms, 75 MB |
| 5,000 threads at rest in one engine: ready, memory | 0.6 to 0.8 s, 222 MB |
| Filling one engine to 5,000 threads | memory peaked at 1.5 GB and creating a thread became ten times slower |
| Crash in the middle of a turn | thread kept, turn marked cut short and run again |
| Crash within a second of a write | the write is lost; safe from about 1.1 s |
| Upstream's engine tests | 1,620 of 1,622 pass; the two that failed pass when run alone |

So the engine itself is cheap, and threads at rest cost about 45 KB of memory each. What a
live thread costs is the agent program beside it, measured next. A node should not let one
engine grow past a few thousand threads without measuring further.

## Measured with the real agent programs (17 Nov 2026, on server boxes, through the owner's present router)

| What | Result |
| --- | --- |
| Two programs, never signed in, pointed at one address | each completes a turn; first word after 2.2 s and 2.7 s |
| A Claude Code thread starting a Codex helper, and the reverse | works; the helper's end reaches its parent with no help; the answer arrives twice |
| What an idle live thread holds of its own | about 120 MB (Claude Code), about 33 MB (Codex); the engine adds about 6 open files |
| 20 live threads, ten of each | 2.66 GB at the peak, 1.53 GB idle, no swap |
| An idle thread whose processes the engine ended | memory and open files back where they started |
| Stopping the engine | about 1.2 s per live thread: 23.7 s at 20 |
| What the engine adds to a streamed word | under 0.3 s to the first; then text every 120 ms |
| Everything but the one address blocked | both programs still complete a turn |
| A thread created with a title | the engine makes no request to name it |
| A thread created without one | twice the requests for one program; 90 s of failed requests for the other |

By memory alone a 16 GB box would hold on the order of 130 idle Claude Code threads or 480 idle
Codex threads. That is arithmetic from 20, not a measurement, and every thread here gave one
short answer.

## Measured: the gateway (18 Nov 2026, on a server box, over loopback)

| What | Result |
| --- | --- |
| 300 streams at once, 6,000 pieces a second | adds 0.01 to 0.05 ms to the median piece, 0.06 to 0.55 ms at the 90th percentile, 1.1 to 3.2 ms at the 99th |
| The first word | adds 0.07 to 0.12 ms at the median on an open connection, 0.12 to 0.43 ms on a new one |
| The process with 300 streams | 52 MiB (15 idle), 1,244 open files (4 a stream), 14 threads, 0.13 of one processor |
| 1,000 streams | 130 to 139 MiB, 4,044 open files, about a third of a processor, every answer whole |
| Both real programs through it, each holding only a thread's token | each completes a turn, and its answer arrives as it does with no gateway: piece by piece for one, in groups about 110 ms apart for the other |
| An address that refuses connections and then returns | every caller is told within 250 ms that the provider could not be reached; nothing is held against the account; the first request after it returns is answered, with nothing restarted |
| The gateway killed and started again | every thread has the account it had |
| The same 300 streams with the link to the hub | one question over the link takes 12 to 14 millionths of a second; in whole runs what it adds cannot be told from the spread between runs; 4 more open files and no more threads |
| Open files, after one handle to each socket | 644 at 300 streams and 2,044 at 1,000 (they were 1,244 and 4,044) |
| 300 streams for 30 minutes through the gateway and the link | 54,000 answers and none failed; every record reached the hub; open files and threads did not move; memory went from 48.6 to 56.9 MiB |
| A provider reached over TLS | works, with a certificate made in the test |
| 300 streams for two hours through the gateway and the link | 216,000 answers; in-use memory 45.7 MiB at 10 minutes and 46.1 MiB at the end, about 2 bytes a request; open files 649 throughout; every record reached the hub. With the allocator's per-thread caches off, 28.0 MiB flat over 864,000 requests: the small creep is those caches, not a leak |
| A record kept across a crash | every record has an id from the gateway; the hub drops one it has applied; records not yet sent wait in a bounded spool and are sent once when the gateway is back, or it says how many were lost |

On a quieter server (one-minute load under 8), 18 Nov: at 300 streams a later piece gains
0.011 to 0.017 ms at the median, 0.016 to 0.045 ms at the 90th percentile and 0.5 to 1.4 ms at
the 99th; at 1,000 streams 0.004 to 0.007, 0.010 to 0.020 and 0.1 to 1.3 ms. The link to the
hub adds under 0.005 ms. Two allocator arenas hold the gateway 18% smaller at no measured
cost, and the gateway runs with them.

A key account is tested before it is added by a call the hub makes in its own process: the
models at that address with that key, or, where the address lists none, one smallest request.
A refusal carries the provider's reason, never the key, and says whether trying later may
work.

Not in these numbers: a real network and a real provider's own TLS.

## Measured: the node (18 Nov 2026, on a server box; the gate with the two real programs)

| What | Result |
| --- | --- |
| A real turn through a stand-in hub, entries in order with no gap | ended at 1.2 s (Claude Code) and 3.6 s (Codex) after the hub's frame |
| A Claude Code thread starting a Codex helper, and the reverse | the hub sees both, linked; the answer comes back once; no second turn; 4 model requests |
| Installing a program through the node, into an empty home | about 11 s each |
| The node's share of memory over the engine alone | 18 MB just started, 27 MB with 20 threads; 1 open file |
| Delay added to streamed text | 43 ms at the median, 68 ms at most (gathered for 50 ms on purpose) |
| Delay added to everything else | 0 ms at the median, 2 ms at the 95th percentile |
| Resume after the hub was away 10 s | 216 pieces, all in by 1.3 s |
| Resume after the hub was away 10 min | 12,659 pieces, all in by 1.9 s, nothing missing and nothing twice |

Second part, the same day, with both real programs (26 model requests) and a stand-in hub:

| What | Result |
| --- | --- |
| Each program told to ask before every command | each asked, waited 8 s for the answer with no quiet report, and went on when told yes; a second answer was refused |
| A turn that goes quiet (limit 6 s) | reported 6.1 s and 7.0 s after its last sign of life |
| A steer while a command ran | one program's command was stopped and a new turn begun; the other took the steer after the command |
| An interrupt 4 s into a 100 s command | the turn ended at once on both; one program's command ran on until the thread's processes were ended |
| The node killed in the middle of a turn | back, with nothing of the earlier run alive, in 2.9 s and 0.6 s; nothing lost and nothing twice; the engine then ran the turn again by itself |
| A helper the hub allows, and one it refuses | allowed: it runs under the hub's id and answers once; refused: the tool call that asked fails with the hub's reason and nothing is left behind |
| Everything reached, with the switches on | the one address for model requests, and no name looked up |
| Context in use | reported by both as it changes; one gives its limit only after its first turn |

Third part, the same day, with both real programs (28 model requests) and a stand-in hub:

| What | Result |
| --- | --- |
| A steer during a 25 s command | held 18.7 s and 18.5 s; the command ended with exit 0 and the reply took the steer in, in one turn |
| An interrupt during a 100 s command | one program ended its own command; the other's was ended by the node 2 s after the stop, and the hub was told |
| A tool the hub offers | called by both, and each replied with its result |
| A no to leave to act | neither ran the action; each said it was refused |
| A question with options | answered and used by one program; not tried with the other |
| The hub's tool in a thread that asks first | both asked a person before the call: one ask too many, since the hub decides those calls |

Fourth part, the same day (19 model requests, both real programs):

| What | Result |
| --- | --- |
| The hub's tools in a thread that asks before everything | neither program asked a person: one is answered by the node itself; the other needs one line in its settings (`permissions.allow`: the node's server), which is data in the harness row. A tool marked `reads` is not asked about by one program at all |
| An answer that is not one of the options | refused with the options listed, the ask left open; an answer by option reached each program in its own word, and nothing was done on a no |
| The node killed mid-turn | the cut turn ended as interrupted with its reason; nothing started by itself in 15 s; sent again by the hub, it finished, with nothing left running (one program; the other not yet tried) |
| 50 threads, one clearing a stop for 10 s | the others' orders applied in 53 µs at the median and 3.6 ms at most |
| A small frame to the hub | no longer held up to 40 ms: the node's line now sends at once |

A node is started by a hub on the same machine with four things in its environment (the
hub's local socket, a key file readable only by its user, the node's id, its data folder);
the hub checks the peer's user on the socket, then the key, as for any node. A clean stop is
a frame from the hub; the node ends every turn it cuts and says so before it exits.

Files on a node (19 Nov 2026, crate `pill-files`; a 1 GB tree of 16,378 files on the server's
ZFS; tested on Linux, compiled but not yet run on Windows and macOS, where no box was at hand):

| Search | Cold (about 9% of blocks from disk) | Warm | ripgrep, warm |
|---|---|---|---|
| Contents, a literal with 4 matches | 285 ms | 84 to 111 ms | 82 ms |
| Contents, a pattern matching 206,000 lines | | 46 to 62 ms to the 100,000-match limit | 108 ms for all |
| Names, 17,238 entries | 5 ms | 5 ms | |

A search of 4,001 matches stopped on request after 874. Every path must resolve inside the
places the request names. On reconnect a node's hello lists its live turns
(`{thread, turn, running}`), which the hub settles before sending anything it held.

Which folders agents' file tools reach on a machine is the member's to say (`folder_access`):
every folder, the default, or fine-grained. Said for the workspace, a machine, a project, or a
project on one machine, and read the same way everywhere (`pill_proto::effective_folder_access`):
the project's word on that machine wins; the project's and the machine's set against each other
are the narrower; one alone is it; neither, the workspace's. Fine-grained, a thread reads,
searches and writes only the project's folders, the paths the member let it use
(`Thread.granted_paths`, never one it named for itself) and the folder it works in on that
machine; folders alone are listed anywhere, so it finds the one to ask for. The hub works the
folders out afresh for each call, refuses a path outside them at once, and sends the machine the
folders too (`files.folder_policy`), which holds the call to them by where a path truly leads,
beside every wall it already keeps. A machine that does not say it is sent no such read, search or
write. A thread's change to any of the four is always asked of the member. This holds Pill's file
tools: a harness running on a machine still has whatever its own shell and sandbox give it there.

## Measured: the feed to clients (18 Nov 2026, on a server box, record and pieces in memory)

| What | Result |
| --- | --- |
| The feed starts on 10,000 threads, 5,000 open items, 200 outcomes, 500 asks | 0.07 to 0.14 s; 15,927 rows, 8.3 MiB as JSON |
| A client with nothing catches up | 38 frames, 644 to 883 KiB on the line; caught up in 23 to 38 ms over loopback, 130 ms with 50 ms of delay each way |
| A client an hour behind, 300 threads running throughout | 600 rows in 4 to 5 frames, 25 KiB; 0.8 ms, or 104 ms with the delay |
| 300 threads running, one client | 9.6 frames and 16.9 KiB a second; the feed takes 0.5 to 0.6% of one processor |
| 300 threads running, 50 clients | 480 frames and 842 KiB a second in all; 1.3 to 1.4% of one processor, 6.6 MiB more |
| A piece, from reaching the feed to leaving on a client's socket, 300 threads streaming | 22 µs at the median, about 1 ms at the 99th percentile |
| Opening a thread not held on the device | one frame of 4.7 KiB; 0.5 ms, or 103 ms with the delay |
| A client that reads nothing for 10 s | the client beside it waited 12 ms at the median, 30 ms at worst |

So the feed's own share of a streamed word is well under a millisecond, and switching to a
thread never opened is one round trip of the line.

The client's half (`pill/client/sync`, TypeScript, no framework: the line, the copy and
the commands in a worker; a small face the screens call), in a real browser (headless
Chrome on a server box) with 10,000 threads, 5,000 open items, 200 outcomes, 500 asks and 64
warm threads, 18 Nov:

| What | Result |
| --- | --- |
| First catch-up, socket open to copy ready | 54 to 63 ms (102 frames, 956 KB on the line) |
| The page's own thread blocked during it, at worst | 0.1 to 0.7 ms |
| A start from the device's own database, no network | ready in 98 to 107 ms; first list 104 to 112 ms |
| What a switch reads (a thread's row and last screenful, a project's list) | 1.4 ms at the median, 4.6 ms at the 99th percentile |
| 300 threads running, one list and one thread on screen | the worker 4.4 to 6.1 ms a second, the page 0.6; 50 subscribers woken a second |
| Memory: worker, page, device database | 8.3 MB, 0.44 MB, 6.2 MB |
| A streamed piece, socket to subscriber | 0.2 ms at the median, under 1.7 ms at the 99th |

The copy's share of a switch is a few milliseconds, as the design wants. A start from the
device now reads projects, the thread index, seen rows and asks first: the first screen is
ready in 20 to 43 ms and the copy whole in 34 to 86 ms (the device's database is 3 MB).

On a bad line (third part, 19 Nov): with 50 ms each way a switch to a thread never held takes
about 102 ms and a command's answer about 101 ms; at 1 Mbit/s with 1% loss, 68 ms and 3.4 ms.
A new device's first catch-up comes in parts, what the first screen draws first: its first
screen is ready in 0.56 s with the delay, 0.6 s on the narrow line and 1.1 to 1.2 s on both;
the rest follows (6 to 7 s on the narrow line). One tab per device writes its database; when
it closes another takes over in 45 ms. An hour
with 300 threads running and the line dropped 19 times ended with the copy equal to the
record, every command applied once, and the worker's memory level. A device revoked is told
why and closed within 32 µs, and forgets what it held. Not measured: the record and
transcripts on disk.

## Measured: the hub (18 Nov 2026, on a 32-processor server box, over loopback)

With 5,000 threads and 2,000,000 pieces on disk, the real node binary and the engine's
stand-in agent for the tests, and stand-in nodes for the load.

| What | Result |
| --- | --- |
| Start: the first node welcomed | 16 to 25 ms (80 ms once, from cold) |
| `Welcome` for a node that holds 5,000 threads | 270 kB, 1 to 8 ms |
| 300 threads streaming at once, 6,000 pieces a second | all written safely; a tenth of one processor, 86 MB, 39 open files |
| A piece leaving the node to its acknowledgement | 39 ms at the median and 58 ms at the 99th with writes 50 ms apart; 16 ms and 30 ms with writes 20 ms apart |
| As fast as the lines carry: 600,000 pieces | written and acknowledged at about 113,000 a second, on most of one processor |
| Commands through the socket | 2,584 a second, each forced to disk (4,637 when not) |
| The hub killed in the middle of a turn | nothing lost, nothing twice; the turn's end recorded 3.5 s after it was started again |
| The node killed in the middle of a turn | the cut turn closed 160 ms after the node was back |
| 50 threads sent a message at once in a role of 10 | never more than 10 running; all done, in the queue's order, in 5.1 s |

Second part, 19 Nov, with both real programs through the real node, gateway and hub:

| What | Result |
| --- | --- |
| A turn from the hub's socket to the transcript, each program | the node held only the thread's own token; the gateway asked the hub whose it was, swapped in the account's key, and the answer streamed back into the transcript |
| The same token between turns | refused (401); nothing reached the provider |
| Leave to act, and a call of one of the hub's tools | a person's yes let the command run; the tool's notice is in the record under its thread |
| The hub killed in the middle of an answer | back in 31 ms, took up the gateway still running, and the 300-line answer arrived whole and in order |
| A start with 5,000 threads and 2 million pieces on disk | the first node welcomed in 37 to 139 ms |
| Memory after 600,000 pieces at once | 55 MB within 5 s (it held about 175 MB before: a smaller page cache for the transcripts, and freed memory handed back every 10 s) |
| A device revoked | its open line cut 17 µs after the answer |

Third part, 19 Nov: the hub starts this machine's node itself (welcomed 82 ms after the hub
starts; ended cleanly 324 ms after the hub is told to stop) and starts it again if it dies. A
past session of a real program is found by a word in it through the hub's search, and its own
file is unchanged. (A thread could then also go on from a copy of it; past sessions are now
for Memory only, and no such thread is made.) A turn cut by a crash
is taken up again ahead of the queue with one message telling the program to carry on from
where it stopped (its history holds what it had done), not by sending the opener again.

Not in these numbers: anything to a client's screen, and a real network.

## To measure

1. A helper started without waiting for it, and a helper in the middle of using tools.
2. Past 20 live threads on one machine, and a live thread in the middle of using tools rather
   than giving one short answer. This sets `at once` per machine.
3. The cost of several hundred transcript watches on one engine.
4. One engine beyond 5,000 threads, and whether threads long asleep can be taken out of an
   engine and put back.
5. The gateway over a real network, and a real provider's own TLS. Over two hours its memory
   levels off (measured above).
   Through the present router one program's answer arrived in a single burst on 17 Nov; on
   18 Nov it arrived piece by piece, with the gateway and without. The cause was not found.
6. Why one program made 2.3 to 2.6 model requests a turn, not 2, when 5 to 20 threads ran at
   once.
7. With the real programs: a compaction, a question with options on the second program, a
   helper that is queued or withdrawn, and a tool call across a reconnect. Each is proven
   with the stand-in agent only.
8. A streamed word to a client's socket, and to its screen. The node's share is 43 ms; the
   hub's write is not on that path.
10. Past sessions of a harness that keeps them in its own database are read only through its
    own commands (listing and exporting; none is imported, since past sessions are for Memory
    only); proven with OpenCode on 19 Nov. Each command takes 0.5 to 1.1 s, so a first index
    of 100,000 such sessions would take hours: it should run in the background, newest first.
