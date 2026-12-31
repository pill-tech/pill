// A message sent: an email as its subject and words, a text as the bubble it is. Delivered is said only where the answer
// said it; a call that merely returned was Sent. Then what was read: an inbox a letter a row, a letter on its own paper,
// chats, and what was said in one, whichever service it came by. An address or a number is said in the drawer alone.

import { dayClock } from "../../../times";
import type { ActionPresentation, Section, Status } from "../types";
import { isOwn } from "./core";
import { counted, say } from "../words";
import { at, bagsAt, clockAt, col, factRows, factsSection, gridView, isWhole, isoAt, msOf, numAt, oneLine, otherArgs, rowsOrOne, saysNothing, textAt, wholeJson } from "./records";
import type { Column, View } from "./records";
import { answerOf, bag, flagFacts, flagOf, isSayable, jsonOf, trimOf, word } from "./universal";
import type { Bag, Call, Kept, ToolCall } from "./universal";

type Shown = Omit<ActionPresentation, "raw">;

/** `Maya Lindqvist <maya@northwind.example>` as a name and an address, as the node reads it (`person`, `row_hint.rs`); an address alone, or several people, is both. */
export function person(said: string): { name: string; address: string } {
  const whole = said.trim();
  const at = whole.indexOf("<");
  const address = at >= 0 && whole.endsWith(">") && whole.indexOf("<", at + 1) < 0 ? whole.slice(at + 1, -1).trim() : "";
  if (!address) return { name: whole, address: whole };
  return { name: trimOf(whole.slice(0, at).trim(), '"', true).trim() || address, address };
}

/** An email as its program was given it: headers, a blank line, its words. */
export function readMail(raw: string): { to: string; cc: string; bcc: string; subject: string; body: string } | null {
  const text = raw.replace(/\r\n/g, "\n");
  const cut = text.indexOf("\n\n");
  if (cut < 0) return null;
  const head = (name: string) => new RegExp(`^${name}:[ \\t]*(.*)$`, "im").exec(text.slice(0, cut))?.[1]?.trim() ?? "";
  const to = head("To");
  return to ? { to, cc: head("Cc"), bcc: head("Bcc"), subject: head("Subject"), body: text.slice(cut + 2).trim() } : null;
}

/**
 * Who it went to, on the folded line: their name alone. A bare number or address is said only in the opened drawer, as
 * the node's own label never says one (`action_label.rs`, "never says what it is given").
 */
const named = (to: { name: string; address: string }): ActionPresentation["chip"] => ((to.name !== to.address || !/[+@\d]/.test(to.name)) && isSayable(to.name) && !/\d{3,}|=\?|:\/\//.test(to.name) ? { target: to.name } : null);

/** Sent, or Delivered where the answer says so of itself: never by the words that were sent (`own`), which it may say again. */
const said = (output: string, own: string): Status => {
  const b = bag(jsonOf(output));
  const status = !b ? output : word(b.status) || word(bag(b.output)?.status) || (parts(b).some((r) => r.delivered === true) ? "delivered" : notesOf(b, own).join(" "));
  return /\bdelivered\b/i.test(status) && !/\bnot\b|n['’]t\b/i.test(status) ? "delivered" : "sent";
};

/** What a service says of a thing it did, in a field: that it went, or that it is kept to go later. */
const WENT = /^(?:ok|okay|success|successful|succeeded|sent|delivered)$/i;
const KEPT = /^(?:scheduled|created|saved|updated|draft)$/i;
/** The same in a sentence, at its start (`Message sent successfully.`, `✅ Email sent! Message ID: 19a`). */
const SAYS_WENT = /^[^\p{L}\p{N}]{0,8}(?:(?:the |your )?(?:message|e-?mail|reply|text|post)s? (?:was |were |has been |have been )?(?:successfully )?(?:sent|delivered|forwarded|posted)|(?:successfully )?(?:sent|delivered|forwarded|posted|replied)|ok|success)\b/iu;
const SAYS_KEPT = /^[^\p{L}\p{N}]{0,8}(?:(?:the |your )?(?:message|e-?mail|reply|draft)s? (?:was |were |has been |have been )?(?:successfully )?(?:scheduled|created|saved|updated)|(?:successfully )?(?:scheduled|created|saved|updated))\b/iu;
/** Any word that takes some of it back. */
const DOUBTS = /n['’]t\b|\b(?:not|never|no|false|0|fail(?:ed|s|ure|ures)?|errors?|unable|cannot|denied|refused|reject(?:ed|s)?|restricted|invalid|blocked|bounced|undeliver\w{0,8}|queued|pending|only|but|except|skipped|warnings?)\b/i;
/** What a service names a message by once it has one. */
const RECEIPTS = ["id", "messageId", "message_id", "message_ids", "messageIds", "emailId", "ts", "message_ts", "message_link", "permalink"];
/** Whether a field holds anything: not where it is no, none or empty. */
const isSaidTo = (v: unknown): boolean => !!v && !(typeof v === "object" && !Object.keys(v).length);
const NOT_SENT = /^(?:an )?error\b|^(?:failed|unable|could ?n[o'’]t|cannot|(?:message|e-?mail) (?:was )?not sent)\b/i;
/** The record an answer is, and those a service puts what it says of the message in. */
const parts = (b: Bag): Bag[] => [b, ...["result", "data", "output", "message"].map((k) => bag(b[k])).filter((x) => x !== null)];
const refuses = (r: Bag): boolean => ["ok", "success", "sent"].some((k) => r[k] === false) || ["error", "errors", "isError", "failed"].some((k) => isSaidTo(r[k])) || /fail|error|reject|denied|bounce|undeliver|unsent|not[\s_-]?sent|blocked|skipped|cancell?ed/i.test(word(r.status) || word(r.state));
/** Words of one that is still on its way, or waits on somebody: neither sent nor refused. */
const WAITS = /\b(?:queued|queueing|enqueued|pending|(?:a?waiting|awaits?|needs|requires|for|under|in) (?:your |an? |the )?(?:approval|review|moderation|confirmation)|(?:approval|review|moderation|confirmation) (?:is )?(?:required|needed)|on hold|dry run|not yet sent|will be sent|sending later)\b|^held$/i;
/** A state or a key as the words it is made of (`PENDING_APPROVAL`, `queued-for-approval`, `needsApproval`). */
const spaced = (s: string): string => s.slice(0, 4_000).replace(/([a-z\d])([A-Z])/g, "$1 $2").replace(/[_-]+/g, " ").trim();
const waits = (s: string): boolean => WAITS.test(spaced(s));
/** A key that says how a thing stands, or whether somebody lets it. */
const STANDS = /\b(?:status|state|approval|review|moderation|confirmation)$/i;
/** Whether a record says that it waits: by a flag that is on (`approval_required`, `queued`), one that is off (`approved`), or how it stands (`approval_status`). */
const isWaiting = (r: Bag): boolean =>
  Object.entries(r).some(([k, v]) => {
    if (v === false) return k === "approved";
    if (v === true || v === "true") return waits(k);
    return typeof v === "string" && STANDS.test(spaced(k)) && (waits(v) || /^(?:required|needed|requested)$/i.test(v));
  });
/** The hub's own word for a message it did not send (`Output`, `event.rs`): it asked the member first, or waits for that answer. */
const KEPT_BACK = /^(?:raised|skipped|queued)$/;
/** Whether an answer's record says that what it is of has not gone yet. */
const stillWaits = (b: Bag): boolean => [...parts(b), ...["approval", "review", "moderation"].map((k) => bag(b[k])).filter((x) => x !== null)].some((r) => isWaiting(r) || KEPT_BACK.test(word(r.kind)));
/** The fields a service says in how a thing stands. */
const STATES = ["status", "state", "delivery_status", "deliveryStatus", "message_status", "messageStatus"];
const statesOf = (all: readonly Bag[]): string[] => all.flatMap((r) => STATES.map((k) => word(r[k]))).filter(Boolean);
/** What a service says beside its answer, in a sentence. One that only says the message again (`own`) says nothing of it. */
const NOTES = ["message", "result", "text", "detail", "details", "note", "info"];
const notesOf = (b: Bag, own: string): string[] => NOTES.map((k) => word(b[k]).trim()).filter((s) => s && s !== own.trim());
/** Whether an answer says outright that nothing was sent, or that it is not sent yet. */
function refused(output: string, own: string): boolean {
  const json = jsonOf(output);
  const all = (Array.isArray(json) ? json : [json]).map(bag).filter((b) => b !== null);
  if (!all.length) return NOT_SENT.test(output.trim()) || (output.trim() !== own.trim() && waits(output));
  return all.some((b) => parts(b).some(refuses) || stillWaits(b) || [...statesOf(parts(b)), ...notesOf(b, own)].some(waits));
}
/**
 * What an answer says became of a message: it went, or it is kept (a draft, one to go later). Null where it says neither:
 * a service may refuse one in an answer like any other (Telegram's do), so what is not known to be a yes is never taken for one.
 * `own`: the words that were sent, which an answer may say again.
 */
function fateOf(output: string, own: string): "sent" | "kept" | null {
  if (saysNothing(output)) return "sent";
  const doubted = (text: string) => DOUBTS.test(spaced(text)) || waits(text);
  const said = (text: string) => (doubted(text) ? null : SAYS_WENT.test(text) ? "sent" : SAYS_KEPT.test(text) ? "kept" : null);
  const json = jsonOf(output);
  if (json === undefined) return said(output.trim());
  const b = bag(json);
  if (!b) return null;
  const all = parts(b);
  if (all.some(refuses) || stillWaits(b) || all.some((r) => isSaidTo(r.reason))) return null;
  const states = statesOf(all);
  if (states.some((s) => !WENT.test(s) && !KEPT.test(s))) return null;
  // A yes beside a doubt is no yes (`{ "ok": true, "message": "Queued for approval" }`).
  if (notesOf(b, own).some(doubted)) return null;
  if (states.some((s) => KEPT.test(s)) || all.some((r) => isSaidTo(r.scheduled_message_id))) return "kept";
  if (states.length || all.some((r) => ["ok", "success", "sent"].some((k) => r[k] === true) || RECEIPTS.some((k) => isSaidTo(r[k])))) return "sent";
  return ["result", "message", "text"].map((k) => said(word(b[k]))).find(Boolean) ?? null;
}
/**
 * Whether a `channel_send`'s answer can be read at all: the hub's is a record (`Output`, `crates/proto/src/event.rs`), and
 * `refused` finds in it one held or left out. A script's step may be cut before it says which, and an error leaves words alone.
 */
const isRecord = (output: string): boolean => bag(jsonOf(output)) !== null;
/** What came back of a message that is not known to have gone, under it: why, in the service's own words. */
const answered = (output: string, how: Kept): Section[] => answerOf(output, [], how).sections;

/** What the hub says of a message it kept back: the ask it waits on, by its name and how it stands, and why. */
function keptBack(output: string): Section[] {
  const b = bag(bag(jsonOf(output))?.output);
  if (!b || !KEPT_BACK.test(word(b.kind))) return [];
  const reason = word(b.reason).trim();
  const ask = bag(b.ask);
  const id = /\bask_[0-9A-HJKMNP-TV-Z]{26}\b/.exec(word(ask?.id) || reason)?.[0];
  // Named by the card over it, the ask's id is no word of the reason.
  const why = reason.replace(/\b(?:ask )?ask_[0-9A-HJKMNP-TV-Z]{26}\b/g, "the ask");
  return [
    ...(ask || id ? [{ kind: "card" as const, title: id ? "" : word(ask?.title), glyph: "i-ask", hue: "rest" as const, state: say("thread.native.tool.state.proposed"), ...(id ? { id } : {}) }] : []),
    ...factsSection(factRows([[col("reason"), why.charAt(0).toUpperCase() + why.slice(1)]])),
  ];
}

export function message(call: Call, output: string, state: string): Shown | null {
  // Its program ended well, so it went unless it says that it did not: why is then under it.
  const went = (body: string): { status: Status | undefined; why: Section[] } => {
    const no = state === "done" && refused(output, body);
    return { status: state === "done" && !no ? said(output, body) : undefined, why: no ? unsent() : [] };
  };
  const unsent = (): Section[] => {
    const kept = call.kind === "tool" && isOwn(call) ? keptBack(output) : [];
    return kept.length ? kept : answered(output, {});
  };
  if (call.kind === "cli") {
    const verb = call.words.slice(0, 2).join(" ");
    if (call.integration === "emails" && /^(?:message|template) (?:send|write)$/.test(verb)) {
      const mail = readMail(call.words[2] ?? "");
      if (!mail) return null;
      const to = person(mail.to);
      const { status, why } = went(mail.body);
      return { chip: named(to), subject: null, person: to, facts: factRows([[say("thread.native.fact.cc"), person(mail.cc).name], [col("bcc"), person(mail.bcc).name]]), status, sections: [{ kind: "mail", subject: mail.subject, body: mail.body }, ...why] };
    }
    const to = flagOf(call, "to");
    const body = flagOf(call, "text") || flagOf(call, "message");
    if (call.words[0] !== "send" || !to || !body) return null;
    const { status, why } = went(body);
    return { chip: named(person(to)), subject: null, person: person(to), facts: [], sections: [{ kind: "bubble", body, ...(status ? { said: status } : {}) }, ...why] };
  }
  if (call.tool !== "channel_send") return null;
  const to = word(call.args.to) || word(call.args.channel);
  const many = Array.isArray(call.args.messages) ? call.args.messages.map(word) : [word(call.args.text) || word(call.args.message)];
  const body = many.filter(Boolean).join("\n\n");
  if (!body) return null;
  const { status, why } = went(body);
  return { chip: to ? named(person(to)) : null, subject: null, ...(to ? { person: person(to) } : {}), facts: [], sections: [{ kind: "bubble", body, ...(status && isRecord(output) ? { said: status } : {}) }, ...why] };
}

// ------------------------------------------------------------------------------------------------------ what was read

/** How many of a thing of these services there are, in the app's words. */
const some = (what: "messages" | "chats" | "emails" | "unread", n: number): string => (n === 1 && what !== "unread" ? say(`thread.native.int.count.${what}.one`) : say(`thread.native.int.count.${what}.many`, { n }));

/** People as a letter's headers hold them, whichever program read it: `[{ name, email }]`, `{ name, addr }`, an address, or a list of them. */
function people(v: unknown): Array<{ name: string; address: string }> {
  return (Array.isArray(v) ? v : [v]).flatMap((x) => {
    const said = word(x).trim();
    if (said) return [person(said.slice(0, 2_000))];
    const address = textAt(x, "email", "addr", "address", "emailAddress.address");
    const name = textAt(x, "name", "displayName", "emailAddress.name");
    return name || address ? [{ name: name || address, address: address || name }] : [];
  });
}
const namesOf = (v: unknown): string => people(v).map((p) => p.name).join(", ");
/** The first of these keys that holds anyone. */
const whoAt = (r: Bag, ...keys: string[]): unknown => keys.map((k) => at(r, k)).find((v) => people(v).length);

const DATES = ["date", "receivedAt", "sentAt", "internalDate", "receivedDateTime"];
/** Whether a letter is unread, where its flags or its labels are there to say. */
function isUnread(r: Bag): boolean | undefined {
  if (typeof r.isUnread === "boolean" || typeof r.unread === "boolean") return r.isUnread === true || r.unread === true;
  if (Array.isArray(r.flags)) return !r.flags.some((f) => word(f).toLowerCase().replace(/^[\\$]/, "") === "seen");
  if (Array.isArray(r.labelIds)) return r.labelIds.includes("UNREAD");
  return undefined;
}
const isLetter = (r: Bag): boolean => typeof r.subject === "string" && !!whoAt(r, "from", "sender", "headers.from");

/** A thread of Gmail's as one row of an inbox: its newest letter, unread where any of it is. */
function threadRow(t: Bag): Bag | null {
  const all = bagsAt(t, "messages");
  const last = all.at(-1);
  if (!last || !isLetter(last)) return null;
  return { ...last, isUnread: all.some((m) => isUnread(m) === true), viewUrl: t.viewUrl, many: numAt(t, "messageCount") ?? all.length };
}

const inboxColumns = (): readonly Column[] => [
  { label: col("from"), of: (r) => namesOf(whoAt(r, "from", "sender")) },
  { label: col("subject"), of: (r) => oneLine(word(r.subject)) || "–", main: true },
  { label: col("unread"), of: (r) => isUnread(r) === true, as: "flag" },
  { label: col("attachment"), of: (r) => r.hasAttachment === true || (Array.isArray(r.attachments) && r.attachments.length > 0), as: "flag" },
  { label: col("date"), of: (r) => isoAt(r, ...DATES), as: "time" },
];

function inbox(rows: Bag[]): View | null {
  if (!rows.every(isLetter)) return null;
  const unread = rows.filter((r) => isUnread(r) === true).length;
  const view = gridView(rows, some("emails", rows.length), inboxColumns(), [], (r) => r.viewUrl);
  // Said as how many, so never once more as what they all are.
  return view && { ...view, tally: [some("emails", rows.length), ...(unread ? [some("unread", unread)] : []), ...(view.tally ?? []).slice(1).filter((t) => !t.startsWith(col("unread")))] };
}

/** The words of a page, where a letter came as nothing else: its marks taken out, a break where a block ends. */
export function wordsOfHtml(html: string): string {
  let out = "";
  const text = html.slice(0, 400_000);
  // Its capitals alone, so a place in one is the same place in the other.
  const lower = text.replace(/[A-Z]+/g, (c) => c.toLowerCase());
  for (let i = 0; i < text.length; ) {
    const open = text.indexOf("<", i);
    if (open < 0) {
      out += text.slice(i);
      break;
    }
    out += text.slice(i, open);
    const named = /^<(\/?)([a-z][a-z\d]{0,10})/.exec(lower.slice(open, open + 14));
    const hidden = named && !named[1] && /^(?:style|script|head|title)$/.test(named[2]!) ? named[2]! : "";
    const from = hidden ? lower.indexOf(`</${hidden}`, open) : lower.startsWith("<!--", open) ? lower.indexOf("--", open + 4) : open;
    const close = from < 0 ? -1 : text.indexOf(">", from);
    if (close < 0) break;
    if (named && /^(?:br|p|div|tr|li|h[1-6]|table|ul|ol|blockquote)$/.test(named[2]!)) out += "\n";
    i = close + 1;
  }
  const NAMED: Readonly<Record<string, string>> = { nbsp: " ", lt: "<", gt: ">", quot: '"', apos: "'", amp: "&", zwnj: "", shy: "", copy: "©", mdash: "—", ndash: "–", hellip: "…", rsquo: "’", lsquo: "‘", rdquo: "”", ldquo: "“" };
  return tidy(
    out.replace(/&(?:#(\d{1,7})|#x([\da-f]{1,6})|([a-z]{2,6}));/gi, (whole, dec: string, hex: string, name: string) => {
      if (name) return Object.hasOwn(NAMED, name.toLowerCase()) ? NAMED[name.toLowerCase()]! : whole;
      const n = dec ? Number(dec) : parseInt(hex, 16);
      return n > 0 && n <= 0x10ffff && !(n >= 0xd800 && n < 0xe000) ? String.fromCodePoint(n) : "";
    }),
  );
}
/** A letter's words with the empty lines its layout left in them at one apiece. */
const tidy = (body: string): string => {
  const out: string[] = [];
  for (const l of body.replace(/\r/g, "").replace(/[\u200b-\u200d\u2060\ufeff\u034f\u00ad]/g, "").split("\n")) {
    const said = l.trimEnd();
    if (said.trim() || out.at(-1)) out.push(said.trim() ? said : "");
  }
  return out.join("\n").trim();
};

/** One letter: who it is from, whom else it went to, and it on its own paper. */
function letter(r: Bag): View | null {
  if (!isLetter(r)) return null;
  const from = people(whoAt(r, "from", "sender", "headers.from"))[0]!;
  const body = tidy(textAt(r, "text", "plaintextBody", "body", "textBody")) || wordsOfHtml(textAt(r, "html", "htmlBody")) || textAt(r, "snippet", "preview");
  const files = [...bagsAt(r, "attachments"), ...bagsAt(r, "parts").filter((p) => p.role === "attachment")].map((a) => textAt(a, "filename", "name")).filter(Boolean);
  const to = namesOf(whoAt(r, "to", "toRecipients", "headers.to"));
  const cc = namesOf(whoAt(r, "cc", "ccRecipients", "headers.cc"));
  return {
    person: from,
    subject: null,
    facts: factRows([[col("to"), oneLine(to)], [say("thread.native.fact.cc"), oneLine(cc)], [col("date"), clockAt(r, ...DATES)], [col("attachments"), oneLine(files.join(", "))]]),
    sections: [{ kind: "mail", subject: word(r.subject), body }],
  };
}
/** A letter as himalaya prints one: its headers, a line for each part with what it is set in under it, then its words. */
function printedLetter(output: string): View | null {
  const lines = output.replace(/\r/g, "").split("\n");
  const over = lines.findIndex((l) => !l.trim());
  if (over < 2 || over > 200) return null;
  const head: Record<string, string> = {};
  for (const l of lines.slice(0, over)) {
    const m = /^([A-Za-z][A-Za-z-]{0,30}):[ \t]*(\S.*)?$/.exec(l);
    if (m) head[m[1]!.toLowerCase()] = m[2] ?? "";
    else if (!/^\s/.test(l)) return null;
  }
  const own = (k: string) => (Object.hasOwn(head, k) ? head[k]! : "");
  if (!own("from") || !Object.hasOwn(head, "subject")) return null;
  const body: string[] = [];
  let set = false;
  for (const l of lines.slice(over + 1)) {
    if (/^\[[\d.]{1,12}\] [\w.+-]{1,60}\/[\w.+-]{1,80}(?: |$)/.test(l)) set = true;
    else if (!(set && /^ {4}Content-[\w-]{1,40}:/.test(l))) (set = false), body.push(l);
  }
  const when = Date.parse(own("date"));
  return letter({ from: own("from"), to: own("to"), cc: own("cc"), subject: own("subject"), text: body.join("\n"), ...(Number.isFinite(when) ? { date: when } : {}) });
}

const FILES = ["attachments", "attachment", "files", "file_paths", "attachment_paths"];
/** What was sent with a letter, by name: a path's own last word. One given as its bytes has none, and is counted. */
function filesSaid(a: Bag): string {
  const all = FILES.flatMap((k) => (Array.isArray(a[k]) ? a[k] : isSaidTo(a[k]) ? [a[k]] : []));
  const names = all.map((f) => {
    // An address may hold a key in its query.
    const at = (word(f) || textAt(f, "filename", "fileName", "name", "path", "url")).replace(/^(https?:[^?#]*)[?#].*$/s, "$1");
    return at.length <= 400 && !/^data:|\n/.test(at) ? (at.split(/[\\/]/).filter(Boolean).at(-1) ?? "") : "";
  });
  const unnamed = names.filter((n) => !n).length;
  return [...names.filter(Boolean), ...(unnamed ? [counted("file", unnamed)] : [])].join(", ");
}
const TO = ["to", "toRecipients"];
const CC = ["cc", "ccRecipients"];
const BCC = ["bcc", "bccRecipients"];
const FROM = ["from", "from_email", "fromEmail", "sender", "send_as", "sendAs"];
const BODY = ["body", "text", "textBody", "plaintextBody", "bodyText"];
const HTML = ["htmlBody", "html"];

/** What was sent through a mail service's own tool, or drafted: as `emails` sends one. A draft is not said to be sent, nor is one the answer does not say was. */
function mailWritten(call: ToolCall, output: string, state: string, how: Kept): View | null {
  const a = call.args;
  const to = people(whoAt(a, ...TO));
  const body = tidy(textAt(a, ...BODY)) || wordsOfHtml(textAt(a, ...HTML));
  // With nobody it is to and no subject it is a chat's own (`spoken`).
  if (!/(?:send|reply|forward|draft)/.test(call.tool) || !(word(a.subject) || (body && to.length))) return null;
  const draft = /draft/.test(call.tool);
  const who = (keys: readonly string[]) => oneLine(namesOf(whoAt(a, ...keys)));
  const fate = state === "done" ? fateOf(output, body) : null;
  return {
    ...(to[0] ? { person: to.length === 1 ? to[0] : { name: to.map((p) => p.name).join(", "), address: to.map((p) => p.address).join(", ") } } : {}),
    subject: null,
    facts: [
      ...factRows([[col("from"), who(FROM)], [say("thread.native.fact.cc"), who(CC)], [col("bcc"), who(BCC)], [col("attachments"), oneLine(filesSaid(a))]]),
      ...otherArgs(a, ["subject", ...TO, ...CC, ...BCC, ...FROM, ...FILES, ...BODY, ...HTML]),
    ],
    ...(fate === "sent" && !draft && /send/.test(call.tool) ? { status: "sent" as const } : {}),
    sections: [{ kind: "mail", subject: word(a.subject), body }, ...(state === "done" && !fate ? answered(output, how) : [])],
    given: true,
  };
}

function mail(call: Call, output: string, state: string, how: Kept): View | null {
  if (call.kind === "tool") {
    const sent = mailWritten(call, output, state, how) ?? spoken(call, output, state, how);
    if (sent) return sent;
  }
  if (!output.trim()) return null;
  const json = wholeJson(output, how);
  const one = bag(json);
  if (one) {
    const threads = bagsAt(one, "threads").map(threadRow);
    if (threads.length) return threads.every((r) => r !== null) ? inbox(threads) : null;
    const inside = bag(one.message) ?? bag(one.email) ?? one;
    if (isLetter(inside)) return letter(inside);
    // A thread opened: a letter each, the newest last, as it is read.
    const thread = bagsAt(bag(one.thread) ?? one, "messages");
    if (thread.length && thread.every(isLetter) && thread.some((m) => textAt(m, "plaintextBody", "text", "htmlBody", "html"))) {
      if (thread.length === 1) return letter(thread[0]!);
      return { tally: [some("messages", thread.length)], sections: thread.flatMap((m) => [...factsSection(factRows([[col("from"), namesOf(whoAt(m, "from", "sender"))], [col("to"), oneLine(namesOf(whoAt(m, "to", "toRecipients")))], [col("date"), clockAt(m, ...DATES)]])), ...letter(m)!.sections]) };
    }
  }
  if (json === undefined && call.kind === "cli") return call.words[0] === "message" && call.words[1] === "read" && isWhole(output, how) ? printedLetter(output) : null;
  const rows = rowsOrOne(output, how, ["envelopes", "emails", "messages", "drafts", "results"], () => false);
  return rows?.length ? inbox(rows) : null;
}

/** Who said a thing: the member's own is said to be theirs. */
const speaker = (r: Bag): string =>
  r.is_from_me === true || r.FromMe === true || r.out === true ? say("thread.native.int.you") : textAt(r, "sender_name", "SenderName", "sender", "user_name", "username", "user.real_name", "user.name", "author.name", "user", "SenderJID") || "–";
/** What was said, or what was sent in place of words. */
const uttered = (r: Bag): string => {
  const words = textAt(r, "text", "DisplayText", "Text", "message", "Snippet");
  if (words) return words;
  const files = [...bagsAt(r, "attachments"), ...bagsAt(r, "files")].map((a) => textAt(a, "transfer_name", "filename", "name")).filter(Boolean);
  return files.join(", ") || textAt(r, "Filename", "MediaType", "media", "media.type") || "–";
};
const SAID_AT = ["created_at", "Timestamp", "date", "ts", "timestamp"];
const isSaid = (r: Bag): boolean => (isoAt(r, ...SAID_AT) !== "" || /^\d{9,11}\.\d{1,9}$/.test(word(r.ts))) && ["text", "Text", "DisplayText", "message"].some((k) => typeof r[k] === "string") && !Object.hasOwn(r, "last_message_at");
/** Slack writes a moment as its message's name: seconds, a dot, and more. */
const saidAt = (r: Bag): string => isoAt(r, ...SAID_AT) || isoAt({ ts: Number(word(r.ts)) }, "ts");
const chatOf = (r: Bag): string => textAt(r, "chat_name", "ChatName", "channel.name", "channel_name", "chat.title");

/** What was said in a chat, or found in several: a line each, which chat it is once over them where it is one. */
function saidIn(rows: Bag[]): View | null {
  if (!rows.every(isSaid)) return null;
  const chats = new Set(rows.map(chatOf));
  const view = gridView(rows, some("messages", rows.length), [
    { label: col("sender"), of: speaker },
    { label: col("message"), of: (r) => oneLine(uttered(r), 600), main: true },
    ...(chats.size > 1 ? [{ label: col("chat"), of: chatOf }] : []),
    { label: col("when"), of: saidAt, as: "time" },
  ]);
  const one = chats.size === 1 ? [...chats][0]! : "";
  // The chat they were all said in is what the drawer is about.
  return view && { ...view, tally: [some("messages", rows.length)], ...(one ? { subject: { text: one } } : {}) };
}

const isChat = (r: Bag): boolean => ["last_message_at", "last_message_ts", "unread_count"].some((k) => Object.hasOwn(r, k)) || (Object.hasOwn(r, "unread") && !!textAt(r, "title", "name", "chat_id"));
function chats(rows: Bag[]): View | null {
  if (!rows.every(isChat)) return null;
  const many = (r: Bag): number => numAt(r, "unread_count", "unread") ?? 0;
  const unread = rows.reduce((n, r) => n + many(r), 0);
  const view = gridView(rows, some("chats", rows.length), [
    { label: col("name"), of: (r) => textAt(r, "display_name", "contact_name", "name", "title", "identifier", "jid", "chat_id") || "–" },
    { label: col("type"), of: (r) => (r.is_group === true ? say("thread.native.int.chat.group") : r.is_group === false ? say("thread.native.int.chat.direct") : kindOf(textAt(r, "kind", "type"))) },
    { label: col("unread"), of: (r) => many(r) || "", as: "num" },
    { label: col("when"), of: (r) => isoAt(r, "last_message_at", "last_message_ts", "last_message.date"), as: "time" },
  ]);
  return view && { ...view, tally: [...(view.tally ?? []).slice(0, 1), ...(unread ? [some("unread", unread)] : [])] };
}
const kindOf = (said: string): string => (/^(?:dm|user|direct|private)$/i.test(said) ? say("thread.native.int.chat.direct") : /group/i.test(said) ? say("thread.native.int.chat.group") : /channel|broadcast|newsletter/i.test(said) ? say("thread.native.int.chat.channel") : said);

/** A moment as Slack is given one, in seconds (`1798600000`, or `1798600000.123400` for the message sent then), by the clock; else as it was written. */
const momentOf = (v: unknown): string => dayClock(msOf(/^\d{9,11}(?:\.\d{1,9})?$/.test(word(v)) ? Number(v) : v)) || word(v);
/** A message sent by a service's own tool: the bubble it is. Where it went is an id there, so only a name is drawn as someone. */
function spoken(call: ToolCall, output: string, state: string, how: Kept): View | null {
  if (!/(?:^|_)(?:send|reply|schedule)(?:_to)?_message(?:_draft)?$/.test(call.tool)) return null;
  const a = call.args;
  const own = (...keys: string[]) => keys.find((k) => textAt(a, k)) ?? "";
  const [words, chat] = [own("message", "text", "markdown_text"), own("channel_name", "channel", "chat_id", "channel_id")];
  if (!words) return null;
  const fate = state === "done" ? fateOf(output, textAt(a, words)) : null;
  const later = isSaidTo(a.post_at);
  const sent = fate === "sent" && !later && !/draft|schedule/.test(call.tool);
  return {
    subject: null,
    facts: [...factRows([[col("chat"), chat && textAt(a, chat)], [col("when"), momentOf(a.post_at)], [col("replyTo"), momentOf(a.thread_ts)]]), ...otherArgs(a, [words, chat, "post_at", "thread_ts"])],
    sections: [{ kind: "bubble", body: textAt(a, words), ...(sent ? { said: "sent" as const } : {}) }, ...(state === "done" && !fate ? answered(output, how) : [])],
    given: true,
  };
}

function chat(call: Call, output: string, state: string, how: Kept): View | null {
  if (call.kind === "tool") {
    const sent = spoken(call, output, state, how);
    if (sent) return sent;
  }
  if (!output.trim()) return null;
  const rows = rowsOrOne(output, how, ["data.messages", "messages", "data", "results", "chats"], (r) => isSaid(r) || isChat(r));
  if (rows?.length) {
    const said = saidIn(rows);
    // Named over them, the chat's own id is not said beside its name.
    return said ? { ...said, ...(said.subject && call.kind === "cli" ? { facts: flagFacts(call, ["chat", "chat-id"]) } : {}) } : chats(rows);
  }
  if (rows) return null;
  // Slack's own server writes what it read as words inside one record.
  const one = bag(wholeJson(output, how));
  const words = one && textAt(one, "messages", "results");
  return words ? { sections: [{ kind: "words", body: words }] } : null;
}

/** A mail or a chat service's call. `message` has read what was sent by a program before it. */
export function messaging(service: string, call: Call, output: string, state: string, how: Kept): View | null {
  return /^(?:emails|google-workspace|gmail|fastmail)$/.test(service) ? mail(call, output, state, how) : chat(call, output, state, how);
}
