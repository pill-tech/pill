// A day's events, reminders, notes, issues, pages and payments: a list each under the columns a person reads it by, one of
// them as what is known of it and its words. An event's time is said by the clock, as most are still to come; money in
// its own currency, out of the smallest unit of it.

import { currencyCode, minorDigits, minorWords } from "../../../asks/currency";
import { dayClock, hm } from "../../../times";
import type { ResultRow, Section } from "../types";
import { counted, say } from "../words";
import { at, bagsAt, between, clockAt, col, countOfWords, factRows, factsSection, grid, gridView, isWhole, isoAt, linkFact, listAt, msAt, namesAt, numAt, oneLine, otherArgs, rowsIn, rowsOrOne, saysNothing, stateWord, tabled, textAt, wholeJson } from "./records";
import type { Column, View } from "./records";
import { answerOf, bag, flagFacts, httpsHref, word } from "./universal";
import type { Bag, Call, CliCall, Kept, ToolCall } from "./universal";

const text = (label: string, ...paths: string[]): Column => ({ label, of: (r) => oneLine(textAt(r, ...paths)) });
const time = (label: string, ...paths: string[]): Column => ({ label, of: (r) => isoAt(r, ...paths), as: "time" });
const some = (what: "events" | "reminders" | "notes", n: number): string => (n === 1 ? say(`thread.native.int.count.${what}.one`) : say(`thread.native.int.count.${what}.many`, { n }));
const words = (body: string): Section[] => (body.trim() ? [{ kind: "words", body: body.trim() }] : []);

// -------------------------------------------------------------------------------------- calendar, reminders, notes

/** A day with no time of day: what the clock says of its midnight, less that, and its year only where it is not this one. */
function dayOf(ms: number | undefined): string {
  if (ms === undefined) return "";
  const day = new Date(ms).setHours(0, 0, 0, 0);
  // Said from another day of this year: from its own, the clock says the time alone.
  const now = new Date();
  const from = new Date(now.getFullYear(), new Date(day).getMonth() ? 0 : 1, 1).getTime();
  return dayClock(day, from).replace(/,? 00:00$/, "");
}
/** When an event is: its day and its hours, its other day where it ends on one, or its days alone where it is all of them. */
function eventWhen(r: Bag): string {
  const from = msAt(r, "start_date", "start.dateTime");
  const to = msAt(r, "end_date", "end.dateTime");
  if (from === undefined) return textAt(r, "start.date");
  const sameDay = to !== undefined && new Date(from).toDateString() === new Date(to).toDateString();
  // One that ends at midnight ends the day before.
  if (r.all_day === true) return to === undefined || dayOf(from) === dayOf(to - 1) || to <= from ? dayOf(from) : `${dayOf(from)} – ${dayOf(to - 1)}`;
  return `${dayClock(from)}${to === undefined || to <= from ? "" : ` – ${sameDay ? hm(to) : dayClock(to)}`}`;
}
/** When an event starts, for its place among others: one that is all of a day is there from that day's midnight, here. */
const startsAt = (r: Bag): number => {
  const ms = msAt(r, "start_date", "start.dateTime") ?? Date.parse(`${textAt(r, "start.date")}T00:00:00`);
  return Number.isFinite(ms) ? ms : Number.MAX_SAFE_INTEGER;
};
const isEvent = (r: Bag): boolean => (typeof r.title === "string" || typeof r.summary === "string") && (Object.hasOwn(r, "start_date") || !!bag(r.start));
function calendar(call: Call, output: string, how: Kept): View | null {
  const asked = call.kind === "cli" ? flagFacts(call) : [];
  const rows = rowsOrOne(output, how, ["events"], isEvent);
  if (!rows?.every(isEvent)) return null;
  const one = rows.length === 1 && bag(wholeJson(output, how)) ? rows[0]! : null;
  if (one)
    return {
      sections: [
        ...factsSection([
          ...factRows([[col("title"), textAt(one, "title", "summary")], [col("when"), eventWhen(one)], [col("calendar"), word(one.calendar)], [col("place"), oneLine(word(one.location))], [col("attendees"), namesAt(one, "attendees")]]),
          ...linkFact(col("url"), one.conference_url ?? one.url ?? one.htmlLink),
        ]),
        ...words(textAt(one, "notes", "description")),
      ],
    };
  return gridView([...rows].sort((a, b) => startsAt(a) - startsAt(b)), some("events", rows.length), [
    text(col("title"), "title", "summary"),
    { label: col("when"), of: eventWhen },
    text(col("calendar"), "calendar"),
    text(col("place"), "location"),
  ], asked);
}

const isReminder = (r: Bag): boolean => typeof r.title === "string" && typeof r.isCompleted === "boolean";
function reminders(call: CliCall, output: string, how: Kept): View | null {
  const rows = rowsOrOne(output, how, [], isReminder);
  if (!rows?.length || !rows.every(isReminder)) return null;
  const done = rows.filter((r) => r.isCompleted === true).length;
  const view = gridView(rows, some("reminders", rows.length), [
    text(col("title"), "title"),
    { label: col("done"), of: (r) => r.isCompleted === true, as: "flag" },
    { label: col("due"), of: (r) => (r.dueDateIsAllDay === true ? dayOf(msAt(r, "dueDate")) : clockAt(r, "dueDate")) },
    { label: col("priority"), of: (r) => (word(r.priority) === "none" ? "" : stateWord(word(r.priority))) },
    text(col("list"), "listName"),
    text(col("note"), "notes"),
  ], flagFacts(call));
  const [count, ...same] = view?.tally ?? [];
  return view && { ...view, tally: [count!, ...(done && done < rows.length ? [say("thread.native.int.tally.done", { n: done })] : []), ...same] };
}

/** `memo notes`: a number, a folder and a title a line; with `--view`, one note as Markdown. */
function notes(call: CliCall, output: string, how: Kept): View | null {
  if (call.words[0] !== "notes" || !isWhole(output, how)) return null;
  const said = output.replace(/^\s*Fetching notes\.\.\.\s*/, "").trim();
  if (call.flags.some(([k]) => k === "view" || k === "v")) return /^Note \d+ not found\.$/.test(said) ? null : { sections: words(said) };
  const lines = said.split("\n").filter((l) => l.trim());
  if (!/^(?:All your notes|Your Notes in folder .{1,200}):$/.test(lines[0] ?? "")) return null;
  const rows: Bag[] = [];
  for (const l of lines.slice(1)) {
    const m = /^(\d{1,6})\. (.*)$/.exec(l);
    if (!m) return null;
    const cut = m[2]!.indexOf(" - ");
    rows.push(cut > 0 ? { n: m[1], folder: m[2]!.slice(0, cut), title: m[2]!.slice(cut + 3) } : { n: m[1], title: m[2] });
  }
  return gridView(rows, some("notes", rows.length), [text(col("title"), "title"), text(col("folder"), "folder"), { label: col("number"), of: (r) => word(r.n), as: "num" }], flagFacts(call));
}

// ----------------------------------------------------------------------------------------------- Linear and Notion

const PRIORITY = ["none", "urgent", "high", "medium", "low"] as const;
const priorityOf = (r: Bag): string => {
  const named = textAt(r, "priority.name", "priorityLabel");
  if (named) return /^no(?:ne| priority)$/i.test(named) ? "" : named;
  const n = numAt(r, "priority", "priority.value");
  return n === undefined ? word(r.priority) : n > 0 && n < PRIORITY.length ? say(`thread.native.int.priority.${PRIORITY[n as 1 | 2 | 3 | 4]!}`) : "";
};
const statusOf = (r: Bag): string => textAt(r, "status", "state.name", "status.name", "state");
/** An issue's own name (`SET-214`): Linear's server gives it as its `id`. */
const issueId = (r: Bag): string => [textAt(r, "identifier"), textAt(r, "id")].find((s) => /^[A-Z][A-Z\d]{0,9}-\d{1,7}$/.test(s)) ?? "";
const isIssue = (r: Bag): boolean => typeof r.title === "string" && !!issueId(r);

function linear(call: ToolCall, output: string, how: Kept): View | null {
  if (call.tool === "list_cycles") {
    const rows = rowsIn(output, how, ["cycles"]);
    return rows && gridView(rows, countOfWords([call.tool], rows.length), [
      { label: col("name"), of: (r) => textAt(r, "name") || (textAt(r, "number") && `#${textAt(r, "number")}`) },
      { label: col("starts"), of: (r) => dayOf(msAt(r, "startsAt")) },
      { label: col("ends"), of: (r) => dayOf(msAt(r, "endsAt")) },
      { label: col("done"), of: (r) => { const n = numAt(r, "progress"); return n === undefined ? "" : `${Math.round((n <= 1 ? n : n / 100) * 100)}%`; } },
    ]);
  }
  const json = bag(wholeJson(output, how));
  const one = json && (bag(json.issue) ?? json);
  if (one && isIssue(one)) {
    return {
      sections: [
        ...factsSection([
          ...factRows([
            [col("title"), textAt(one, "title")], [col("id"), issueId(one)], [col("status"), statusOf(one)], [col("priority"), priorityOf(one)], [col("assignee"), namesAt(one, "assignee")], [col("project"), namesAt(one, "project")],
            [col("labels"), namesAt(one, "labels") || namesAt(one, "labels.nodes")], [col("due"), textAt(one, "dueDate")], [col("updated"), clockAt(one, "updatedAt")],
          ]),
          ...linkFact(col("url"), one.url),
        ]),
        ...words(textAt(one, "description")),
      ],
      given: true,
    };
  }
  const rows = rowsIn(output, how, ["issues", "issues.nodes"]);
  if (!rows?.every(isIssue)) return null;
  return gridView(rows, counted("issue", rows.length), [
    text(col("title"), "title"),
    { label: col("id"), of: issueId, as: "mono" },
    { label: col("status"), of: statusOf },
    { label: col("priority"), of: priorityOf },
    { label: col("assignee"), of: (r) => namesAt(r, "assignee") },
    time(col("updated"), "updatedAt"),
  ], [], (r) => r.url);
}

/** A page's own words out of the tags Notion's server sends them in. */
const pageWords = (said: string): string => between(said, "<content>", "</content>") || said;
/** The most pages made in one call that are drawn with their words: the rest are named under them. */
const PAGES_MOST = 3;
const pageTitle = (p: Bag): string => textAt(p, "properties.title", "properties.Name", "title") || Object.values(bag(p.properties) ?? {}).map(word).find(Boolean) || "";
/** Pages made: each as it was given and where the answer says it is now. An answer that lists none (why they were refused) is drawn itself. */
function pagesMade(call: ToolCall, pages: Bag[], output: string, how: Kept): View {
  const listed = saysNothing(output) ? [] : (rowsIn(output, how, ["pages", "results"]) ?? []);
  const made = listed.every((r) => httpsHref(r.url)) ? listed : [];
  // As many as were given are those, in their order; any other number is a list of its own.
  const each = made.length === pages.length;
  const named = pages.map((p, i) => ({ title: pageTitle(p), content: textAt(p, "content"), url: each ? made[i]!.url : "" }));
  const columns: Column[] = [{ label: col("title"), of: (p) => oneLine(textAt(p, "title") || pageTitle(p)) || "–" }];
  return {
    facts: otherArgs(call.args, ["pages"]),
    tally: made.length ? [counted("page", made.length)] : [],
    sections: [
      ...named.slice(0, PAGES_MOST).flatMap((p): Section[] => [...factsSection([...factRows([[col("title"), p.title || (p.content ? "" : "–")]]), ...linkFact(col("url"), p.url)]), ...words(p.content)]),
      ...tabled(grid(named.slice(PAGES_MOST), columns, (p) => p.url)),
      ...(made.length && !each ? tabled(grid(made, columns, (p) => p.url)) : []),
      ...(made.length || saysNothing(output) ? [] : answerOf(output, [], how).sections),
    ],
    given: true,
  };
}
function notion(call: ToolCall, output: string, how: Kept): View | null {
  const tool = call.tool.replace(/^notion[-_]/, "").replace(/_/g, "-");
  if (tool === "create-pages") {
    const pages = bagsAt(call.args, "pages");
    return pages.length ? pagesMade(call, pages, output, how) : null;
  }
  if (tool === "search") {
    const query = word(call.args.query);
    const found = rowsIn(output, how, ["results"]);
    const rows = found?.map((r): ResultRow | null => {
      const href = httpsHref(r.url);
      const title = textAt(r, "title");
      if (!title || !href) return null;
      const when = msAt(r, "timestamp", "last_edited_time");
      const snippet = oneLine(textAt(r, "highlight", "text"), 280);
      return { title, href, host: new URL(href).hostname.replace(/^www\./, ""), ...(when !== undefined ? { at: when } : {}), ...(snippet ? { snippet } : {}) };
    });
    if (!query || !rows?.every((r) => r !== null)) return null;
    return { subject: { text: query, query: true }, facts: [], tally: rows.length ? [counted("result", rows.length)] : [], sections: rows.length ? [{ kind: "results", rows }] : [], given: true };
  }
  if (tool === "fetch") {
    const r = bag(wholeJson(output, how));
    const body = r && textAt(r, "text");
    if (!body) return null;
    return { sections: [...factsSection([...factRows([[col("title"), textAt(r, "title")]]), ...linkFact(col("url"), r.url)]), ...words(pageWords(body))] };
  }
  return null;
}

// ---------------------------------------------------------------------------------------------------------- Stripe

/** Two currencies Stripe counts in hundredths, though they have none; and one it counts whole, though it has them. */
const HUNDREDTHS = new Set(["ISK", "UGX"]);
const WHOLE = new Set(["MGA"]);
/** An amount of Stripe's, in the smallest unit of its currency, as money; "" where it is none. */
export function moneyOf(amount: unknown, currency: unknown): string {
  const code = currencyCode(currency);
  if (typeof amount !== "number" || !Number.isFinite(amount) || !code) return "";
  if (WHOLE.has(code)) return minorWords(amount * 10 ** minorDigits(code), code);
  return minorWords(HUNDREDTHS.has(code) && !minorDigits(code) ? amount / 100 : amount, code);
}
const money = (label: string, ...paths: string[]): Column => ({ label, of: (r) => moneyOf(numAt(r, ...paths), r.currency), as: "num" });
const whose = (r: Bag): string => textAt(r, "customer_name", "customer_email", "billing_details.name", "billing_details.email", "receipt_email", "customer.name", "customer.email");
/** What a subscription is for, at what it costs, and how often. */
const planOf = (r: Bag): string =>
  bagsAt(r, "items.data").map((i) => {
    const p = bag(i.price) ?? bag(i.plan);
    const cost = p ? moneyOf(p.unit_amount ?? p.amount, p.currency) : "";
    const every = p ? textAt(p, "recurring.interval", "interval") : "";
    return [textAt(p, "nickname"), cost && every ? `${cost} / ${every}` : cost].filter(Boolean).join(", ");
  }).filter(Boolean).join("; ");
const paid = (): Column[] => [{ label: col("customer"), of: (r) => whose(r) || textAt(r, "description", "id") }, money(col("amount"), "amount"), { label: col("status"), of: (r) => stateWord(r.refunded === true ? "refunded" : textAt(r, "status")) }, text(col("cause"), "failure_message", "last_payment_error.message"), text(col("description"), "description"), time(col("created"), "created")];
const STRIPE: Readonly<Record<string, () => Column[]>> = {
  charge: paid,
  payment_intent: paid,
  refund: () => [{ label: col("id"), of: (r) => textAt(r, "id") }, money(col("amount"), "amount"), { label: col("status"), of: (r) => stateWord(textAt(r, "status")) }, { label: col("reason"), of: (r) => stateWord(textAt(r, "reason")) }, time(col("created"), "created")],
  payout: () => [{ label: col("description"), of: (r) => textAt(r, "description", "id") }, money(col("amount"), "amount"), { label: col("status"), of: (r) => stateWord(textAt(r, "status")) }, { label: col("arrives"), of: (r) => dayOf(msAt(r, "arrival_date")) }],
  invoice: () => [{ label: col("customer"), of: (r) => whose(r) || textAt(r, "number", "id") }, { label: col("number"), of: (r) => textAt(r, "number"), as: "mono" }, money(col("amount"), "total", "amount_due"), { label: col("status"), of: (r) => stateWord(textAt(r, "status")) }, { label: col("due"), of: (r) => dayOf(msAt(r, "due_date")) }, time(col("created"), "created")],
  subscription: () => [{ label: col("customer"), of: (r) => whose(r) || textAt(r, "customer", "id") }, { label: col("plan"), of: planOf }, { label: col("status"), of: (r) => stateWord(textAt(r, "status")) }, { label: col("renews"), of: (r) => (r.cancel_at_period_end === true ? "" : dayOf(msAt(r, "current_period_end") ?? msAt(bagsAt(r, "items.data")[0], "current_period_end"))) }, time(col("created"), "created")],
  customer: () => [{ label: col("name"), of: (r) => textAt(r, "name", "email", "id") }, text(col("email"), "email"), time(col("created"), "created")],
  product: () => [text(col("name"), "name"), { label: col("active"), of: (r) => r.active === true, as: "flag" }, text(col("description"), "description"), time(col("created"), "created")],
};

function stripe(call: ToolCall, output: string, how: Kept): View | null {
  const json = wholeJson(output, how);
  const one = bag(json);
  if (one?.object === "balance" && Array.isArray(one.available)) {
    const pending = bagsAt(one, "pending");
    const rows = bagsAt(one, "available").map((a) => ({ ...a, pending: at(pending.find((p) => p.currency === a.currency), "amount") }));
    const view = gridView(rows, countOfWords(["currencies", "list"], rows.length), [{ label: col("available"), of: (r) => moneyOf(r.amount, r.currency) }, { label: col("pending"), of: (r) => moneyOf(r.pending, r.currency) }, { label: col("currency"), of: (r) => currencyCode(r.currency) }]);
    return view && { ...view, tally: [] };
  }
  const list = listAt(json, "data");
  const rows = Array.isArray(json) ? rowsIn(output, how) : one && (list.length || Array.isArray(one.data)) ? rowsIn(output, how, ["data"]) : one && typeof one.object === "string" ? [one] : null;
  const kind = rows?.length ? word(rows[0]!.object) : "";
  if (!rows || !Object.hasOwn(STRIPE, kind) || !rows.every((r) => r.object === kind)) return null;
  const view = gridView(rows, countOfWords([`list_${kind}s`], rows.length), STRIPE[kind]!(), [], (r) => r.hosted_invoice_url);
  // A test account's money is none: it is never left to be taken for the real thing.
  return view && { ...view, tally: [...view.tally!, ...(rows.some((r) => r.livemode === false) ? [say("thread.native.int.testMode")] : [])] };
}

const CLI: Readonly<Record<string, (call: CliCall, output: string, how: Kept) => View | null>> = { "apple-calendar": calendar, "apple-reminders": reminders, "apple-notes": notes };
const TOOLS: Readonly<Record<string, (call: ToolCall, output: string, how: Kept) => View | null>> = { linear, notion, stripe, "google-workspace": calendar };

/** A calendar's, a task list's, a wiki's or an account's call. A page being made is drawn from what it was given. */
export function productivity(service: string, call: Call, output: string, _state: string, how: Kept): View | null {
  if (!output.trim() && !(service === "notion" && call.kind === "tool")) return null;
  if (call.kind === "cli") return Object.hasOwn(CLI, service) ? CLI[service]!(call, output, how) : null;
  return Object.hasOwn(TOOLS, service) ? TOOLS[service]!(call, output, how) : null;
}
