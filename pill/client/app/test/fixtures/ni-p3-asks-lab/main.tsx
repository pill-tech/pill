// The NI-P3 asks lab's page (test/ni-p3-asks-lab.mjs): one typed part in one state, as its address says, drawn by the
// real components inside the markup of the screen they live in.
//
//   ?surface= inbox (the ask's page in Inbox, `AskView.tsx`) or card (its card in a thread, `AskCard.tsx`)
//   &drafts= sent (the hub sends an approved draft itself: the card of NI-W5) or before (it does not: the one before)
//   &state= one of STATES below;  &mode= ink or paper;  &bio= face (this device has Face ID) or none
//   &refuse= unlock (the hub refuses the unlock: a wrong credential);  &hub= hidden (a hub that does not offer `vault_lease`), silent (none has said yet)
//   &ask= answered (the ask is answered already, this part still open); `__nipAsk("answered" | "open")` moves it later
//   &role= member (this member, Sam, does not own the workspace: Bea does), unread (Sam's own row is not in yet); the
//   owner otherwise; `__nipRole("owner" | "member")` brings the row in later
//
// `window.__nipLab` says what it drew once it is drawn (and once any edit the state makes is made).

import { render } from "@solidjs/web";
import { Show, createSignal } from "solid-js";
import "virtual:nip-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { LabTrail } from "../labTrail";
import { OutwardDraftPart } from "../../../src/asks/OutwardDraftPart";
import { outwardDraftsOfferedBy } from "../../../src/asks/outwardDraftOffered";
import { PreflightApprovalPart } from "../../../src/asks/PreflightApprovalPart";
import { SecretLeasePart } from "../../../src/asks/SecretLeasePart";
import { draftHeading, readOutwardDraft } from "../../../src/asks/outwardDraft";
import { readPreflight } from "../../../src/asks/preflightApproval";
import { leaseHeading, readSecretLease } from "../../../src/asks/secretLease";
import { getPlatform } from "../../../src/platform";
import { Ic } from "../../../src/ui";

const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "inbox";
const state = q.get("state") ?? "od-email";
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const bio = q.get("bio") ?? "none";
const phone = innerWidth <= 600;
// As a hub that says `feat:outward_email_cal_drafts`, unless told to be one that does not.
const drafts = q.get("drafts") !== "before";
outwardDraftsOfferedBy(() => drafts);

document.documentElement.dataset.mode = mode;
// The app locks its document to one screen for iOS: the lab draws the whole column, never cut at one screen.
Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
const rootEl = document.getElementById("root");
if (rootEl) Object.assign(rootEl.style, { height: "auto", overflow: "visible" });
document.documentElement.dataset.uAt = phone ? "phone" : "desk";

// A device with Face ID, as the iOS shell says it: the unlock names it.
if (bio === "face") {
  try {
    const p = getPlatform() as unknown as { kind: string; biometrics: { available: () => Promise<string>; authenticate: () => Promise<boolean> } };
    Object.defineProperty(p, "kind", { value: "ios", configurable: true });
    p.biometrics.available = async () => "face";
    p.biometrics.authenticate = async () => true;
  } catch {
    // A frozen bridge: the unlock reads as this browser's own.
  }
}

const NOW = Date.now();
const MIN = 60_000;

/** A value a secret lease must never draw: the lab hands it in where a careless reader would show it. */
export const NEVER_SHOWN = "sk_live_NEVER_SHOWN_4242";

const EMAIL = {
  kind: "outward_draft",
  channel: "email",
  to: ["dana.kim@northfield.example", "ops@northfield.example"],
  cc: ["finance@northfield.example"],
  subject: "Q4 vendor renewal: signed order form and next steps",
  body: "Hi Dana,\n\nAttached is the signed order form for the Q4 renewal, plus the usage summary you asked for on Tuesday.\n\nThe new term starts 1 January. If anything in the form looks off, reply here and I will send a corrected copy before Friday.\n\nThanks,\nSam",
  from_label: "Sam Rivera (Fastmail Work)",
  integration_id: "fastmail",
  attachments: [
    { name: "Order form Q4 (signed).pdf", deliverable: "dlv_01MA7Q2DJ814T25XWYC7C3DDYE", media_type: "application/pdf", size: 248_120 },
    { name: "usage-summary-nov.csv", attachment: "att_01MA7Q2DJ814T25XWYC7C3DDY1", media_type: "text/csv", size: 18_400 },
  ],
};
const INVITE = {
  kind: "outward_draft",
  channel: "calendar_invite",
  to: ["dana.kim@northfield.example", "lee.wong@northfield.example"],
  subject: "Renewal review with Northfield",
  body: "Agenda\n1. Usage since the last renewal\n2. Seats for 2027\n3. Open questions on the order form",
  from_label: "Sam Rivera (Google Calendar)",
  event_meta: [
    { label: "Start", value: "Thu 8 Jan 2027, 15:00" },
    { label: "End", value: "Thu 8 Jan 2027, 15:45" },
    { label: "Location", value: "Google Meet" },
    { label: "Timezone", value: "Europe/Tallinn" },
  ],
};
const PANDADOC = {
  kind: "preflight_approval",
  category: "signature",
  action: "Send for signature",
  target: "Northfield Master Services Agreement",
  undo: "Void the document in PandaDoc before anyone signs",
  integration_id: "pandadoc",
  profile: "Pill Technologies",
  facts: [
    { label: "Document", value: "MSA 2027 renewal" },
    { label: "Pages", value: "14" },
    { label: "Expires", value: "In 30 days", tone: "emphasis" },
  ],
  chips: [
    { label: "Template", value: "MSA v4", tone: "quiet" },
    { label: "Fields", value: "6 of 6", tone: "ok" },
  ],
  deliverables: [{ deliverable: "dlv_01MA7Q2DJ814T25XWYC7C3DDYF", title: "Northfield MSA 2027.pdf", revision: "drv_01MA7Q2DJ814T25XWYC7C3DDYG", media_type: "application/pdf" }],
  signers: [
    { name: "Dana Kim", email: "dana.kim@northfield.example", role: "Northfield", order: 1, status: "sent" },
    { name: "Rowan", email: "rowan@example.com", role: "Pill", order: 2 },
    { name: "Lee Wong", role: "Witness", order: 3 },
  ],
  approve_label: "Send document",
  decline_label: "Not now",
};
const JOURNAL = (balanced: boolean) => ({
  kind: "preflight_approval",
  category: "finance",
  action: "Post journal entry",
  target: "Xero JE-2026-1214",
  undo: "Reverse the journal in Xero",
  integration_id: "xero",
  profile: "Pill Technologies OÜ",
  facts: [
    { label: "Date", value: "31 Dec 2026" },
    { label: "Reference", value: "December accruals" },
  ],
  line_items: [
    { description: "Hosting accrual", account: "6100 Cloud services", debit: 184_250 },
    { description: "Contractor accrual", account: "6200 Contractors", debit: 420_000 },
    { description: "Accrued liabilities", account: "2100 Accruals", credit: balanced ? 604_250 : 600_000 },
  ],
  totals: { currency: "EUR", debit_total: 604_250, credit_total: balanced ? 604_250 : 600_000 },
  approve_label: "Post journal",
});
const PAYMENT = {
  kind: "preflight_approval",
  category: "finance",
  action: "Pay invoice",
  target: "Hetzner invoice R0024418",
  undo: "Cancel the payment in Mercury before 17:00",
  integration_id: "mercury",
  profile: "Pill Technologies OÜ",
  line_items: [
    { description: "Dedicated server AX102", quantity: 2, amount: 21_800 },
    { description: "Storage box BX41", quantity: 1, amount: 3_890 },
    { description: "Traffic overage", quantity: 1, amount: 1_240 },
  ],
  totals: { currency: "EUR", subtotal: 26_930, tax: 5_925, total: 32_855 },
  chips: [{ label: "Due", value: "2 Jan", tone: "quiet" }],
  approve_label: "Pay invoice",
};
const DEPLOY = {
  kind: "preflight_approval",
  category: "deploy",
  action: "Deploy to production",
  target: "pill-site on Vercel",
  undo: "Promote the previous deployment (dpl_8Kq2) in Vercel",
  integration_id: "vercel",
  facts: [
    { label: "Commit", value: "cf850b8 fix(growth): count from the reset cutoff" },
    { label: "Branch", value: "main" },
    { label: "Preview", value: "pill-site-git-main.vercel.app" },
  ],
  chips: [
    { label: "Build", value: "Passed", tone: "ok" },
    { label: "Checks", value: "14/14", tone: "ok" },
    { label: "Lighthouse", value: "98", tone: "quiet" },
  ],
  approve_label: "Deploy",
};
const PR = {
  kind: "preflight_approval",
  category: "pull_request",
  action: "Merge pull request",
  target: "pill-tech/pill-router #412",
  undo: "Revert the merge commit on main",
  integration_id: "github",
  facts: [
    { label: "Title", value: "Error ledger: test the OAuth compaction decline" },
    { label: "Into", value: "main from wip/error-ledger" },
    { label: "Changes", value: "+214 −38 in 6 files" },
  ],
  chips: [
    { label: "CI", value: "Failed", tone: "fault" },
    { label: "Review", value: "Approved", tone: "ok" },
    { label: "Conflicts", value: "None", tone: "quiet" },
  ],
  approve_label: "Merge",
};
const LEASE = (extra: Record<string, unknown>) => ({
  kind: "secret_lease",
  vault_integration: "Bitwarden",
  vault_profile: "Work",
  vault_profile_id: "ipr_01MA7Q2DJ814T25XWYC7C3DDYH",
  item_name: "Cloudflare API token",
  item_ref: "Infra/Cloudflare/pill.dev DNS",
  target_host: "api.cloudflare.com",
  target_integration: "cloudflare",
  env: "CLOUDFLARE_API_TOKEN",
  ttl_secs: 900,
  // As the record stamps every lease from the start (NI-P3-C): locked, its lease pending.
  vault_state: "locked",
  lease_status: "pending",
  why: "Rotate the pill.dev DNS records for the new release host",
  // Never a field the record keeps: here so the sheet can prove no reader draws it.
  secret: NEVER_SHOWN,
  value: NEVER_SHOWN,
  ...extra,
});

const yes = { value: { kind: "yes" }, through: "web", at: NOW - 2 * MIN };
const no = { value: { kind: "no" }, through: "web", at: NOW - 2 * MIN };

type State = { title: string; spec: Record<string, unknown>; answer?: unknown; edited?: boolean; edit?: boolean; action?: Record<string, unknown> };
/** A sent draft's yes, used by the hub, and the outward action it settles. */
const OAC = "oac_01MA7Q2DJ814T25XWYC7C3DDYJ";
const used = { ...yes, used: NOW - MIN };
const LONG_SUBJECT = "Q4 vendor renewal for Northfield and its three regional offices: signed order form, usage summary, revised payment terms and next steps";
const LONG_FILE = "Northfield Q4 vendor renewal order form with revised payment terms for the three regional offices (signed by both parties).pdf";
const LONG_NAME = '"Kim, Dana (Northfield Vendor Management and Procurement Operations)" <dana.kim.vendor-management@procurement.northfield.example>';
const STATES: Record<string, State> = {
  "od-email": { title: "Reply to Dana about the renewal", spec: EMAIL },
  "od-edited": { title: "Reply to Dana about the renewal", spec: EMAIL, edit: true },
  "od-invite": { title: "Invite Northfield to the renewal review", spec: INVITE },
  "od-long": { title: "Reply to Dana about the renewal", spec: { ...EMAIL, subject: LONG_SUBJECT, to: [LONG_NAME, "ops@northfield.example"], attachments: [{ name: LONG_FILE, attachment: "att_01MA7Q2DJ814T25XWYC7C3DDYP", media_type: "application/pdf", size: 4_000 }] } },
  "od-approved": { title: "Reply to Dana about the renewal", spec: { ...EMAIL, outward_action_id: OAC }, answer: yes, action: { status: "open", summary: "Q4 renewal" } },
  "od-sending": { title: "Reply to Dana about the renewal", spec: { ...EMAIL, outward_action_id: OAC }, answer: used, action: { status: "open", summary: "Q4 renewal" } },
  "od-sent": { title: "Reply to Dana about the renewal", spec: { ...EMAIL, outward_action_id: OAC }, answer: used, edited: true, action: { status: "resolved", summary: "Q4 renewal" } },
  "od-failed": { title: "Reply to Dana about the renewal", spec: { ...EMAIL, outward_action_id: OAC }, answer: used, action: { status: "cancelled", summary: "Not sent: Email failed (exit 1): 550 mailbox unavailable" } },
  "od-unsure": { title: "Reply to Dana about the renewal", spec: { ...EMAIL, outward_action_id: OAC }, answer: used, action: { status: "cancelled", summary: "Not confirmed: the server gave no answer" } },
  "pf-pandadoc": { title: "Send the Northfield MSA for signature", spec: PANDADOC },
  "pf-balanced": { title: "Post the December accruals", spec: JOURNAL(true) },
  "pf-fault": { title: "Post the December accruals", spec: JOURNAL(false) },
  "pf-payment": { title: "Pay the Hetzner invoice", spec: PAYMENT },
  "pf-deploy": { title: "Deploy pill-site", spec: DEPLOY },
  "pf-pr": { title: "Merge the error ledger tests", spec: PR },
  "pf-settled": { title: "Deploy pill-site", spec: { ...DEPLOY, outward_action_id: "oac_01MA7Q2DJ814T25XWYC7C3DDYK" }, answer: yes },
  "sl-locked": { title: "Use the Cloudflare token for DNS", spec: LEASE({ vault_state: "locked" }) },
  "sl-unlocked": { title: "Use the Cloudflare token for DNS", spec: LEASE({ vault_state: "unlocked", vault_unlocked_until: NOW + 4 * MIN + 32_000 }) },
  "sl-openbao": { title: "Use the deploy key for staging", spec: LEASE({ vault_integration: "openbao", vault_profile: "Infra", vault_profile_id: "ipr_01MA7Q2DJ814T25XWYC7C3DDYK", item_name: "Staging deploy key", item_ref: "kv/infra/staging/deploy", vault_state: "locked" }) },
  "sl-error": { title: "Use the Cloudflare token for DNS", spec: LEASE({ vault_state: "error" }) },
  // NI-W4: approved, the item fetched and the vault locked again at once; the lease still live.
  "sl-active": { title: "Use the Cloudflare token for DNS", spec: LEASE({ vault_state: "locked", lease_id: "slse_01MA7Q2DJ814T25XWYC7C3DDYM", lease_status: "active", lease_expires_at: NOW + 14 * MIN + 10_000 }), answer: yes },
  "sl-used": { title: "Use the Cloudflare token for DNS", spec: LEASE({ vault_state: "locked", lease_id: "slse_01MA7Q2DJ814T25XWYC7C3DDYP", lease_status: "used", lease_expires_at: NOW + 9 * MIN }), answer: yes },
  "sl-revoked": { title: "Use the Cloudflare token for DNS", spec: LEASE({ vault_state: "locked", lease_id: "slse_01MA7Q2DJ814T25XWYC7C3DDYQ", lease_status: "revoked" }), answer: yes },
  "sl-denied": { title: "Use the Cloudflare token for DNS", spec: LEASE({ vault_state: "locked", lease_status: "denied" }), answer: no },
  "sl-expired": { title: "Use the Cloudflare token for DNS", spec: LEASE({ lease_id: "slse_01MA7Q2DJ814T25XWYC7C3DDYN", lease_status: "expired", lease_expires_at: NOW - 5 * MIN }), answer: yes },
};
const st = STATES[state] ?? STATES["od-email"]!;
const kind = String(st.spec.kind);
const live = !st.answer;
const [askState, setAskState] = createSignal(live && q.get("ask") !== "answered" ? "open" : "answered");
(globalThis as { __nipAsk?: unknown }).__nipAsk = (to: string) => void setAskState(to);
const [role, setRole] = createSignal(q.get("role") ?? "owner");
(globalThis as { __nipRole?: unknown }).__nipRole = (to: string) => void setRole(to);
/** Sam's own row, as this device has it; none while it is unread. */
const sam = () => (role() === "unread" ? [] : [{ id: "mem_lab", name: "Sam", role: role() === "member" ? "member" : "owner" }]);
const ASK = {
  id: "ask_lab",
  // The revision the draft is read at: an edit saved here is taken at the next (`reply` below).
  rev: 40,
  thread: "thr_lab",
  project: "prj_lab",
  title: st.title,
  get state() {
    return askState();
  },
  brief: { context: kind === "secret_lease" ? "The DNS rotation needs the Cloudflare token for one run." : kind === "outward_draft" ? "Dana asked for the signed form and the usage numbers." : "Everything below is checked against the integration before it runs." },
  parts: [{ id: "p1", spec: st.spec, ...(st.edited ? { edited_by_member: true } : {}), ...(st.answer ? { answer: st.answer } : {}) }],
};

(globalThis as { __nip?: unknown }).__nip = {
  rows: {
    ask: { ask_lab: ASK },
    outward_action: st.action ? { [OAC]: { id: OAC, ...st.action } } : {},
    get member() {
      return Object.fromEntries(sam().map((m) => [m.id, m]));
    },
  },
  list: { project: [{ id: "prj_lab", name: "Pill" }],
    get member() {
      return [...sam(), ...(role() === "member" ? [{ id: "mem_bea", name: "Bea", role: "owner" }] : [])];
    },
    // The vaults' profiles, as Settings has them: a lease names its own by id, whatever its thread calls it.
    integration_profile: [
      { id: "ipr_01MA7Q2DJ814T25XWYC7C3DDYH", integration_id: "bitwarden", name: "Work" },
      { id: "ipr_01MA7Q2DJ814T25XWYC7C3DDYJ", integration_id: "bitwarden", name: "Personal" },
      { id: "ipr_01MA7Q2DJ814T25XWYC7C3DDYK", integration_id: "openbao", name: "Infra" },
    ],
  },
  // As the hub answers an edit: its new revision beside the answer's output, never inside it.
  reply: { "ask.edit": { rev: 41 } },
  output: {
    "integration.secret_lease_unlock": { kind: "secret_lease_vault_state", ask: "ask_lab", part: "p1", vault_state: "unlocked", vault_unlocked_until: NOW + 5 * MIN, revoked: 0 },
    "integration.secret_lease_lock": { kind: "secret_lease_vault_state", ask: "ask_lab", part: "p1", vault_state: "locked", revoked: 0 },
  },
  // `?refuse=unlock`: the hub refuses the unlock (a wrong master password), as it says it.
  ...(q.get("refuse") === "unlock" ? { refuse: { "integration.secret_lease_unlock": "the vault did not unlock with that master password" } } : {}),
  // `?hold=unlock`: the hub thinks about the unlock and has not answered yet.
  ...(q.get("hold") === "unlock" ? { hold: ["integration.secret_lease_unlock"] } : {}),
  // `?hub=hidden`: a hub that does not offer the unlock per lease, whatever else it says; `silent`: no welcome yet.
  ...(q.get("hub") === "hidden" ? { features: ["terminal_pty_v1", "vault_lease"] } : q.get("hub") === "silent" ? { features: undefined } : {}),
  sent: [],
};

const holder = document.createElement("div");
holder.style.display = "none";
holder.innerHTML = sprite;
document.body.prepend(holder);

const part = ASK.parts[0] as Record<string, unknown>;
const heading = () =>
  kind === "outward_draft" ? draftHeading(readOutwardDraft(st.spec).channel) : kind === "secret_lease" ? leaseHeading(readSecretLease(st.spec)) : `${readPreflight(st.spec).action}?`;

const Part = (p: { inline?: boolean; trail?: unknown }) =>
  kind === "outward_draft" ? (
    <OutwardDraftPart ask={ASK} part={part} inline={p.inline} heading={false} live={live} trail={p.trail as never} />
  ) : kind === "secret_lease" ? (
    <SecretLeasePart ask={ASK} part={part} inline={p.inline} heading={false} live={live} manage trail={p.trail as never} />
  ) : (
    <PreflightApprovalPart ask={ASK} part={part} inline={p.inline} heading={false} live={live} trail={p.trail as never} />
  );

const Shell = (p: { children: unknown }) => (
  <div class="bd" style={{ height: "auto", overflow: "visible" }}>
    <div class={phone ? "scr pd app r27 phn" : "scr pd app r27"} data-mode={mode} style={{ display: "block", height: "auto", "min-height": "100dvh", overflow: "visible" }}>
      {p.children as never}
    </div>
  </div>
);

/** The ask's page in Inbox (`AskView.tsx`): its title, then the part as its own section, Answer in words under it. */
const InboxPage = () => (
  <div class="main nar akv" data-ask={ASK.id} style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
    <Show when={phone}>
      <header class="pgh u-trail-h" data-trail="stacked">
        <LabTrail />
        <h1 class="tt who one akv-t u-trail-who">{ASK.title}</h1>
      </header>
    </Show>
    <Show when={!phone}>
      <div class="akv-nav" data-trail="stacked">
        <LabTrail />
      </div>
    </Show>
    <article class="akv-a" aria-labelledby="lab-h">
      <header class="akv-h">
        <Show when={!phone}>
          <h1 class="tt akv-t" id="lab-h">
            {ASK.title}
          </h1>
        </Show>
        <p class="akv-ctx">{ASK.brief.context}</p>
      </header>
      <div class="akv-parts">
        <section class="akv-pt akq" data-part="p1" aria-labelledby="lab-p1-h">
          <h2 class="akq-h" id="lab-p1-h" tabindex="-1">
            <span class="akv-q">{heading()}</span>
          </h2>
          <div class="akq-b">
            {/* An outward draft's Answer in words ends its own answers; the others' stands under them, as its own did before. */}
            <Part
              trail={
                live && drafts && kind === "outward_draft" ? (
                  <button type="button" class="lk">
                    Answer in words
                  </button>
                ) : undefined
              }
            />
            <Show when={live && !(drafts && kind === "outward_draft")}>
              <div class="ask akv-ctl">
                <div class="pt">
                  <div class="acts">
                    <button type="button" class="lk">
                      Answer in words
                    </button>
                  </div>
                </div>
              </div>
            </Show>
          </div>
        </section>
      </div>
    </article>
  </div>
);

const Card = () => (
  <section class="th pane" style={{ "min-height": "100dvh", height: "auto", overflow: "visible" }}>
    <div class="msgs" style={{ height: "auto", overflow: "visible" }}>
      <div class="tl" style={{ "max-width": "768px", "margin-inline": "auto", padding: phone ? "12px 16px" : "16px 24px", display: "grid", gap: "16px" }}>
        <div class="ag">
          <p>{ASK.brief.context}</p>
        </div>
        <article class="ask" aria-label={ASK.title}>
          <h3>
            <span>{ASK.title}</span>
          </h3>
          <p class="q wh">Assistant in this thread</p>
          <div class="pt">
            <Part
              inline
              trail={
                <span class="ask-trail">
                  <button type="button" class="lk ask-src">
                    <Ic i="i-open" class="ic s" />
                    Open thread
                  </button>
                  <button type="button" class="lk ask-dms">
                    Dismiss
                  </button>
                </span>
              }
            />
          </div>
        </article>
      </div>
    </div>
  </section>
);

// `__nipLeave()` takes it off the page, as the member leaving the screen does.
(globalThis as { __nipLeave?: unknown }).__nipLeave = render(() => <Shell>{surface === "card" ? <Card /> : <InboxPage />}</Shell>, document.getElementById("root")!);

/** The member's edit, made as they make it: an attachment taken off, a recipient added, the subject changed. */
async function edit() {
  const tick = () => new Promise((r) => requestAnimationFrame(() => r(null)));
  await tick();
  document.querySelector<HTMLButtonElement>(".od-file .od-x")?.click();
  await tick();
  document.querySelector<HTMLButtonElement>(".od-row .od-plus")?.click();
  await tick();
  const to = document.querySelector<HTMLInputElement>(".od-add");
  if (to) {
    to.value = "lee.wong@northfield.example,";
    to.dispatchEvent(new InputEvent("input", { bubbles: true }));
  }
  const sub = document.querySelector<HTMLTextAreaElement>(".nip-od textarea.od-title");
  if (sub) {
    sub.value = "Q4 renewal: signed order form";
    sub.dispatchEvent(new InputEvent("input", { bubbles: true }));
  }
  to?.blur();
  await tick();
}

requestAnimationFrame(() =>
  requestAnimationFrame(async () => {
    if (st.edit) await edit();
    // The device's own way to unlock is read once drawn: wait for it before the frame is taken.
    await new Promise((r) => setTimeout(r, 50));
    (window as { __nipLab?: unknown }).__nipLab = { surface, state, mode, phone, kind };
  }),
);
