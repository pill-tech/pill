// A spend approved in the payer's own app (Stripe Link, waves/active #21325): a `spend` part whose spend request the
// hub raised from the agent's own call. The member approves it in Link, never with a yes in Pill: the hub watches the
// request and settles the part itself once Link says approved, denied, expired or cancelled (the asking thread wakes
// then). Here, the pure reading of such a part: whether it is one, its facts, its status and its step-up. Pure.

import { currencyCode, minorDecimal, minorWords } from "./currency";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

type Obj = Record<string, unknown>;
const s = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "");
const o = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});

export const LINK_INTEGRATION = "stripe-link";

/** An address opened outside Pill: `https` alone, else none. */
export function httpsOnly(url: unknown): string | null {
  const t = s(url).trim();
  if (!t) return null;
  try {
    const u = new URL(t);
    return u.protocol === "https:" && !u.username && !u.password ? u.href : null;
  } catch {
    return null;
  }
}

/** Whether a part's spec is a spend approved in Link: its integration says so, or it carries a request or its page. */
export function isLinkSpendSpec(spec: unknown): boolean {
  const x = o(spec);
  if (s(x.kind) !== "spend") return false;
  return s(x.integration_id) === LINK_INTEGRATION || !!s(x.spend_request_id).trim() || !!s(x.approval_url).trim();
}

/** The same, of a part. */
export const isLinkSpendPart = (part: unknown): boolean => isLinkSpendSpec(o(part).spec);

/** A step-up Link asks for before it pays (`requires_action`). */
export interface NextAction {
  kind: string;
  message: string;
  url: string | null;
  /** It goes on by itself once done (`Auto-resumes`), or the agent must ask again (`New request required`). */
  resumes: boolean;
  /** The member said no, and Link has not said whether the request was cancelled. */
  unconfirmed: boolean;
}

/** The hub's own word for that (`SPEND_CANCEL_UNCONFIRMED`): how the step ends, and its kind where it has no other. */
export const CANCEL_UNCONFIRMED = "cancel_unconfirmed";

/** A Link spend part's facts, read defensively. */
export interface LinkSpend {
  vendor: string;
  item: string;
  amount: number | null;
  currency: string;
  howOften: string;
  approvalUrl: string | null;
  requestId: string;
  profile: string;
  method: string;
  expiresAt: number | null;
  status: string;
  next: NextAction | null;
}

/** A card number anywhere: never drawn, whatever field carries it. */
const PAN = /(?:\d[ -]?){12,18}\d/;
const clean = (v: unknown, most = 160): string => {
  const t = s(v).replace(/\s+/g, " ").trim();
  return !t || PAN.test(t) ? "" : t.slice(0, most);
};

export function readNext(raw: unknown): NextAction | null {
  const r = o(raw);
  const kind = clean(r.kind, 64);
  if (!kind && !s(r.display_message)) return null;
  return {
    kind,
    message: clean(r.display_message, 300),
    url: httpsOnly(r.action_url),
    resumes: resumesAfter(s(r.resolution)),
    unconfirmed: s(r.resolution) === CANCEL_UNCONFIRMED,
  };
}

/** Whether Link goes on by itself once a step-up is done: a resolution that says it resumes (`auto`,
 *  `resume_after_completion`, `auto_resume_after_completion`) or says nothing; never one that needs a new request
 *  (`create_new_spend_request_after_completion`). */
export function resumesAfter(resolution: string): boolean {
  const r = resolution.trim().toLowerCase();
  if (!r) return true;
  if (r.includes("create_new") || r.includes("new_request") || r.includes("new_spend_request")) return false;
  return r === "auto" || r.startsWith("auto_") || r.includes("resume");
}

export function readLinkSpend(spec: unknown): LinkSpend {
  const x = o(spec);
  const amount = typeof x.amount === "number" && Number.isFinite(x.amount) ? x.amount : null;
  const exp = typeof x.expires_at === "number" && Number.isFinite(x.expires_at) ? x.expires_at : null;
  return {
    vendor: clean(x.vendor),
    item: clean(x.item),
    amount,
    currency: currencyCode(x.currency),
    howOften: clean(x.how_often, 40),
    approvalUrl: httpsOnly(x.approval_url),
    requestId: /^[A-Za-z0-9_][A-Za-z0-9_-]{0,127}$/.test(s(x.spend_request_id).trim()) ? s(x.spend_request_id).trim() : "",
    profile: clean(x.profile, 80),
    method: clean(x.payment_method, 80),
    expiresAt: exp,
    status: s(x.approval_status).trim().toLowerCase(),
    next: readNext(x.next_action),
  };
}

/** Whether the member denied a Link spend, as the hub takes it (`stripe_link.rs` `Standing::denied`): any answer of theirs but
 *  a yes, so one in words too; never the provider's own. */
const memberDenied = (part: unknown): boolean => {
  const answer = o(part).answer;
  return !!answer && s(o(o(answer).value).kind) !== "yes" && s(o(answer).through) !== "payment_provider";
};

/** A part's Link spend, as its card says it. That a cancel is not confirmed is said of one the member denied alone: on any
 *  other the hub never says so, and it is not taken for that. */
export function readSpendPart(part: unknown): LinkSpend {
  const x = readLinkSpend(o(part).spec);
  if (!x.next) return x;
  if (memberDenied(part)) {
    // Kept by a hub of before one Link let through was told apart: it said this same status and words of any, so of this
    // one it is only known that it waited.
    return x.next.kind === CANCEL_UNCONFIRMED && !x.next.unconfirmed ? { ...x, status: "pending_approval", next: { ...x.next, message: "", unconfirmed: true } } : x;
  }
  return { ...x, next: x.next.kind === CANCEL_UNCONFIRMED ? null : { ...x.next, unconfirmed: false } };
}

/** What a Link spend is for, in the words given with its request. None where none were: the hub then names the request by
 *  its id (`stripe_link.rs` `raise_ask`), which is Link's own and no words a person reads. */
export function linkSpendFor(spec: unknown): string {
  const { item, requestId } = readLinkSpend(spec);
  return requestId && item.includes(requestId) ? "" : item;
}

/** The longest title the hub gives a Link spend's ask (`stripe_link.rs` `raise_ask`). */
const TITLE_MOST = 120;

/** Whether an ask's title still says how much its Link spend is, and to whom, as the hub titled it (`Pay 86.00 USD to
 *  Lakeside Print`). A request changed while it waits (`spend-request update --amount`) moves the part and never the title. */
export function linkSpendTitled(spec: unknown, title: string): boolean {
  const { amount, currency, vendor } = readLinkSpend(spec);
  const sum = amount === null ? "" : minorDecimal(amount, currency);
  if (!sum || !currency || !vendor) return false;
  const line = (v: string) => v.replace(/\s+/g, " ").trim();
  return line(title) === line([...`Pay ${sum} ${currency} to ${vendor}`].slice(0, TITLE_MOST).join(""));
}

/** The statuses that end a request: nothing more comes of it. The hub's own (`ask.rs` `spend_settles`), and no other. */
export const SETTLED = new Set(["approved", "completed", "succeeded", "denied", "declined", "rejected", "expired", "cancelled", "canceled", "failed"]);

/** Whether a status ends the request. */
export const settled = (status: string): boolean => SETTLED.has(status);

/** Link let it through and has not said how it ended: sent (`submitted`), or paid with that word still to come (`settled`).
 *  Nothing is left to approve, and its approval's lapse is none of its own (the hub follows it past that, `stripe_link.rs`
 *  `on_its_way`). */
export const onItsWay = (status: string): boolean => status === "submitted" || status === "settled";

const WORDS: Record<string, string> = {
  get created() { return t("inbox.spend.created"); },
  get pending_approval() { return t("inbox.spend.waiting"); },
  get requires_action() { return t("inbox.spend.verify"); },
  get approved() { return t("inbox.approved"); },
  get submitted() { return t("inbox.spend.submitted"); },
  get completed() { return t("inbox.spend.completed"); },
  get succeeded() { return t("inbox.spend.completed"); },
  get settled() { return t("inbox.spend.settled"); },
  get denied() { return t("inbox.lease.denied"); },
  get declined() { return t("inbox.spend.declined"); },
  get rejected() { return t("inbox.spend.rejected"); },
  get expired() { return t("inbox.expired"); },
  get cancelled() { return t("inbox.spend.cancelled"); },
  get canceled() { return t("inbox.spend.cancelled"); },
  get failed() { return t("inbox.w.failed"); },
};

/** The endings with no payment that nobody asked for. */
const FAULTS = new Set(["denied", "declined", "rejected", "expired", "failed"]);

/** A status as its chip says it; a fault where it ended without a payment. */
export function statusWord(status: string): { word: string; fault: boolean } {
  const w = WORDS[status] ?? (status ? status.charAt(0).toUpperCase() + status.slice(1).replace(/_/g, " ") : t("inbox.spend.waiting"));
  return { word: w, fault: FAULTS.has(status) };
}

/** Why a yes from Link is none here, in the hub's own words (`stripe_link.rs`): its currency or its amount could not be read,
 *  the member had said no and Link let it through all the same, or it was for another amount or currency than was asked. */
export const HELD_KINDS: readonly string[] = ["currency_unreadable", "amount_unreadable", "not_cancelled", "terms_changed"];

/** A yes from Link that is none here: nothing is left to approve or verify in Link, only to look at there. */
export const heldYes = (x: Pick<LinkSpend, "status" | "next">): boolean => x.status === "requires_action" && HELD_KINDS.includes(x.next?.kind ?? "");

/** A spend the member denied that Link has not said it cancelled: known not to be, or not known. It is looked at and checked
 *  again, until Link says it ended. */
export const uncancelled = (x: Pick<LinkSpend, "status" | "next">): boolean => heldYes(x) || (!settled(x.status) && !!x.next?.unconfirmed);

/** Link let it through: the hub says so of a held or a denied one by this status. One that only waited is never sent there
 *  after a no, where it could still be approved. */
export const approvedInLink = (x: Pick<LinkSpend, "status">): boolean => x.status === "requires_action";

/** The heading of a spend approved in Link, wherever it is drawn. */
export const SPEND_PART_HEADING = (): string => t("inbox.spend.heading");
/** The same, once Link approved it and Pill could not take that as a yes. */
export const HELD_PART_HEADING = (): string => t("inbox.spend.heldHeading");
/** The same, answered, its ask dismissed or its payment on its way: nothing is left to approve, whichever way it goes. */
export const DONE_PART_HEADING = (): string => t("inbox.spend.doneHeading");
/** A Link spend's heading: approve it while it waits, check it in Link while its yes is held (after a no too, till Link
 *  cancels it), and only what it is once answered, on its way, or once its ask was dismissed or withdrawn (`state`). */
export const spendHeading = (part: unknown, state?: unknown): string => {
  const x = readSpendPart(part);
  return uncancelled(x) && approvedInLink(x) ? HELD_PART_HEADING() : o(part).answer || state === "withdrawn" || onItsWay(x.status) ? DONE_PART_HEADING() : SPEND_PART_HEADING();
};

/** Time left, as a clock: `4:05`, `1:02:09`; `Expired` once it ran out; none with no end. */
export function countdown(expiresAt: number | null, now: number): string {
  if (expiresAt === null) return "";
  const left = Math.floor((expiresAt - now) / 1000);
  if (left <= 0) return t("inbox.expired");
  const h = Math.floor(left / 3600);
  const m = Math.floor((left % 3600) / 60);
  const sec = left % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}` : `${m}:${String(sec).padStart(2, "0")}`;
}

/** How often, in words: `once`, `monthly`. */
export const howOften = (v: string): string => OFTEN[v] ?? (v ? v.charAt(0).toUpperCase() + v.slice(1).replace(/_/g, " ") : "");
const OFTEN: Readonly<Record<string, string>> = { get once() { return t("inbox.spend.once"); }, get daily() { return t("inbox.spend.daily"); }, get weekly() { return t("inbox.spend.weekly"); }, get monthly() { return t("inbox.spend.monthly"); }, get yearly() { return t("inbox.spend.yearly"); } };

/** The statuses that paid, or may yet: a yes. */
export const PAID = new Set(["approved", "completed", "succeeded", "settled"]);

/** What an answered part says: how its request ended, where that is what was answered, else the answer itself. A no never reads
 *  as approved, whatever Link said last, nor as waiting: one in words is a no too (`memberDenied`). */
export function answeredStatus(part: unknown, spec: LinkSpend): string {
  const ans = o(o(part).answer);
  const v = memberDenied(part) ? "no" : s(o(ans.value).kind);
  if ((settled(spec.status) || PAID.has(spec.status)) && (v === "no" ? !PAID.has(spec.status) : v !== "yes" || PAID.has(spec.status))) return spec.status;
  return v === "yes" ? "approved" : v === "no" ? "denied" : spec.status;
}

/** An amount in minor units, in its currency: `$25.00`; "" for none. */
export const amountWords = (amount: number | null, currency: string): string => (amount === null ? "" : minorWords(amount, currency));
