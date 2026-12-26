// An outward draft (`PartSpec::OutwardDraft`, NI-P3): an email, a calendar invite or a message an integration sends
// once the member approves it, edited in place first. Here, the pure reading of such a part, the member's edit of it
// and the patch that edit sends (`ask.edit`, `kind: "outward_draft"`): recipients, subject and body as typed, and the
// attachments taken off by their place in the list (0-based `remove_attachments`), so an edit never names an
// attachment or a Deliverable the hub did not put there. The hub sends what it holds once the answer is yes. Pure.

import { clean, idOf, readFacts } from "./preflightApproval";
import type { Fact } from "./preflightApproval";

type Obj = Record<string, unknown>;
const s = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "");
const o = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

export const OUTWARD_DRAFT = "outward_draft";

export type OutwardChannel = "email" | "calendar_invite" | "message";

/** The record's bounds (`PartSpec::missing`), checked here before an edit goes. */
export const MOST_RECIPIENTS = 32;
export const MOST_RECIPIENT = 254;
export const MOST_SUBJECT = 300;
export const MOST_BODY = 64_000;

export interface OutwardAttachment {
  /** Its place in the part's own list, as the hub counts it (`remove_attachments`): kept even past a nameless entry. */
  index: number;
  name: string;
  deliverable: string;
  attachment: string;
  mediaType: string;
  size: number | null;
}

export interface OutwardDraft {
  channel: OutwardChannel;
  to: string[];
  cc: string[];
  subject: string;
  body: string;
  fromLabel: string;
  integration: string;
  profile: string;
  attachments: OutwardAttachment[];
  /** How many attachments the part holds on the wire, named or not: what an index is checked against. */
  attachmentCount: number;
  eventMeta: Fact[];
  outwardKind: string;
  outwardActionId: string;
  editedByMember: boolean;
}

/** Characters as the record counts them (Unicode scalar values), never UTF-16 units. */
export const chars = (v: string): number => [...v].length;

/** A body as it was written: its lines kept, control characters other than a line break or a tab gone. */
const bodyOf = (v: unknown): string =>
  [
    ...s(v)
      .replace(/\r\n?/g, "\n")
      .replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, ""),
  ]
    .slice(0, MOST_BODY)
    .join("");

const recipientsOf = (v: unknown): string[] =>
  list(v)
    .map((r) => clean(r, MOST_RECIPIENT))
    .filter(Boolean)
    .slice(0, MOST_RECIPIENTS);

function readAttachment(raw: unknown, index: number): OutwardAttachment | null {
  const r = o(raw);
  const name = clean(r.name, 160);
  if (!name) return null;
  const size = typeof r.size === "number" && Number.isFinite(r.size) && r.size >= 0 ? Math.trunc(r.size) : null;
  return { index, name, deliverable: idOf(r.deliverable), attachment: idOf(r.attachment), mediaType: clean(r.media_type, 80), size };
}

export function readOutwardDraft(spec: unknown, part?: unknown): OutwardDraft {
  const x = o(spec);
  const ch = s(x.channel);
  return {
    channel: ch === "calendar_invite" || ch === "message" ? ch : "email",
    to: recipientsOf(x.to),
    cc: recipientsOf(x.cc),
    subject: clean(x.subject, MOST_SUBJECT),
    body: bodyOf(x.body),
    fromLabel: clean(x.from_label, 160),
    integration: clean(x.integration_id, 128),
    profile: clean(x.profile, 120),
    // Indexed on the wire list first, then the nameless left out: an index always names the hub's own entry.
    attachments: list(x.attachments)
      .slice(0, 16)
      .map((a, i) => readAttachment(a, i))
      .filter((a): a is OutwardAttachment => !!a),
    attachmentCount: Math.min(16, list(x.attachments).length),
    eventMeta: readFacts(x.event_meta, 8),
    outwardKind: clean(x.outward_kind, 64),
    outwardActionId: idOf(x.outward_action_id),
    editedByMember: o(part).edited_by_member === true,
  };
}

export const isOutwardDraftSpec = (spec: unknown): boolean => s(o(spec).kind) === OUTWARD_DRAFT;
export const isOutwardDraftPart = (part: unknown): boolean => isOutwardDraftSpec(o(part).spec);

/** The channel, named where no integration is. */
export const channelWord = (c: OutwardChannel): string => (c === "calendar_invite" ? "Calendar invite" : c === "message" ? "Message" : "Email");

/** Its icon, drawn on the integration that sends it. */
export const channelIcon = (c: OutwardChannel): string => (c === "calendar_invite" ? "i-cal" : c === "message" ? "i-bubble" : "i-mail");

/** The integrations an outward draft names, as the member knows them; any other in words from its id. */
const INTEGRATION_LABELS: Record<string, string> = {
  emails: "Email",
  "google-workspace": "Google Workspace",
  fastmail: "Fastmail",
  "apple-calendar": "Apple Calendar",
  vdirsyncer: "Calendar & Contacts",
  gmail: "Gmail",
};

/** The integration that sends a draft, by its friendly name (`google-workspace` reads `Google Workspace`); "" for none. */
export function integrationLabel(id: string): string {
  const k = id.trim().toLowerCase();
  if (!k) return "";
  if (INTEGRATION_LABELS[k]) return INTEGRATION_LABELS[k];
  return k
    .split(/[-_.\s]+/)
    .filter(Boolean)
    .map((w) => w[0]!.toUpperCase() + w.slice(1))
    .join(" ");
}

/** What each field of a draft is called on its channel: an email's To, Cc, Subject and Body; an invite's Attendees, Optional, Event and Notes. */
export interface FieldLabels {
  to: string;
  cc: string;
  subject: string;
  body: string;
}
export const fieldLabels = (c: OutwardChannel): FieldLabels =>
  c === "calendar_invite"
    ? { to: "Attendees", cc: "Optional", subject: "Event", body: "Notes" }
    : c === "message"
      ? { to: "To", cc: "Cc", subject: "Subject", body: "Message" }
      : { to: "To", cc: "Cc", subject: "Subject", body: "Body" };

/** Its send button. */
export const sendLabel = (c: OutwardChannel): string => (c === "calendar_invite" ? "Send invite" : c === "message" ? "Send message" : "Send email");

/** Its heading where the asker gave no question of their own. */
export const draftHeading = (c: OutwardChannel): string => (c === "calendar_invite" ? "Send this invite?" : c === "message" ? "Send this message?" : "Send this email?");

/** What a row in Inbox prints for one: no tick, it is read and sent from its ask. */
export const OUTWARD_ROW = "Review draft";

/** The member's edit of a draft, as it stands: what each field reads now, and the attachments taken off (by index). */
export interface DraftEdit {
  to: string[];
  cc: string[];
  subject: string;
  body: string;
  removed: number[];
}

/** An edit that changes nothing yet: the draft as the hub holds it. */
export const editOf = (d: Pick<OutwardDraft, "to" | "cc" | "subject" | "body">): DraftEdit => ({ to: [...d.to], cc: [...d.cc], subject: d.subject, body: d.body, removed: [] });

/** The address of `Name <addr>`, or a bare one, as the hub reads it (`outward_email_cal::address_of`). */
export function addressOf(entry: string): string {
  const e = entry.trim();
  const open = e.lastIndexOf("<");
  const close = e.lastIndexOf(">");
  return open >= 0 && close > open ? e.slice(open + 1, close).trim() : e;
}

/** Whether the hub would send to it (`outward_email_cal::is_address`): checked here, as an answered draft is never edited. */
export function isAddress(entry: string): boolean {
  const a = addressOf(entry);
  const at = a.indexOf("@");
  const domain = a.slice(at + 1);
  return at > 0 && domain.includes(".") && !domain.startsWith(".") && !domain.endsWith(".") && !/[\s<>,;"]/.test(a) && !/[\u0000-\u001f\u007f-\u009f]/.test(entry);
}

/** One person as the card reads them: their name, where the entry gives one, then the address it goes to. */
export interface Person {
  name: string;
  address: string;
}

/**
 * `Name <addr>` as a name and its address, its quotes taken off; a bare address has no name. An entry whose name holds
 * an address of its own (`"dana@…" <someone@else>`) is never taken apart: it reads as it was written, brackets and all,
 * so a name is never read as where it goes. Nor is one with words after the address, which would go unread.
 */
export function personOf(entry: string): Person {
  const m = /^\s*(.*?)\s*<([^<>]*)>\s*$/.exec(entry);
  if (!m || !m[2]!.trim()) return { name: "", address: entry.trim() };
  const name = m[1]!.replace(/^"(.*)"$/, "$1").replace(/\\(["\\])/g, "$1").trim();
  if (/[@<>]/.test(name)) return { name: "", address: entry.trim() };
  return { name, address: m[2]!.trim() };
}

const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const DAYS = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/** A month by its name or its first letters (three or more); -1 for any other word. */
const monthAt = (word: string): number => (word.length < 3 ? -1 : MONTHS.findIndex((m) => m.startsWith(word.toLowerCase())));

/**
 * A time that says its offset (`2027-01-08T23:30:00Z`, `2027-01-08T20:00:00-05:00`): a moment, not a clock's reading.
 * With a space for its `T` it says its seconds too: `2027-01-08 10:00-10:30` is from one time to another.
 */
const MOMENT = /^(\d{4}-\d{2}-\d{2})(?:T|\s(?=\d{2}:\d{2}:))(\d{2}:\d{2})(?::\d{2}(?:\.\d+)?)?(Z|[+-]\d{2}:\d{2})$/i;
/** An offset after a time written any other way (`8 Jan 2027, 23:30 UTC`): no shape the hub reads, so no day is read off it. */
const OFFSET = /:\d{2}(?:\s*[ap]m)?(?:\s*\(?(?:z|utc|gmt)\b|\s*\+\d|\s+-\d)/i;

/**
 * The month (from 0) and day a moment falls on where the invite is: on the clock of its Time zone fact, read as the hub
 * reads it (`outward_email_cal::when_of`: its first word, a name like `Europe/Tallinn`). None where there is no such zone.
 */
function dayInZone([, date, time, offset]: RegExpExecArray, zone: string | undefined): [number, number] | null {
  const name = zone?.split(/\s+/)[0];
  if (!name || !/^[a-z]/i.test(name)) return null;
  const [y, m, d, h, min] = `${date}-${time!.replace(":", "-")}`.split("-").map(Number) as [number, number, number, number, number];
  const clock = Date.UTC(y, m - 1, d, h, min);
  // A date there is none of (31 Feb) would roll over into another: it is no day at all.
  if (new Date(clock).toISOString().slice(0, 16) !== `${date}T${time}`) return null;
  const [oh, om] = /z/i.test(offset!) ? [0, 0] : (offset!.slice(1).split(":").map(Number) as [number, number]);
  const ahead = (oh * 60 + om) * 60_000 * (offset!.startsWith("-") ? -1 : 1);
  try {
    const parts = new Intl.DateTimeFormat("en-US", { timeZone: name, month: "numeric", day: "numeric" }).formatToParts(clock - ahead);
    const at = (type: string) => Number(parts.find((p) => p.type === type)?.value);
    return [at("month") - 1, at("day")];
  } catch {
    return null; // no zone of that name
  }
}

/**
 * The day an invite starts, for the leaf beside its title: read off its Start fact in the shapes the hub sends an invite
 * from (`outward_email_cal::clock_of`: `Fri 8 Jan 2027, 10:00`, `Jan 8, 2027 10:00`, `2027-01-08 10:00`). One that says
 * its offset is that moment on the clock of the invite's own Time zone, as it goes out: 23:30Z on the 8th is the 9th in
 * Tallinn. None for any other: `08/01/2027` is two different days, so no leaf is drawn rather than one that may be wrong.
 */
export function startDay(facts: readonly Pick<Fact, "label" | "value">[]): { month: string; day: string } | null {
  const fact = (labels: RegExp) => facts.find((f) => labels.test(f.label.trim()))?.value.trim();
  const said = fact(/^(starts?|start time|when)$/i);
  if (!said) return null;
  const moment = MOMENT.exec(said);
  if (!moment && OFFSET.test(said)) return null;
  const iso = /^(\d{4})-(\d{2})-(\d{2})(?:[T\s]|$)/.exec(said);
  const dayFirst = /^(?:[a-z]+,?\s+)?(\d{1,2})\s+([a-z]+)\.?,?\s+\d{4}\b/i.exec(said);
  const monthFirst = /^(?:[a-z]+,?\s+)?([a-z]+)\.?\s+(\d{1,2}),?\s+\d{4}\b/i.exec(said);
  const [month, day] = moment ? (dayInZone(moment, fact(/^(time ?zone|zone)$/i)) ?? [-1, 0]) : iso ? [Number(iso[2]) - 1, Number(iso[3])] : dayFirst ? [monthAt(dayFirst[2]!), Number(dayFirst[1])] : monthFirst ? [monthAt(monthFirst[1]!), Number(monthFirst[2])] : [-1, 0];
  const name = MONTHS[month];
  if (!name || day < 1 || day > DAYS[month]!) return null;
  return { month: name[0]!.toUpperCase() + name.slice(1, 3), day: String(day) };
}

/**
 * Text cut at the commas, semicolons and line breaks between recipients, never inside a quoted name or `<…>`; `open`
 * says it ends inside one, so what is typed there is not finished.
 */
function cutRecipients(text: string): { parts: string[]; cuts: number; open: boolean } {
  const parts: string[] = [""];
  let quoted = false;
  let angled = false;
  for (const c of text) {
    if (c === "\n" || c === "\r") quoted = angled = false;
    else if (c === '"' && !angled) quoted = !quoted;
    else if (c === "<" && !quoted) angled = true;
    else if (c === ">") angled = false;
    if (/[,;\n\r]/.test(c) && !quoted && !angled) parts.push("");
    else parts[parts.length - 1] += c;
  }
  return { parts, cuts: parts.length - 1, open: quoted || angled };
}

/** Whether what is typed so far ends a recipient: a comma, a semicolon or a line break outside a name. */
export const endsRecipient = (text: string): boolean => {
  const { cuts, open } = cutRecipients(text);
  return cuts > 0 && !open;
};

/**
 * Recipients typed or pasted into a field, each once: `Name <addr>` kept whole, its name's comma too where it is
 * quoted; bare addresses parted by spaces alone each their own.
 */
export function splitRecipients(text: string): string[] {
  const out: string[] = [];
  for (const part of cutRecipients(text).parts) {
    const words = part.trim().split(/\s+/);
    for (const r of words.length > 1 && words.every(isAddress) && !/[<>"]/.test(part) ? words : [part]) {
      const t = clean(r, MOST_RECIPIENT);
      if (t && !out.some((x) => x.toLowerCase() === t.toLowerCase())) out.push(t);
    }
  }
  return out;
}

/** A list with typed addresses added, each once, at most `MOST_RECIPIENTS`. */
export function addRecipients(was: readonly string[], text: string): string[] {
  const out = [...was];
  for (const r of splitRecipients(text)) if (!out.some((x) => x.toLowerCase() === r.toLowerCase())) out.push(r);
  return out.slice(0, MOST_RECIPIENTS);
}

const same = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((x, i) => x === b[i]);

/** Whether an edit differs from the draft it was made on (its body trimmed, as the hub keeps it). */
export const editDirty = (d: Pick<OutwardDraft, "to" | "cc" | "subject" | "body">, e: DraftEdit): boolean =>
  !same(d.to, e.to) || !same(d.cc, e.cc) || d.subject !== e.subject.trim() || d.body.trim() !== e.body.trim() || e.removed.length > 0;

/**
 * The `ask.edit` patch an edit sends: only the fields it changed, attachments removed by their 0-based place among the
 * draft's (in range, each once, in order). None when it changes nothing.
 */
export function draftPatch(d: Pick<OutwardDraft, "to" | "cc" | "subject" | "body" | "attachmentCount">, e: DraftEdit): Record<string, unknown> | null {
  const patch: Record<string, unknown> = { kind: OUTWARD_DRAFT };
  if (!same(d.to, e.to)) patch.to = [...e.to];
  if (!same(d.cc, e.cc)) patch.cc = [...e.cc];
  if (d.subject !== e.subject.trim()) patch.subject = e.subject.trim();
  // The hub trims the body: one that differs only in its spaces is no change, and goes trimmed.
  if (d.body.trim() !== e.body.trim()) patch.body = e.body.trim();
  const removed = [...new Set(e.removed.filter((i) => Number.isInteger(i) && i >= 0 && i < d.attachmentCount))].sort((a, b) => a - b);
  if (removed.length) patch.remove_attachments = removed;
  return Object.keys(patch).length > 1 ? patch : null;
}

/**
 * Why an edit cannot go yet, in a few words; "" when it can: the record's own bounds, and, for an email or an invite,
 * recipients the hub can send to (a message may go to a name).
 */
export function editFault(e: DraftEdit, channel: OutwardChannel = "email"): string {
  if (!e.to.length) return "Add a recipient";
  if (e.to.length > MOST_RECIPIENTS || e.cc.length > MOST_RECIPIENTS) return `At most ${MOST_RECIPIENTS} recipients`;
  if ([...e.to, ...e.cc].some((r) => chars(r) > MOST_RECIPIENT)) return "Recipient too long";
  const bad = channel === "message" ? undefined : [...e.to, ...e.cc].find((r) => !isAddress(r));
  if (bad !== undefined) return `Not an address: ${bad}`;
  const subject = e.subject.trim();
  if (!subject) return "Add a subject";
  if (chars(subject) > MOST_SUBJECT) return `Subject over ${MOST_SUBJECT} characters`;
  if (/[\u0000-\u001f\u007f]/.test(subject)) return "Subject on one line";
  if (!e.body.trim()) return "Add a message";
  if (chars(e.body.trim()) > MOST_BODY) return "Message too long";
  return "";
}

/** A file's name longer than this takes a whole row: half of one would break it. */
const HALF_ROW_NAME = 26;

/**
 * Which of the files take a whole row of the tiles, the rest going two to a row: a long name does, and so does a short
 * one with no short one after it to share its row. In their own order, every row reaches both edges, whatever is attached
 * or taken off.
 */
export function wholeRows(names: readonly string[]): boolean[] {
  const whole = names.map((n) => chars(n) > HALF_ROW_NAME);
  for (let i = 0; i < whole.length; i++) {
    if (whole[i]) continue;
    if (whole[i + 1] === false) i++;
    else whole[i] = true;
  }
  return whole;
}

/** A file's size, short: `840 B`, `12 KB`, `3.4 MB`. */
export function sizeWords(bytes: number | null): string {
  if (bytes === null) return "";
  if (bytes < 1000) return `${bytes} B`;
  if (bytes < 1_000_000) return `${Math.round(bytes / 1000)} KB`;
  return `${(bytes / 1_000_000).toFixed(bytes < 10_000_000 ? 1 : 0)} MB`;
}

/** How a settled draft stands: its chip's word, its tone, and whether its outward action is kept as sent (`Logged`). */
export interface DraftDone {
  word: string;
  /** `ok` it went; `wait` nothing known yet; `no` it did not go, or is not known to have. */
  tone: "ok" | "wait" | "no";
  logged: boolean;
}

/**
 * What a settled one's answer says, truthfully. The yes used (`answer.used`) only says the hub set out to send it; how
 * that went is its outward action's (`action`, the synced `outward_action` row): `Sent` once `resolved`, `Not sent` or
 * `Not confirmed` once `cancelled` (its summary says which: `outward_email_cal::settle`), `Sending` while `open`. With
 * the yes unused, or its action not read yet, `Approved`: true either way. `Not sent` for a no or a yes that lapsed.
 */
export function draftDone(part: unknown, action?: unknown): DraftDone {
  const a = o(o(part).answer);
  const v = s(o(a.value).kind);
  if (v === "text") return { word: "Answered in words", tone: "no", logged: false };
  if ((v !== "yes" && v !== "always") || a.lapsed) return { word: "Not sent", tone: "no", logged: false };
  const used = a.used !== undefined && a.used !== null;
  const status = s(o(action).status);
  if (used && status === "resolved") return { word: "Sent", tone: "ok", logged: true };
  if (used && status === "cancelled") return { word: s(o(action).summary).startsWith("Not confirmed") ? "Not confirmed" : "Not sent", tone: "no", logged: false };
  if (used && status === "open") return { word: "Sending", tone: "wait", logged: false };
  return { word: "Approved", tone: "wait", logged: false };
}

/** Whether a draft the member approved did not go, or is not known to have: theirs to look at, unlike one they declined. */
export const sendFailed = (part: unknown, action?: unknown): boolean => {
  const a = o(o(part).answer);
  return draftDone(part, action).tone === "no" && a.used !== undefined && a.used !== null && !a.lapsed;
};

/** The revision an answer was taken at (`Answer.rev`, at its top level); none for a refusal or one without. */
export function answeredRev(a: unknown): number | undefined {
  const r = o(a);
  const rev = r.ok === true ? Number(r.rev) : NaN;
  return Number.isFinite(rev) && rev > 0 ? rev : undefined;
}

/** The attachments an edit was made over, as one key: the hub's places and what each is. */
export const attachmentsKey = (d: Pick<OutwardDraft, "attachments" | "attachmentCount">): string =>
  `${d.attachmentCount}|${d.attachments.map((a) => `${a.index}:${a.name}:${a.deliverable}:${a.attachment}`).join("|")}`;

/** Said when the draft's attachments moved under an edit (another device's edit): nothing is removed by a stale place. */
export const DRAFT_CHANGED = "Draft changed";

/**
 * Whether an edit can still go over the draft as it is now: its attachment removals name places in the list the edit
 * began on, so a list that moved since refuses them (`DRAFT_CHANGED`) rather than removing whatever sits there now.
 */
export const baseHolds = (base: { attachments: string } | null, d: Pick<OutwardDraft, "attachments" | "attachmentCount">, e: Pick<DraftEdit, "removed">): boolean =>
  !base || !e.removed.length || base.attachments === attachmentsKey(d);

/** Whether two sets of removed places are the same, in any order. */
const sameRemoved = (a: readonly number[], b: readonly number[]): boolean => {
  const x = [...new Set(a)].sort((m, n) => m - n);
  const y = [...new Set(b)].sort((m, n) => m - n);
  return x.length === y.length && x.every((v, i) => v === y[i]);
};

/** Whether two edits say the same thing (by value, not by being the same object). */
export const sameEdit = (a: DraftEdit, b: DraftEdit): boolean =>
  same(a.to, b.to) && same(a.cc, b.cc) && a.subject.trim() === b.subject.trim() && a.body.trim() === b.body.trim() && sameRemoved(a.removed, b.removed);

/**
 * What Save (or Send's save first) does with `edit`:
 * - `skip`: the same edit is saved already and the part has not caught up: nothing is sent again (a second `ask.edit`
 *   over the part as drawn before would remove a shifted attachment, or be refused), and the answer goes with the
 *   revision that save was taken at;
 * - `none`: it changes nothing: the answer goes with the revision drawn now;
 * - `refuse`: its removals name places in a list that moved since the edit began (`DRAFT_CHANGED`);
 * - `send`: the patch, with the revision the edit began at.
 */
export type SaveStep = { kind: "skip"; rev: { expect_rev?: number } } | { kind: "none" } | { kind: "refuse"; why: string } | { kind: "send"; patch: Record<string, unknown>; rev?: number };

export function saveStep(i: {
  draft: Pick<OutwardDraft, "to" | "cc" | "subject" | "body" | "attachments" | "attachmentCount">;
  edit: DraftEdit;
  saved: { edit: DraftEdit; rev?: number } | null;
  base: { rev?: number; attachments: string } | null;
}): SaveStep {
  if (i.saved && sameEdit(i.edit, i.saved.edit)) return { kind: "skip", rev: i.saved.rev !== undefined ? { expect_rev: i.saved.rev } : {} };
  // Before the patch: a list that moved so far that a removed place no longer exists would drop that removal from the
  // patch, and the draft would go with the attachment the member took off.
  if (!baseHolds(i.base, i.draft, i.edit)) return { kind: "refuse", why: DRAFT_CHANGED };
  const patch = draftPatch(i.draft, i.edit);
  if (!patch) return { kind: "none" };
  return { kind: "send", patch, rev: i.base?.rev };
}

/** An edit with what is still typed in To and Cc taken in (Send and Save never leave a typed address behind). */
export const withTyped = (e: DraftEdit, typed: { to: string; cc: string }): DraftEdit => ({
  ...e,
  to: typed.to.trim() ? addRecipients(e.to, typed.to) : e.to,
  cc: typed.cc.trim() ? addRecipients(e.cc, typed.cc) : e.cc,
});
