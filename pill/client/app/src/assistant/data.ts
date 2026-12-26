// What the Assistant reads and how it changes things. Normally every row
// comes from the device's copy (`@pill/sync`) and every change is a hub
// command. A test harness can put in a stand-in (`__pill.assistant.fixture`,
// never in a shipped build): the same rows, kept here, with the commands
// applied to them and kept in `sent`.

import { createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import { LISTS } from "@pill/sync";
import type { Row } from "@pill/sync";
import { read as hubRead, send, the, usePage, useRow, useRows, useRowsLoaded } from "../sync";

import { humanError, threadFromAnswer, tierOf } from "./logic";
import type { ContactThread, ThreadMessage, ThreadPage } from "./logic";
export type { ContactThread, ThreadMessage, ThreadPage };

/** What a command came back with: done (with what it made, an `audit_id` among it, and the hub's revision it was done at), or refused in plain words. */
export type Acted = { ok: true; output: Record<string, unknown>; rev?: number } | { ok: false; reason: string };

/** A revealed attachment's bytes, as `assistant.request.attachment` gives them. */
export interface HeldBytes {
  media_type: string;
  bytes_b64: string;
}

/** A stand-in the tests put in: rows by kind, the threads, and how a command changes them. */
export interface Fixture {
  rows: Record<string, Row[]>;
  threads: Record<string, ThreadPage>;
  apply(name: string, args: Record<string, unknown>): { ok: true; output?: Record<string, unknown> } | { ok: false; reason: string };
  /** A held attachment, once revealed; throws for one that is not. */
  attachment(args: { request: string; message: string; part: number }): HeldBytes;
}

const [fixture, setFixtureSignal] = createSignal<Fixture | null>(null, { ownedWrite: true });
/** Bumped each time the stand-in's rows change, so what reads them reads again. */
const [tick, setTick] = createSignal(0, { ownedWrite: true });
export const sent: Array<{ name: string; args: Record<string, unknown> }> = [];
export function setFixture(f: Fixture | null): void {
  sent.length = 0;
  setFixtureSignal(() => f);
  setTick((n) => n + 1);
}
export const usingFixture = (): boolean => !!fixture();

export interface AssistantData {
  requests: Accessor<Row[]>;
  preapprovals: Accessor<Row[]>;
  contacts: Accessor<Row[]>;
  channels: Accessor<Row[]>;
  /** Whether the channels have been read yet: until then, none is not yet known to mean none. */
  channelsRead: Accessor<boolean>;
  routines: Accessor<Row[]>;
  audit: Accessor<Row[]>;
  workspace: Accessor<Row | undefined>;
  nodes: Accessor<Row[]>;
  places: Accessor<Row[]>;
  /** Every Assistant thread held: contacts' conversations, those tagged for a contact, and the owner's own. One may be listed twice. */
  threads: Accessor<Row[]>;
  /** Each contact's last message, from their threads (the owner's own assistant thread among them): what a row shows under the name. */
  last: Accessor<Map<string, { text: string; at: number }>>;
}

const n = (v: unknown) => (typeof v === "number" ? v : Number(v ?? 0) || 0);
const str = (v: unknown) => (typeof v === "string" ? v : "");

export function useAssistantData(): AssistantData {
  const syncRequests = useRows("assistant_request", () => ({ kind: "assistant_request", where: { state: "waiting" } }));
  const syncPre = useRows("preapproval", () => ({ kind: "preapproval", where: { state: "waiting" } }));
  const syncContacts = useRows("contact", () => ({ kind: "contact", order: [{ field: "name" }] }));
  const CHANNELS = { kind: "channel", order: [{ field: "name" }] };
  const syncChannels = useRows("channel", () => CHANNELS);
  const syncRoutines = useRows("routine", () => ({ kind: "routine" }));
  const syncAudit = useRows("audit_entry", () => ({ kind: "audit_entry", order: [{ field: "at", desc: true }], limit: 500 }));
  const syncWs = useRows("workspace", () => ({ kind: "workspace" }));
  const syncNodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const syncPlaces = useRows("place", () => ({ kind: "place", order: [{ field: "name" }] }));
  const syncThreads = useRows("thread", () => ({ kind: "thread", where: { "origin.kind": "channel" } }));
  // On a working set (Wave S3b) Home's threads (the contacts' conversations among them) are read from its pages as the
  // Assistant opens: Home holds only its first listed ones when it is not the place the device opened on.
  usePage("threads", () => ({ homeOnly: true, bucket: "listed" as const }), { pages: 2 });
  usePage("threads", () => ({ homeOnly: true, bucket: "settled" as const }), { pages: 2 });
  const syncTagged = useRows("thread", () => ({ kind: "thread", where: { "assistant.session_context": "message_assistant" } }));

  const of = (kind: string, real: Accessor<Row[]>) =>
    createMemo(() => {
      tick();
      const f = fixture();
      // Copies: the stand-in changes its rows in place, and a screen tells a changed row by a new one.
      return f ? (structuredClone(f.rows[kind] ?? []) as Row[]) : real();
    });
  const rawRequests = of("assistant_request", syncRequests);
  const rawPre = of("preapproval", syncPre);
  const workspaces = of("workspace", syncWs);
  const syncOwn = useRow("thread", () => str(syncWs()[0]?.assistant_thread) || null);
  // Every Assistant thread: contacts' conversations, those tagged for a contact, and the owner's own.
  const threads = of(
    "thread",
    createMemo(() => {
      const own = syncOwn();
      return [...syncThreads(), ...syncTagged(), ...(own ? [own] : [])];
    }),
  );
  const contactRows = of("contact", syncContacts);
  const now = () => Date.now();
  return {
    requests: createMemo(() => rawRequests().filter((r) => str(r.state) === "waiting").sort((a, b) => n(b.last_seen) - n(a.last_seen))),
    preapprovals: createMemo(() =>
      rawPre()
        .filter((p) => str(p.state) === "waiting" && (!p.expires_at || n(p.expires_at) > now()))
        .sort((a, b) => n(b.at) - n(a.at)),
    ),
    contacts: contactRows,
    channels: of("channel", syncChannels),
    channelsRead: createMemo(() => {
      syncChannels();
      if (fixture()) return true;
      try {
        return the().list(CHANNELS) !== undefined;
      } catch {
        return false;
      }
    }),
    routines: createMemo(() => of("routine", syncRoutines)().filter((r) => !!r.assistant)),
    audit: createMemo(() => [...of("audit_entry", syncAudit)()].sort((a, b) => n(b.at) - n(a.at))),
    workspace: () => workspaces()[0],
    nodes: of("node", syncNodes),
    places: of("place", syncPlaces),
    threads,
    last: createMemo(() => {
      const out = new Map<string, { text: string; at: number }>();
      const own = str(workspaces()[0]?.assistant_thread);
      const owner = str(contactRows().find((c) => tierOf(c) === "owner")?.id);
      for (const t of threads()) {
        const o = (t.origin ?? {}) as Row;
        const tag = (t.assistant ?? {}) as Row;
        // A routine's run is the routine's: never what a contact last said. Nor is a helper's or a handoff's a
        // conversation began (tagged for them only to stay apart from work), unless it is the owner's own thread.
        const mine = !!own && str(t.id) === own;
        if (tag.agent === true || str(o.kind) === "routine" || (!mine && (!!t.parent || str(o.kind) === "thread"))) continue;
        const who = str(tag.contact_id) || str(o.contact) || (own && str(t.id) === own ? owner : "");
        const at = n(t.last_at);
        if (!who || !str(t.last_line)) continue;
        const had = out.get(who);
        if (!had || had.at < at) out.set(who, { text: str(t.last_line), at });
      }
      return out;
    }),
  };
}

/** A contact's wiki as its rows count: its live docs (archived ones left out), every page, and whether they are in. */
export interface WikiDocs {
  /** Docs on show: archived ones left out. What the Wiki row says. */
  live: number;
  /** Every page, archived ones too: what Remove deletes with the contact (`forget_contact_wiki`). */
  all: number;
  /** Whether the copy has caught up with the contact's pages: until then no count is said. */
  loaded: boolean;
}

/**
 * How many docs a contact's wiki holds, kept current: from the device's copy of its pages (`LISTS.contactWiki`), or
 * the stand-in's `wiki_page` rows. A group holds none.
 */
export function useWikiDocs(contact: () => string | null): Accessor<WikiDocs> {
  const real = useRowsLoaded("wiki_page", () => (contact() ? LISTS.contactWiki(contact()!) : null));
  return createMemo((): WikiDocs => {
    tick();
    const f = fixture();
    const id = contact();
    if (!id) return { live: 0, all: 0, loaded: true };
    const rows = f ? (f.rows.wiki_page ?? []).filter((r) => str(r.contact) === id) : real.rows();
    return { live: rows.filter((r) => r.archived !== true).length, all: rows.length, loaded: f ? true : real.loaded() };
  });
}

/** How many senders wait for the owner's OK: the sidebar's count. */
export function useWaiting(): Accessor<number> {
  const real = useRows("assistant_request", () => ({ kind: "assistant_request", where: { state: "waiting" } }));
  return createMemo(() => {
    tick();
    const f = fixture();
    return f ? (f.rows.assistant_request ?? []).filter((r) => str(r.state) === "waiting").length : real().length;
  });
}

/** A command: to the hub, or applied to the stand-in. A refusal comes back in words a person reads, never the hub's own. */
export async function act(name: string, args: Record<string, unknown>): Promise<Acted> {
  const f = fixture();
  if (f) {
    sent.push({ name, args: JSON.parse(JSON.stringify(args)) });
    const out = f.apply(name, args);
    setTick((x) => x + 1);
    return out.ok ? { ok: true, output: out.output ?? {} } : { ok: false, reason: humanError(out.reason) };
  }
  try {
    const a = await send(name, args).answer;
    if (a.ok) {
      const output = (a as { output?: unknown }).output;
      return { ok: true, output: output && typeof output === "object" ? (output as Record<string, unknown>) : {}, rev: a.rev };
    }
    return { ok: false, reason: humanError((a as { reason?: unknown }).reason) };
  } catch (e) {
    return { ok: false, reason: humanError(e instanceof Error ? e.message : String(e)) };
  }
}

/** The audit entry a change made, when its answer names one: what its toast's Undo undoes. */
export function auditOf(out: Acted): string | undefined {
  if (!out.ok) return undefined;
  const id = out.output.audit_id ?? (out.output.audit as Record<string, unknown> | undefined)?.id;
  return typeof id === "string" && id ? id : undefined;
}

/** The image kinds a revealed attachment is shown as; anything else is never drawn. */
const SHOWN = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

/** A revealed held photo as a Blob of a kind the screen draws; null for any other kind. */
export function heldBlob(got: HeldBytes | null | undefined): Blob | null {
  const kind = String(got?.media_type ?? "").toLowerCase().split(";")[0]!.trim();
  if (!got || !SHOWN.has(kind) || typeof got.bytes_b64 !== "string") return null;
  try {
    const bin = atob(got.bytes_b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return new Blob([bytes], { type: kind });
  } catch {
    return null;
  }
}

/** A held attachment's bytes, only once revealed: the hub refuses any other. */
export async function readAttachment(request: string, message: string, part: number): Promise<HeldBytes> {
  const f = fixture();
  if (f) return f.attachment({ request, message, part });
  return hubRead<HeldBytes>("assistant.request.attachment", { request, message, part });
}

/**
 * A contact's full thread, newest last: with the person, or with their agent. `before`: Earlier messages, from each
 * thread's own cursor (`ThreadPage.cursors`), so one thread's numbers never stand for another's.
 */
export async function readThread(contact: string, view: "messages" | "agent", before?: Record<string, number>, owner = false): Promise<ThreadPage> {
  const f = fixture();
  if (f) return structuredClone(f.threads[`${contact}:${view}`] ?? { messages: [], more: false });
  const earlier = before && Object.keys(before).length > 0 ? { before } : {};
  const got = await hubRead<Record<string, unknown>>("assistant.contact.thread", { contact, view, ...earlier, limit: 200 });
  return threadFromAnswer(got, view, 200, { contact, owner });
}
