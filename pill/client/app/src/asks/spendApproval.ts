// A spend approved in the payer's own app (Stripe Link, waves/active #21325): a `spend` part whose spend request the
// hub raised from the agent's own call. The member approves it in Link, never with a yes in Pill: the hub watches the
// request and settles the part itself once Link says approved, denied, expired or cancelled (the asking thread wakes
// then). Here, the pure reading of such a part: whether it is one, its facts, its status and its step-up. Pure.

import { minorWords } from "./currency";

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
}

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
    currency: s(x.currency).trim().toUpperCase(),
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

/** The statuses that end a request: nothing more comes of it. */
export const SETTLED = new Set(["approved", "denied", "expired", "cancelled", "canceled", "completed", "settled", "failed"]);

/** Whether a status ends the request. */
export const settled = (status: string): boolean => SETTLED.has(status);

const WORDS: Record<string, string> = {
  created: "Created",
  pending_approval: "Waiting for approval",
  requires_action: "Verification needed",
  approved: "Approved",
  completed: "Completed",
  settled: "Settled",
  denied: "Denied",
  expired: "Expired",
  cancelled: "Cancelled",
  canceled: "Cancelled",
  failed: "Failed",
};

/** A status as its chip says it; a fault where it ended without a payment. */
export function statusWord(status: string): { word: string; fault: boolean } {
  const w = WORDS[status] ?? (status ? status.charAt(0).toUpperCase() + status.slice(1).replace(/_/g, " ") : "Waiting for approval");
  return { word: w, fault: status === "denied" || status === "expired" || status === "failed" };
}

/** The step-ups Link names, in words a person reads. */
const ACTIONS: Record<string, string> = {
  redirect_to_url: "Browser verification",
  ssn_verification: "Identity verification",
  identity_verification: "Identity verification",
  verify_with_microdeposits: "Bank verification",
  use_stripe_sdk: "Card verification",
  three_d_secure: "Card verification",
  "3ds": "Card verification",
};

/** Words that are acronyms, said as such in a step-up's name. */
const ACRONYMS: Record<string, string> = { url: "URL", ssn: "SSN", "3ds": "3DS", id: "ID", otp: "OTP", sdk: "SDK", pin: "PIN", kyc: "KYC" };

/** A step-up's kind in words: a known one by its name (`redirect_to_url` reads `Browser verification`), any other
 *  from its words with acronyms kept (`verify_3ds_url` reads `Verify 3DS URL`). */
export function actionWord(kind: string): string {
  const k = kind.trim().toLowerCase();
  if (!k) return "Verification";
  if (ACTIONS[k]) return ACTIONS[k];
  const words = k.split(/[_\s-]+/).filter(Boolean).map((w) => ACRONYMS[w] ?? w);
  const said = words.join(" ");
  return said.charAt(0).toUpperCase() + said.slice(1);
}

/** The chip of a step-up. */
export const resumesChip = (n: Pick<NextAction, "resumes">): string => (n.resumes ? "Auto-resumes" : "New request required");

/** Time left, as a clock: `4:05`, `1:02:09`; `Expired` once it ran out; none with no end. */
export function countdown(expiresAt: number | null, now: number): string {
  if (expiresAt === null) return "";
  const left = Math.floor((expiresAt - now) / 1000);
  if (left <= 0) return "Expired";
  const h = Math.floor(left / 3600);
  const m = Math.floor((left % 3600) / 60);
  const sec = left % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}` : `${m}:${String(sec).padStart(2, "0")}`;
}

/** How often, in words: `once`, `monthly`. */
export const howOften = (v: string): string => (v ? v.charAt(0).toUpperCase() + v.slice(1).replace(/_/g, " ") : "");

/** What a settled part's answer says: its final status, from the hub's note where it says one, else yes or no. */
export function answeredStatus(part: unknown, spec: LinkSpend): string {
  if (spec.status && settled(spec.status)) return spec.status;
  const ans = o(o(part).answer);
  const v = s(o(ans.value).kind);
  return v === "yes" ? "approved" : v === "no" ? "denied" : spec.status;
}

/** An amount in minor units, in its currency: `$25.00`; "" for none. */
export const amountWords = (amount: number | null, currency: string): string => (amount === null ? "" : minorWords(amount, currency));
