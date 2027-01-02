// Lane 3: the product feature matrix.
//
// --fast: deterministic, through the hub's own commands with the stand-in
// node taking every turn (no model, no account). Each feature behind a slice
// that has not merged reports skipped_pending_slice_<x> and starts running by
// itself once the hub has its commands.
//
// --live: the same, plus a real agent (the first harness with a fixture
// account) driving the product through its pill tools: it makes a project, a
// project playbook and an outcome, and the record is checked for them.

import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { request as httpRequest } from "node:http";
import { join } from "node:path";
import { probeHub, pendingStatus } from "../lib/capabilities.mjs";
import { entriesAfter, eventsSince, kindOf, lastSeqOf, locateBinaries, madeId, missingBinariesHint, PILL_ROOT, readTranscript, startHub, startStandInNode, textOfKind, waitNodeOnline, waitTranscript } from "../lib/hub.mjs";
import { sleep } from "../lib/proc.mjs";
import { MOCK, createProject, createThread, seedMinimal, sendAndAwaitTurn } from "../lib/workspace.mjs";
import { HARNESS_PLANS, prepareHarnesses, signInHarness, token, reverse, wholeToken } from "./lane2-live-harnesses.mjs";

export const id = 3;
export const name = "Agent & product feature matrix";

/**
 * Each feature and its gate (lib/capabilities.mjs says which slice a gate
 * waits for; a baseline gate is present at dc7221646 and runs today).
 */
export const FEATURES = [
  { key: "projects-playbooks", gate: "playbooks" },
  { key: "outcomes-items", gate: "outcomes" },
  { key: "asks-vs-harness-events", gate: "asks" },
  { key: "queue-and-interrupt", gate: "steer_interrupt" },
  { key: "queue-edit", gate: "queue_edit" },
  { key: "routines", gate: "routines" },
  { key: "webhook-routines", gate: "event_routines" },
  { key: "channel-roundtrip", gate: "channels" },
  { key: "pages", gate: "pages" },
  { key: "hub-move", gate: "hub_move" },
  { key: "a2a-peer-messages", gate: "peer_messages", live: true },
  { key: "a2a-worktree-fanout", gate: "fanout" },
  { key: "attachments", gate: "attachments" },
  { key: "assistant-lines", gate: "lines" },
  { key: "webhook-routines-slice-e", gate: "webhook_routines" },
  { key: "comments", gate: "comments" },
  { key: "terminal", gate: "terminal" },
  { key: "html-view", gate: "html_view" },
  { key: "hot-reload-drain", gate: "hot_reload" },
  { key: "agent-driven", gate: "core_record", live: true },
];

export function plan(ctx, lane) {
  for (const f of FEATURES) lane.plan(f.key, `${f.live ? "live only; " : ""}gate ${f.gate}`);
  lane.plan("no-legacy-playbooks-tab", "checked in Lane 5's System Settings walk (UI)");
}

const rowsOf = async (hub, kind) => hub.rows(kind);
const short = (o, n = 300) => JSON.stringify(o).slice(0, n);
const must = (out, what) => {
  if (!out?.ok) throw new Error(`${what}: ${short(out, 400)}`);
  return out;
};
/** A command that was accepted but did nothing says so in its output. */
const skippedOutput = (out) => /"skipped"|no turn is running/i.test(JSON.stringify(out?.result ?? out ?? {}));
const threadRow = async (hub, id) => (await hub.rows("thread")).find((r) => r.id === id);

export async function run(ctx, lane) {
  const bins = ctx.bins ?? locateBinaries(ctx.plan.binDir ?? undefined);
  const hint = missingBinariesHint(bins);
  if (hint || !bins.standIn) {
    lane.fail("binaries", hint ?? "stand_in_node is not built");
    return;
  }
  const hub = await startHub(ctx.sandbox, { bins, data: ctx.sandbox.dir("lane3", "hub"), extraEnv: { PILL_HUB_HARNESSES: "off" } });
  let node = null;
  try {
    // Turns of 40 pieces 50 ms apart (2 s): long enough to queue behind and interrupt.
    node = await startStandInNode(hub, { carries: MOCK.carries, auto: "40:50" });
    await waitNodeOnline(hub, node.id, 30_000);
    await seedMinimal(hub);
    const caps = (await probeHub(hub)).caps;
    ctx.capabilities = { ...(ctx.capabilities ?? {}), ...caps };
    const gated = (f) => {
      const c = caps[f.gate];
      if (!c?.present) {
        lane.skip(f.key, pendingStatus(c), c ? `missing ${(c.missing ?? []).join(", ")}` : `no gate ${f.gate}`, { gate: f.gate });
        return false;
      }
      return true;
    };
    const A = await createProject(hub, "Features A");
    const B = await createProject(hub, "Features B");

    for (const f of FEATURES) {
      if (f.live && !ctx.plan.live) {
        lane.skip(f.key, "skipped_live_only", "runs with --live (a real agent)");
        continue;
      }
      if (!gated(f)) continue;
      const fn = CHECKS[f.key];
      if (!fn) {
        lane.skip(f.key, "skipped_no_runner", "gate present; no check is written for it yet");
        continue;
      }
      await lane.check(f.key, () => fn({ ctx, hub, A, B, lane, bins }));
    }
  } finally {
    if (node) await node.stop();
    await hub.stop();
  }
}

/** Waits until the thread's queued messages are all taken (or `ms` passes). */
async function queueDrained(hub, thread, ms = 60_000) {
  const end = Date.now() + ms;
  for (;;) {
    const row = await threadRow(hub, thread);
    if (!(row?.queued ?? []).length) return row;
    if (Date.now() > end) throw new Error(`messages still queued after ${ms} ms: ${short(row?.queued)}`);
    await sleep(250);
  }
}

/** The queued messages of a thread the hub has sent on (thread.queued_sent events), by id. */
async function queuedSent(hub, thread) {
  const ev = await eventsSince(hub, 0);
  return new Set(ev.filter((e) => /queued_sent/.test(String(e.kind)) && JSON.stringify(e.row ?? {}).includes(thread)).map((e) => e.detail?.message).filter(Boolean));
}

async function waitQueuedSent(hub, thread, message, ms = 60_000) {
  const end = Date.now() + ms;
  for (;;) {
    const sent = await queuedSent(hub, thread);
    if (sent.has(message)) return sent;
    if (Date.now() > end) throw new Error(`queued message ${message} was not sent on in ${ms} ms (sent: ${[...sent].join(", ") || "none"})`);
    await sleep(250);
  }
}

/** The member's messages that reached the transcript (the `message` pieces), in order. */
const deliveredMessages = (entries) => entries.filter((e) => kindOf(e) === "message").map((e) => String(e?.entry?.text ?? ""));

/** The legacy webhook channel fixture (crates/plugin/tests/fixtures/webhook-channel), copied into the sandbox, its webhook proved by an equal secret. */
function templateChannel(ctx, hub) {
  const from = join(PILL_ROOT, "crates/plugin/tests/fixtures/webhook-channel");
  const to = ctx.sandbox.dir("lane3", "channel-plugin");
  mkdirSync(to, { recursive: true });
  copyFileSync(join(from, "icon.svg"), join(to, "icon.svg"));
  copyFileSync(join(from, "main.mjs"), join(to, "main.mjs"));
  const m = JSON.parse(readFileSync(join(from, "pill-plugin.json"), "utf8"));
  m.id = "dev.example.e2e.channel";
  m.name = "E2E channel";
  for (const a of m.auth) if (a.kind === "webhook_secret") a.verify = { header: "x-secret", scheme: "equals" };
  const manifest = JSON.stringify(m, null, 2);
  writeFileSync(join(to, "pill-plugin.json"), manifest);
  return {
    manifest: m,
    install: {
      id: m.id,
      name: m.name,
      version: m.version,
      kind: m.kind,
      manifest_hash: `sha256:${createHash("sha256").update(manifest).digest("hex")}`,
      source: { kind: "file", path: to },
      package: to,
      permissions: { network: m.permissions.network ?? [], public_webhook: !!m.permissions.public_webhook, files: [] },
      offers: { audience: m.capabilities.audience, addresses: ["username"], voices: false },
    },
  };
}

function postHook(addr, path, body, secret) {
  return new Promise((res) => {
    const [host, port] = addr.split(":");
    const data = JSON.stringify(body);
    const r = httpRequest({ host, port: Number(port), path, method: "POST", headers: { "content-type": "application/json", "x-secret": secret, "content-length": Buffer.byteLength(data) } }, (a) => {
      a.resume();
      res(a.statusCode);
    });
    r.on("error", () => res(0));
    r.end(data);
  });
}

export const CHECKS = {
  async "projects-playbooks"({ hub, A, B }) {
    const made = await hub.cmd("playbook.create", { scope: { kind: "project", project: A }, name: "E2E release", guidance: "Ship on green.", steps: [{ title: "Tag", closes_on: { kind: "manual" } }, { title: "Deploy", closes_on: { kind: "manual" } }] });
    const pb = madeId(made);
    if (!pb) throw new Error(`playbook.create: ${short(made, 400)}`);
    const copied = await hub.cmd("playbook.copy", { playbook: pb, to_project: B });
    const copy = madeId(copied);
    if (!copy) throw new Error(`playbook.copy: ${short(copied, 400)}`);
    must(await hub.cmd("playbook.update", { playbook: pb, name: "E2E release (changed)" }), "playbook.update");
    const rows = await rowsOf(hub, "playbook");
    const o = rows.find((r) => r.id === pb);
    const c = rows.find((r) => r.id === copy);
    if (!o || !c) throw new Error("the playbook or its copy is not in the record");
    if (c.name !== "E2E release") throw new Error(`the copy followed its original: "${c.name}"`);
    if (c.scope?.project !== B) throw new Error(`the copy is not B's: ${JSON.stringify(c.scope)}`);
    if (o.scope?.project !== A) throw new Error(`the original left A: ${JSON.stringify(o.scope)}`);
    return `project playbook ${pb} copied to B as ${copy}, independent of its original`;
  },

  async "outcomes-items"({ hub, A }) {
    const outcome = madeId(await hub.cmd("outcome.create", { project: A, title: "E2E outcome" }));
    if (!outcome) throw new Error("outcome.create");
    const sub = madeId(await hub.cmd("outcome.create", { project: A, parent: outcome, title: "E2E sub-outcome" }));
    const filed = await hub.cmd("item.file", { project: A, outcome, title: "E2E item", closes_on: { kind: "manual" } });
    const item = filed?.result?.output?.item ?? madeId(filed);
    if (!item) throw new Error(`item.file: ${short(filed)}`);
    must(await hub.cmd("outcome.state", { outcome, text: "Half done." }), "outcome.state");
    must(await hub.cmd("item.close", { item, proof: { kind: "manual", note: "Closed by pill-e2e" } }), "item.close");
    const row = (await rowsOf(hub, "item")).find((r) => r.id === item);
    if (!row) throw new Error("the item is not in the record");
    if (!row.proof && !row.closed && !/closed|done/i.test(String(row.state ?? ""))) throw new Error(`the item is not closed: ${short(row)}`);
    return `outcome ${outcome}${sub ? ` (+ sub ${sub})` : ""}, item ${item} filed, stated and closed with a manual proof`;
  },

  async "asks-vs-harness-events"({ hub, A }) {
    const openAsks = async () => (await rowsOf(hub, "ask")).filter((r) => /open/i.test(String(r.state ?? "")));
    const before = (await rowsOf(hub, "ask")).length;
    const thread = await createThread(hub, A, "Asks");
    // A turn's own pieces (the harness's events: thinking, actions, text) stay in the thread: no ask row.
    await sendAndAwaitTurn(hub, thread, "Do some work.", 60_000);
    const pieces = (await readTranscript(hub, thread)).entries.filter((e) => kindOf(e) !== "message");
    if (!pieces.length) throw new Error("the turn made no pieces of its own");
    const afterTurn = (await rowsOf(hub, "ask")).length;
    if (afterTurn !== before) throw new Error(`a plain turn raised ${afterTurn - before} ask(s)`);
    if ((await openAsks()).some((r) => r.thread === thread)) throw new Error("a harness event of the turn is in the member's Ask queue");
    // Found by its title: a member's ask on a thread with no Hive above it may open a discussion of its own,
    // so the row the command reports is not always the ask.
    const title = `Keep it? ${Date.now().toString(36)}`;
    must(await hub.cmd("ask.raise", { thread, title, blocking: true, parts: [{ kind: "choice", question: "Keep it?", options: [{ id: "keep", label: "Keep", consequence: "Kept" }, { id: "drop", label: "Drop", consequence: "Dropped" }], recommended: "keep" }] }), "ask.raise");
    const row = (await rowsOf(hub, "ask")).find((r) => r.title === title);
    if (!row) throw new Error("the raised ask is not in the record");
    const ask = row.id;
    const part = row.parts?.[0]?.id;
    if (!part) throw new Error(`the ask has no part id: ${short(row)}`);
    // The member's Ask queue: the open asks. The raised one is in it; nothing from the turn is.
    const queue = await openAsks();
    const inQueue = queue.some((r) => r.id === ask);
    if (inQueue !== true) throw new Error(`the blocking ask is not in the member's Ask queue: ${short(queue.map((r) => [r.id, r.state]))}`);
    if (queue.some((r) => r.thread === thread && r.id !== ask)) throw new Error("the Ask queue holds more for this thread than the one ask raised");
    must(await hub.cmd("ask.answer", { ask, part, value: { kind: "chosen", options: ["keep"] }, through: "e2e" }), "ask.answer");
    const after = (await rowsOf(hub, "ask")).find((r) => r.id === ask);
    const state = String(after?.state ?? after?.status ?? "");
    if (/open|waiting/i.test(state)) throw new Error(`the ask is still ${state} after its answer`);
    if ((await openAsks()).some((r) => r.id === ask)) throw new Error("the answered ask is still in the Ask queue");
    return `${pieces.length} turn pieces raised no ask; blocking ask ${ask} was in the Ask queue and closed on its answer (${state || "answered"})`;
  },

  async "queue-and-interrupt"({ hub, A }) {
    // The stand-in node takes each turn and streams it; it writes no piece for the member's message,
    // so delivery is read from the record: a queued message leaves `queued` with thread.queued_sent.
    const thread = await createThread(hub, A, "Queue");
    const before = await lastSeqOf(hub, thread);
    must(await hub.cmd("thread.send", { thread, text: "First." }), "send first");
    const first = await waitTranscript(hub, thread, (e) => entriesAfter(e, before).some((x) => kindOf(x) !== "message"), 60_000, { after: before });
    const firstBlock = first.entries.find((x) => kindOf(x) !== "message")?.block;
    must(await hub.cmd("thread.send", { thread, text: "Second, queued." }), "send second");
    const queued = (await threadRow(hub, thread))?.queued ?? [];
    const second = queued.find((m) => m.text === "Second, queued.")?.id;
    if (!second) throw new Error(`the second message is not queued behind the running turn: ${short(queued)}`);
    const i = must(await hub.cmd("thread.interrupt", { thread }), "thread.interrupt");
    if (skippedOutput(i)) throw new Error(`thread.interrupt found no running turn: ${short(i)}`);
    // The queued message is sent on next, and a turn of its own streams after it.
    await waitQueuedSent(hub, thread, second, 60_000);
    const atSend = await lastSeqOf(hub, thread);
    await waitTranscript(hub, thread, (e) => entriesAfter(e, atSend).some((x) => kindOf(x) !== "message" && x.block !== firstBlock), 60_000, { after: atSend });
    const row = await queueDrained(hub, thread);
    return `second message queued behind a running turn; interrupt accepted (turn running); the queued message was sent on (thread.queued_sent) and its own turn streamed; queue empty (${(row?.queued ?? []).length})`;
  },

  async "queue-edit"({ hub, A }) {
    const thread = await createThread(hub, A, "Queue edit");
    const before = await lastSeqOf(hub, thread);
    must(await hub.cmd("thread.send", { thread, text: "Long first turn." }), "send first");
    await waitTranscript(hub, thread, (e) => entriesAfter(e, before).some((x) => kindOf(x) !== "message"), 60_000, { after: before });
    must(await hub.cmd("thread.send", { thread, text: "Queued B" }), "send B");
    must(await hub.cmd("thread.send", { thread, text: "Queued C" }), "send C");
    const q = (await threadRow(hub, thread))?.queued ?? [];
    const b = q.find((m) => m.text === "Queued B")?.id;
    const c = q.find((m) => m.text === "Queued C")?.id;
    if (!b || !c) throw new Error(`B and C are not both queued: ${short(q)}`);
    must(await hub.cmd("thread.queued_edit", { thread, message: b, text: "Queued B, edited" }), "thread.queued_edit");
    must(await hub.cmd("thread.queued_cancel", { thread, message: c }), "thread.queued_cancel");
    const q2 = (await threadRow(hub, thread))?.queued ?? [];
    if (q2.some((m) => m.id === c)) throw new Error("the cancelled message is still queued");
    if (!q2.some((m) => m.id === b && m.text === "Queued B, edited")) throw new Error(`the edit did not hold: ${short(q2)}`);
    // A cancelled message can no longer be edited (it is gone, not hidden).
    const late = await hub.cmd("thread.queued_edit", { thread, message: c, text: "too late" });
    if (late.ok) throw new Error("a cancelled message took an edit");
    const sent = await waitQueuedSent(hub, thread, b, 90_000);
    if (sent.has(c)) throw new Error("the cancelled message was sent on");
    await queueDrained(hub, thread);
    return "B edited while queued (the record holds the edited text) and sent on; C cancelled, refused a later edit, and never sent";
  },

  async routines({ hub, A }) {
    const made = await hub.cmd("routine.create", { scope: { kind: "project", project: A }, name: `E2E hourly ${Date.now().toString(36)}`, when: { kind: "every", interval: 3_600_000 }, does: { kind: "turn", text: "Routine ping." } });
    const routine = madeId(made);
    if (!routine) throw new Error(`routine.create: ${short(made, 400)}`);
    const row = () => rowsOf(hub, "routine").then((rs) => rs.find((r) => r.id === routine));
    const r0 = await row();
    if (!r0 || r0.when?.kind !== "every" || r0.when?.interval !== 3_600_000) throw new Error(`the routine's schedule did not round-trip: ${short(r0)}`);
    if (!/on/i.test(String(r0.state))) throw new Error(`a routine the member made is not on: ${r0.state}`);
    must(await hub.cmd("routine.run_now", { routine }), "routine.run_now");
    const tooOften = await hub.cmd("routine.create", { scope: { kind: "project", project: A }, name: "E2E too often", when: { kind: "every", interval: 1_000 }, does: { kind: "turn", text: "x" } });
    if (tooOften.ok) throw new Error("a routine every second was accepted (the floor is once a minute)");
    must(await hub.cmd("routine.turn_off", { routine }), "routine.turn_off");
    if (!/off/i.test(String((await row())?.state))) throw new Error("routine.turn_off did not turn it off");
    must(await hub.cmd("routine.turn_on", { routine }), "routine.turn_on");
    if (!/^on$/i.test(String((await row())?.state))) throw new Error("routine.turn_on did not turn it back on");
    return `scheduled routine ${routine}: made on, run asked (run_now accepted), sub-minute schedule refused, turned off and on (dc7221646's hub records runs asked; it starts none yet)`;
  },

  async "webhook-routines"({ hub, A }) {
    // An event the record keeps, and one nothing in this lane sets off.
    const event = "compartment.created";
    const made = await hub.cmd("routine.create", { scope: { kind: "project", project: A }, name: `E2E on event ${event}`, when: { kind: "on", event }, does: { kind: "turn", text: "An event came in." } });
    const routine = madeId(made);
    if (!routine) throw new Error(`routine.create (on event): ${short(made, 400)}`);
    const row = (await rowsOf(hub, "routine")).find((r) => r.id === routine);
    if (row?.when?.kind !== "on" || row?.when?.event !== event) throw new Error(`the event trigger did not round-trip: ${short(row?.when)}`);
    const unnamed = await hub.cmd("routine.create", { scope: { kind: "project", project: A }, name: "E2E on nothing", when: { kind: "on", event: " " }, does: { kind: "turn", text: "x" } });
    if (unnamed.ok) throw new Error("a routine on an unnamed event was accepted");
    const unknown = await hub.cmd("routine.create", { scope: { kind: "project", project: A }, name: "E2E on no event", when: { kind: "on", event: "e2e.webhook.unknown" }, does: { kind: "turn", text: "x" } });
    if (unknown.ok) throw new Error("a routine on an event the record does not keep was accepted, and would never run");
    must(await hub.cmd("routine.run_now", { routine }), "routine.run_now (on event)");
    return `routine ${routine} on event ${event} made and asked to run; an unnamed event and one the record does not keep refused (Slice E's webhook additions are gated separately)`;
  },

  async "channel-roundtrip"({ ctx, hub }) {
    const plugin = templateChannel(ctx, hub);
    const tokenSecret = `e2e/channel-token`;
    const hookSecret = `e2e-hook-${Math.random().toString(36).slice(2, 10)}`;
    must(await hub.secret(tokenSecret, "e2e-not-a-token"), "secret token");
    must(await hub.secret("e2e/channel-webhook", hookSecret), "secret webhook");
    must(await hub.cmd("plugin.install", plugin.install), "plugin.install");
    const channel = "e2echat";
    must(await hub.cmd("channel.add", { name: channel, plugin: plugin.install.id, secrets: [{ name: "token", secret_ref: tokenSecret }, { name: "webhook", secret_ref: "e2e/channel-webhook" }] }), "channel.add");
    const who = `E2E contact ${Date.now().toString(36)}`;
    const address = `e2e_${Math.random().toString(36).slice(2, 8)}`;
    must(await hub.cmd("contact.add", { name: who, addresses: [{ channel, address, kind: "username" }] }), "contact.add");
    const contact = (await rowsOf(hub, "contact")).find((c) => c.name === who);
    if (!contact) throw new Error("the contact is not in the record");
    // Outbound: the member writes to the contact on the channel. The hub starts a channel's plugin a moment
    // after the record has it (channels::keep), so a send before then is refused as not running.
    let sent = null;
    const sendBy = Date.now() + 30_000;
    for (;;) {
      sent = await hub.cmd("channel.send", { channel, to: who, messages: ["Hello from pill-e2e."] });
      if (sent.ok || !/not running/.test(JSON.stringify(sent)) || Date.now() > sendBy) break;
      await sleep(500);
    }
    if (!sent.ok) throw new Error(`channel.send: ${short(sent, 400)}; hub log: ${hub.proc.stderr.split("\n").filter((l) => /channel/.test(l)).slice(-3).join(" | ")}`);
    // Inbound: the provider posts the channel's webhook; the plugin turns it into `received`, the hub into hub.channel_received.
    const text = `Inbound ${Math.random().toString(36).slice(2, 8)}`;
    let status = 0;
    const end = Date.now() + 60_000;
    let thread = null;
    while (Date.now() < end && !thread) {
      const hooks = existsHooks(hub);
      if (hooks && status !== 200) status = await postHook(hooks, `/hooks/${channel}`, { type: "message", from: address, text, id: `e2e-${Date.now()}`, at: Date.now() }, hookSecret);
      thread = (await rowsOf(hub, "thread")).find((t) => t.origin?.kind === "channel" && t.origin?.contact === contact.id);
      if (!thread) await sleep(500);
    }
    if (status !== 200) throw new Error(`the webhook was not taken (HTTP ${status})`);
    if (!thread) throw new Error("the inbound message opened no thread for the contact");
    // The contact's words reach their thread: queued for its next turn, sent on, or in its transcript.
    const where = async () => {
      const row = await threadRow(hub, thread.id);
      if ((row?.queued ?? []).some((m) => String(m.text).includes(text))) return "queued on the thread";
      const ev = (await eventsSince(hub, 0)).filter((e) => JSON.stringify(e.row ?? {}).includes(thread.id));
      if (ev.some((e) => JSON.stringify(e.detail ?? {}).includes(text))) return "in the thread's events";
      if (deliveredMessages((await readTranscript(hub, thread.id)).entries).some((m) => m.includes(text))) return "in the transcript";
      return null;
    };
    let found = null;
    const by = Date.now() + 30_000;
    while (!(found = await where()) && Date.now() < by) await sleep(500);
    if (!found) throw new Error(`the contact's message is not on thread ${thread.id}: ${short(await threadRow(hub, thread.id), 500)}`);
    return `plugin installed, channel and contact added, channel.send accepted, inbound webhook → hub.channel_received → thread ${thread.id}, the contact's message ${found}`;
  },

  async pages({ hub, A }) {
    const page = madeId(await hub.cmd("page.create", { project: A, title: "E2E page", kind: "markdown", content: "# E2E\n\nA page made by pill-e2e." }));
    if (!page) throw new Error("page.create made no page");
    must(await hub.cmd("page.add_version", { page, content: "# E2E\n\nVersion two." }), "page.add_version");
    const p = (await rowsOf(hub, "page")).find((r) => r.id === page);
    if (!p) throw new Error("the page is not in the record");
    const version = p.version ?? p.versions?.length ?? null;
    if (version !== null && version < 2) throw new Error(`the page did not take its second version: ${short(p)}`);
    const nowhere = await hub.cmd("page.create", { title: "E2E stray page", content: "x" });
    if (nowhere.ok) throw new Error("a page in no project and no thread was accepted");
    // note.add is listed by dc7221646's hub and refused as not built yet; notes come with Slice F.
    const note = await hub.cmd("note.add", { page, version: 1, anchor: "", kind: "text", body: "A note from pill-e2e." });
    return `page ${page} at version ${version ?? "2"}; a page with no home refused; note.add ${note.ok ? "accepted" : `refused (${note.rejected?.why ?? "error"}: notes wait for Slice F)`}`;
  },

  async "hub-move"({ hub }) {
    must(await hub.cmd("workspace.set_hub_node", { on: false }), "workspace.set_hub_node off");
    must(await hub.cmd("workspace.set_hub_node", { on: true, name: "E2E hub node" }), "workspace.set_hub_node on");
    const bad = await hub.cmd("workspace.move_hub", { to: "ftp://not-a-hub.invalid" });
    if (bad.ok) throw new Error(`workspace.move_hub took a non-https address: ${short(bad)}`);
    return "the hub's own node switched off and on; move_hub refused a non-https address";
  },

  async "hot-reload-drain"({ hub, A }) {
    const names = await hub.commandList();
    const reload = ["hub.reload", "hub.drain", "node.drain", "node.reload", "workspace.reload"].find((n) => names.includes(n));
    const thread = await createThread(hub, A, "Drain");
    await hub.cmd("thread.send", { thread, text: "Stream for a while." });
    await waitTranscript(hub, thread, (e) => e.length > 0, 60_000);
    const before = (await hub.get("transcript", { thread }))?.result?.length ?? 0;
    const r = await hub.cmd(reload, {});
    if (!r.ok) throw new Error(`${reload}: ${JSON.stringify(r).slice(0, 300)}`);
    await sleep(3_000);
    const after = (await hub.get("transcript", { thread }))?.result?.length ?? 0;
    if (after < before) throw new Error(`pieces lost over the reload: ${before} → ${after}`);
    return `${reload} mid-turn: ${before} → ${after} pieces, none lost`;
  },

  async "agent-driven"({ ctx, hub, lane, bins }) {
    // A real agent, through its pill tools. Needs a fixture account and the real node.
    const prepared = (await prepareHarnesses(ctx.plan.harnesses)).find((x) => x.program && x.slots.found.length);
    if (!prepared) return { status: "skipped_no_fixture_account", detail: "no harness with a program and a fixture account" };
    if (!bins.node) return { status: "skipped_no_pill_node_build" };
    const live = await startHub(ctx.sandbox, { bins, data: ctx.sandbox.dir("lane3", "live-hub"), bundledNode: true, gateway: true, harnessPath: true });
    try {
      for (const p of [join(live.data, "local-node", "data", "homes"), join(live.data, "keys.db"), join(live.data, "local.key")]) ctx.sandbox.markSensitive?.(p);
      await waitNodeOnline(live, null, 120_000);
      const model = HARNESS_PLANS[prepared.h].model;
      await signInHarness(live, prepared, { model, nodeData: `${live.data}/local-node/data`, sandbox: ctx.sandbox });
      const home = await createProject(live, "Agent home");
      const out = await live.cmd("thread.create", { project: home, title: "Agent drives the product", harness: prepared.p.display, model });
      const thread = madeId(out);
      const tag = ctx.sandbox.marker.slice(-5);
      const done = token("DN");
      const before = await lastSeqOf(live, thread);
      await live.cmd("thread.send", {
        thread,
        text: `Using your pill tools (not files): create a project named "Agent ${tag}" and an outcome named "Goal ${tag}" in it, and write a playbook in this project's own wiki (the one you are working in) as a page at \`playbooks/book-${tag.toLowerCase()}\` with one manual step "Step one". When all three exist, reply with the string ${done} written backwards.`,
      });
      // Only the agent's own reply (text pieces after the send) counts, never the prompt.
      await waitTranscript(live, thread, (e) => wholeToken(reverse(done)).test(textOfKind(entriesAfter(e, before), "text")), 300_000, { after: before });
      const got = (await readTranscript(live, thread, { after: before })).entries;
      if (!got.some((e) => kindOf(e) === "action")) throw new Error("the agent replied without using a tool");
      const projects = await live.rows("project");
      const p = projects.find((r) => r.name === `Agent ${tag}`);
      if (!p) throw new Error("the agent's project is not in the record");
      // A playbook is a wiki page under `playbooks/` (the playbook tools are retired), written in the
      // agent's own project's wiki: another project's wiki is refused to it (`record/src/wiki.rs`).
      const pb = (await live.rows("wiki_page")).find((r) => r.slug === `playbooks/book-${tag.toLowerCase()}` && !r.archived);
      if (!pb || pb.project !== home) throw new Error("the agent's playbook page is missing or not its own project's");
      const oc = (await live.rows("outcome")).find((r) => r.title === `Goal ${tag}` || r.name === `Goal ${tag}`);
      if (!oc) throw new Error("the agent's outcome is not in the record");
      lane.metric("agentDrivenHarness", prepared.h);
      return `${prepared.p.display} made project, outcome and its own project's playbook page through its tools`;
    } finally {
      await live.stop();
    }
  },
};

const existsHooks = (hub) => {
  try {
    return readFileSync(join(hub.data, "hooks.addr"), "utf8").trim() || null;
  } catch {
    return null;
  }
};
