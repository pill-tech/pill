#!/usr/bin/env node
// NI-W6's contact sheet on the real app (DocuSign and finance pre-flight cards; UI Quality Gate, layers 2 and 3): a
// real hub and the built app (demo/run.mjs through test/browser.mjs `openApp`, never a lab or a mockup), seeded the way
// agents seed it: two PDF Deliverables registered by a thread, a DocuSign envelope pre-flight that pins one, Stripe
// refund and live invoice, Xero invoice and manual journal, Bigcapital balanced and out-of-balance journal
// pre-flights; then the hub's DocuSign envelope ledger (`<hub data>/docusign-envelopes.json`: one envelope `sent` with
// 1 of 2 signed, one `signed`) written and the hub started again so it loads it. Drawn: Inbox's ask page for each
// pre-flight, a thread's inline ask cards, the Deliverable beside its thread with its signature pill and the pill's
// popover open, the Deliverable Expanded (signed, and sent with its popover), and the thread's Deliverables and files
// drawer with its signature tokens. At Desktop (1440x900, mouse), Tablet (834x1194 and 1194x834, finger) and Phone
// (390x844 and 844x390, finger), in Dark (ink) and Light (paper).
//
// Each frame is measured: no console or page error, no sideways scroll, the cards at least 8px from the sides, nothing
// running past its own box, every control at least 44px under a finger, no table, no subgrid, no orange fill or
// border, figures in tabular numerals, no raw id, no mid-dot and no status dot. Findings go to `audit.json` beside
// the shots; any is a failure (exit 1).
//
//   CHROME=/path/to/chrome node test/ni-w6-preflight-shots.mjs --out test/out/ni-w6 [--frames desk,tablet,tablet-l,phone,phone-l]
//     [--modes ink,paper] [--only inbox-docusign,panel-sent-pop] [--extra]
//
// `--extra` adds a second thread of files at the edges of the design (a file delivered to three signers with long names,
// one declined on its third revision, one voided, one with an Arabic name): their cards, their bars and popovers, the
// drawer, a page read right to left, the fullest bar (Save failed beside Undo and Redo), an older revision, a proposal
// waiting and one in view, and a paid session running with the sidebar away. Left out, the sheet is the same 16 surfaces
// as ever, and a signed file's bar with Find open on a phone held upright. A signed file's bar is pressed point by point in every shot under a finger: 44px that answer for each button.
//
// Needs the release hub and the stand-in node built from this branch (`cargo build --release -p pill-hub` and
// `cargo build --release -p pill-sync --example stand_in_node`, or `npm -C ../sync run stand-in`) and the app built
// (`npm run build`), as every test that opens the app does.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS, openApp } from "./browser.mjs";
import { createHash } from "node:crypto";
import { cmd, hubRead, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "test/out/ni-w6");
const ONLY_FRAMES = flag("frames", "desk,tablet,tablet-l,phone,phone-l").split(",");
const MODES = ["ink", "paper"].filter((m) => flag("modes", "ink,paper").split(",").includes(m));
const ONLY = flag("only", "").split(",").filter(Boolean);
const EXTRA = argv.includes("--extra");
mkdirSync(OUT, { recursive: true });
const J = JSON.stringify;
// No track offers signatures while there is no e-signature integration to connect (`src/features.ts`): this hub is told to.
process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}"), PILL_HUB_FEATURES: "deliverable_signature_status" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "tablet-l", width: 1194, height: 834, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "phone-l", width: 844, height: 390, finger: true },
  // Drawn only when named (`--frames phone-s,phone-xs`): a small Android, and the narrowest screen kept whole.
  { name: "phone-s", width: 360, height: 780, finger: true },
  { name: "phone-xs", width: 320, height: 568, finger: true },
  // A large iPad: the one a finger opens the Side Panel on.
  { name: "tablet-xl", width: 1366, height: 1024, finger: true },
];
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

// ------------------------------------------------------------------------------------------------ the seed

/** A one-page PDF with a heading and lines of text: enough for the PDF reader to draw. */
export function textPdf(title, lines) {
  const esc = (s) => s.replace(/[\\()]/g, (c) => `\\${c}`);
  const body = [`BT /F1 22 Tf 72 720 Td (${esc(title)}) Tj ET`, ...lines.map((l, i) => `BT /F1 12 Tf 72 ${680 - i * 20} Td (${esc(l)}) Tj ET`)].join("\n");
  const objs = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
    `<< /Length ${Buffer.byteLength(body)} >>\nstream\n${body}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  ];
  let out = "%PDF-1.4\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(Buffer.byteLength(out));
    out += `${i + 1} 0 obj\n${o}\nendobj\n`;
  });
  const xref = Buffer.byteLength(out);
  out += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("")}`;
  out += `trailer\n<< /Size ${objs.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(out, "latin1");
}

const pf = (spec) => ({ id: "p1", kind: "preflight_approval", ...spec });
const askOf = (out) => out?.result?.output?.ask ?? out?.output?.ask ?? null;

/** Every pre-flight raised, each from the thread it acts for: `{ key: { id, title, thread } }`. */
export function seedPreflights(hub, { project, docs, money }) {
  const raise = (key, thread, title, context, part) => {
    const out = cmd(hub, "ask.raise", { title, context, parts: [pf(part)] }, thread);
    const ask = askOf(out);
    if (!ask?.id) throw new Error(`${key} was not asked: ${J(out).slice(0, 800)}`);
    return { id: ask.id, title, thread };
  };
  const asks = {};
  asks.docusign = raise("docusign", docs.thread, "Send the Northfield order form for signature", "Two signers, in order. DocuSign emails each one when it is their turn.", {
    action: "Send for signature",
    target: "Northfield order form",
    undo: "Void the envelope in DocuSign before the last signer signs",
    category: "signature",
    integration_id: "docusign",
    facts: [
      { label: "Envelope", value: "Order form, 2 pages" },
      { label: "Subject", value: "Please sign: Northfield order form" },
      { label: "Expires", value: "In 14 days" },
    ],
    deliverables: [{ deliverable: docs.sent, title: "Northfield order form.pdf", media_type: "application/pdf" }],
    signers: [
      { name: "Dana Ruiz", email: "dana@northfield.example", role: "Client", order: 1 },
      { name: "Lee Park", email: "lee@northfield.example", role: "Counter-signer", order: 2 },
    ],
    approve_label: "Approve to sign",
    outward_kind: "signature",
  });
  asks.refund = raise("refund", money.thread, "Refund the duplicate Northfield charge", "The card was charged twice for the same invoice.", {
    action: "Refund charge",
    target: "Northfield Supply, duplicate charge",
    undo: "A refund cannot be taken back: charge again to reverse it",
    category: "finance",
    integration_id: "stripe",
    facts: [
      { label: "Customer", value: "Northfield Supply" },
      { label: "Card", value: "Visa ending 4242" },
      { label: "Reason", value: "Duplicate" },
    ],
    line_items: [{ description: "Annual plan, duplicate", amount: 129_000 }],
    totals: { currency: "USD", total: 129_000 },
    outward_kind: "payment",
  });
  asks.invoice = raise("invoice", money.thread, "Send the December invoice to Atlas Studio", "Finalized and emailed once approved.", {
    action: "Finalize and send invoice",
    target: "Atlas Studio, December",
    undo: "Void the invoice in Stripe",
    category: "finance",
    integration_id: "stripe",
    facts: [{ label: "Due", value: "Net 30" }],
    line_items: [
      { description: "Design retainer", quantity: 1, amount: 480_000, tax: 96_000 },
      { description: "Prototype sprint", quantity: 2, amount: 240_000, tax: 48_000 },
    ],
    totals: { currency: "USD", subtotal: 720_000, tax: 144_000, total: 864_000 },
    outward_kind: "invoice",
  });
  asks.xeroInvoice = raise("xeroInvoice", money.thread, "Authorise the Harbor Labs invoice in Xero", "Moves it from draft to awaiting payment.", {
    action: "Authorise invoice",
    target: "INV-0412, Harbor Labs",
    undo: "Void the invoice in Xero",
    category: "finance",
    integration_id: "xero",
    line_items: [
      { description: "Consulting, November", account: "200 Sales", quantity: 12, amount: 180_000, tax: 27_000 },
      { description: "Travel", account: "200 Sales", quantity: 1, amount: 32_000, tax: 0 },
    ],
    totals: { currency: "EUR", subtotal: 212_000, tax: 27_000, total: 239_000 },
    outward_kind: "invoice",
  });
  asks.xeroJournal = raise("xeroJournal", money.thread, "Post the December accruals journal in Xero", "Accrues hosting and contractors for December.", {
    action: "Post manual journal",
    target: "December accruals",
    undo: "Void the journal in Xero",
    category: "finance",
    integration_id: "xero",
    line_items: [
      { description: "Hosting", account: "6100 Hosting", debit: 184_250 },
      { description: "Contractors", account: "6200 Contractors", debit: 420_000 },
      { description: "Accrued expenses", account: "2100 Accruals", credit: 604_250 },
    ],
    totals: { currency: "EUR", debit_total: 604_250, credit_total: 604_250 },
    outward_kind: "journal",
  });
  asks.bcBalanced = raise("bcBalanced", money.thread, "Publish the payroll journal in Bigcapital", "December payroll, balanced.", {
    action: "Publish journal",
    target: "JE-1214, December payroll",
    undo: "Unpublish and delete the journal in Bigcapital",
    category: "finance",
    integration_id: "bigcapital",
    line_items: [
      { description: "Salaries", account: "5000 Payroll", debit: 1_250_000 },
      { description: "Payroll taxes", account: "5010 Payroll tax", debit: 187_500 },
      { description: "Bank", account: "1000 Operating", credit: 1_437_500 },
    ],
    totals: { currency: "USD", debit_total: 1_437_500, credit_total: 1_437_500 },
    outward_kind: "journal",
  });
  asks.bcUnbalanced = raise("bcUnbalanced", money.thread, "Publish the equipment journal in Bigcapital", "One line is short: this one does not balance.", {
    action: "Publish journal",
    target: "JE-1215, equipment",
    undo: "Unpublish and delete the journal in Bigcapital",
    category: "finance",
    integration_id: "bigcapital",
    line_items: [
      { description: "Laptops", account: "1500 Equipment", debit: 640_000 },
      { description: "Bank", account: "1000 Operating", credit: 600_000 },
    ],
    totals: { currency: "USD" },
    outward_kind: "journal",
  });
  return asks;
}

/** The hub's DocuSign ledger: the order form `sent` (1 of 2 signed), the NDA `signed`. */
export function envelopeLedger({ docs, project, ask, now = Date.now() }) {
  const signers = (second) => [
    { name: "Dana Ruiz", email: "dana@northfield.example", role: "Client", order: 1, status: "completed" },
    { name: "Lee Park", email: "lee@northfield.example", role: "Counter-signer", order: 2, status: second },
  ];
  const entry = (envelope, deliverable, status, second, ago) => ({
    envelope_id: envelope,
    integration: "docusign",
    profile_id: null,
    thread: docs.thread,
    ask,
    outward_action_id: null,
    deliverables: [deliverable],
    status,
    signers: signers(second),
    created_at: now - ago - 3_600_000,
    updated_at: now - ago,
    // Far off: a seed's envelope is never polled while the shots are taken (no DocuSign here).
    next_poll_at: now + 86_400_000,
    attempts: 0,
    terminal_at: status === "signed" ? now - ago : null,
    last_refresh_at: null,
  });
  void project;
  return {
    version: 1,
    envelopes: [entry("8f2c1d9a-4b6e-4c1a-9d3e-2b7f0c5a1e01", docs.sent, "sent", "sent", 1_800_000), entry("1a7e3b5c-9d2f-4e8a-b6c4-0f1d2e3a4b02", docs.signed, "signed", "completed", 7_200_000)],
  };
}

/** The edges (`--extra`): three files of a second thread, and their envelopes for the ledger. */
export function seedEdges(hub, { project, thread, ask, now = Date.now() }) {
  const file = (name, title) => registerKept(hub, { project, thread, name, mime: "application/pdf", bytes: textPdf(title, ["Term: 24 months", "Notice: 60 days"]) });
  const edges = { delivered: file("Halcyon Logistics master services agreement 2027.pdf", "Master services agreement"), declined: file("Vendor renewal.pdf", "Vendor renewal"), voided: file("Lease addendum.pdf", "Lease addendum"), arabic: file("عقد الخدمات.pdf", "Services agreement"), proposed: file("Supply schedule.pdf", "Supply schedule") };
  /** Revision `n` of a file, on its head; `proposed` waits for a person. */
  const revise = (deliverable, title, n, proposed = false) => {
    const head = hubRead(hub, "deliverables.get", { deliverable })?.head?.id;
    const bytes = textPdf(title, ["Term: 24 months", `Cut ${n}`]);
    const att = uploadKept(hub, `${title}.pdf`, "application/pdf", bytes);
    cmd(hub, "deliverable.commit_revision", { deliverable, ...(proposed ? { state: "proposed" } : {}), parents: head ? [head] : [], content_ref: { kind: "attachment", attachment: att }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: `Cut ${n}` }, thread);
  };
  // The declined one is on its third revision: its bar carries Version history beside the signature. The schedule is
  // too, with a fourth proposed: its bar carries the pill of proposals waiting as well.
  for (const n of [2, 3]) revise(edges.declined, "Vendor renewal", n), revise(edges.proposed, "Supply schedule", n);
  revise(edges.proposed, "Supply schedule", 4, true);
  const entry = (envelope, deliverable, status, signers, ago) => ({
    envelope_id: envelope,
    integration: "docusign",
    profile_id: null,
    thread,
    ask,
    outward_action_id: null,
    deliverables: [deliverable],
    status,
    signers: signers.map(([name, email, role, st], i) => ({ name, email, role, order: i + 1, status: st })),
    created_at: now - ago - 3_600_000,
    updated_at: now - ago,
    next_poll_at: now + 86_400_000,
    attempts: 0,
    terminal_at: status === "delivered" || status === "sent" ? null : now - ago,
    last_refresh_at: null,
  });
  return {
    edges,
    envelopes: [
      entry("3d5e7f90-1a2b-4c3d-8e4f-5a6b7c8d9e01", edges.delivered, "delivered", [
        ["Alexandria Montgomery-Whitfield", "alexandria.montgomery-whitfield@halcyon-logistics.example", "Chief Procurement Officer", "completed"],
        ["Bo Li", "bo@halcyon-logistics.example", "Finance", "delivered"],
        ["Priya Raman", "priya@northfield.example", "Counter-signer", "created"],
      ], 5_400_000),
      entry("4e6f8a01-2b3c-4d4e-9f5a-6b7c8d9e0f12", edges.declined, "declined", [
        ["Dana Ruiz", "dana@northfield.example", "Client", "completed"],
        ["Omar Haddad", "omar@vendor.example", "Vendor", "declined"],
      ], 93_600_000),
      entry("5f7a9b12-3c4d-4e5f-8a6b-7c8d9e0f1a23", edges.voided, "voided", [["Lee Park", "lee@northfield.example", "Tenant", "sent"]], 266_400_000),
      entry("6a8b0c23-4d5e-4f6a-9b7c-8d9e0f1a2b34", edges.arabic, "sent", [
        ["Dana Ruiz", "dana@northfield.example", "Client", "completed"],
        ["Lee Park", "lee@northfield.example", "Counter-signer", "sent"],
      ], 3_600_000),
      entry("7b9c1d34-5e6f-4a7b-8c8d-9e0f1a2b3c45", edges.proposed, "delivered", [
        ["Dana Ruiz", "dana@northfield.example", "Client", "completed"],
        ["Bo Li", "bo@halcyon-logistics.example", "Supplier", "delivered"],
      ], 7_200_000),
    ],
  };
}

// ------------------------------------------------------------------------------------------------ the measure

const SCOPE = ".nip, .dlv-sig-btn, .dlv-sig-pop, .dlc-sig, .te-in";
const AUDIT = `(() => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  const orange = (v) => {
    const m = /rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?/.exec(v);
    if (!m || (m[4] !== undefined && Number(m[4]) < 0.05)) return false;
    const [r, g, b] = [m[1], m[2], m[3]].map((n) => Number(n) / 255);
    const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
    if (d < 0.2 || mx !== r) return false;
    const h = (60 * ((g - b) / d) + 360) % 360;
    return h >= 18 && h <= 48;
  };
  const scope = [...document.querySelectorAll(${J(SCOPE)})].filter((el) => el.getClientRects().length);
  for (const el of scope) {
    const name = el.className && typeof el.className === "string" ? el.className.split(" ")[0] : el.tagName;
    const r = el.getBoundingClientRect();
    if (el.matches(".nip, .dlv-sig-pop") && r.width && (r.left < 8 - 0.5 || vw - r.right < 8 - 0.5)) out.push("edge: " + name + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
    if (el.matches(".nip, .dlv-sig-pop")) for (const c of el.querySelectorAll("*")) {
      const cr = c.getBoundingClientRect();
      if (cr.width && cr.right > r.right + 1 && getComputedStyle(c).position !== "absolute") { out.push("overflow: " + (c.className || c.tagName) + " " + Math.round(cr.right - r.right) + "px"); break; }
    }
    const text = el.textContent || "";
    if (text.includes("\\u00b7")) out.push("mid-dot in " + name);
    if (/Needs you|Sidebar page/.test(text)) out.push("a retired word in " + name);
    const raw = (el.innerText || "").match(/\\b(dlv|del|ask|oac|thr|att)_[0-9A-HJKMNP-TV-Z]{26}\\b/);
    if (raw) out.push("a raw id drawn in " + name + ": " + raw[0]);
    if (el.querySelector("table")) out.push("a table in " + name);
    if (el.querySelector("[class*=dot]:not(.u-ic):not(svg)")) out.push("a status dot in " + name);
    for (const c of [el, ...el.querySelectorAll("*")]) {
      const cs = getComputedStyle(c);
      if (/subgrid/.test(cs.gridTemplateColumns + cs.gridTemplateRows)) out.push("subgrid in " + name + ": " + c.className);
      if (orange(cs.backgroundColor) || (cs.borderTopStyle !== "none" && parseFloat(cs.borderTopWidth) > 0 && orange(cs.borderTopColor))) out.push("orange in " + name + ": " + c.className);
    }
    for (const n of el.querySelectorAll(".num")) if (!/tabular-nums/.test(getComputedStyle(n).fontVariantNumeric)) out.push("figures not tabular in " + name + ": " + n.textContent.trim());
  }
  // As layout-lint measures it: the area that takes the tap, probed at the floor's distance.
  if (matchMedia("(pointer: coarse)").matches) for (const c of document.querySelectorAll(".nip :is(button, a[href]), .dlv-sig-btn, .dlv-sig-pop button, .te-in button")) {
    const r0 = c.getBoundingClientRect();
    if (!r0.width || !r0.height) continue;
    const r = c.getBoundingClientRect();
    if (r.bottom < 0 || r.top > innerHeight) continue;
    const need = 44;
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    const hits = (px, py) => { const h = document.elementFromPoint(px, py); return !!h && (h === c || c.contains(h)); };
    const okH = r.height + 0.5 >= need || (hits(x, y - need / 2 + 1) && hits(x, y + need / 2 - 1));
    const okW = r.width + 0.5 >= need || (hits(x - need / 2 + 1, y) && hits(x + need / 2 - 1, y));
    if (!okH || !okW) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.className) + " " + Math.round(r.width) + "x" + Math.round(r.height));
  }
  return out;
})()`;

/**
 * A signed file's bar, measured in every shot that draws one: its words whole, nothing of it under another part of it,
 * and, on two lines, the name and the second line starting at one edge, whichever way the name or the page reads.
 */
const BAR = `(() => {
  const out = [];
  const bar = document.querySelector(".dlv > .dlv-bar");
  const sig = bar?.querySelector(".dlv-sig-btn");
  if (!sig) return out;
  const seen = (el) => { if (!el) return null; const r = el.getBoundingClientRect(); const cs = getComputedStyle(el); return r.width > 1 && r.height > 1 && cs.visibility !== "hidden" && cs.display !== "none" ? r : null; };
  // What is drawn of an element's words: past its box they are cut (an ellipsis), so they are not there.
  const words = (el) => { const g = document.createRange(); g.selectNodeContents(el); const r = g.getBoundingClientRect(), b = el.getBoundingClientRect(); return { left: Math.max(r.left, b.left), right: Math.min(r.right, b.right), top: Math.max(r.top, b.top), bottom: Math.min(r.bottom, b.bottom) }; };
  const title = bar.querySelector(".dlv-title");
  const face = sig.querySelector(".dlv-sig-face");
  const rev = bar.querySelector(".dlv-rev");
  const save = bar.querySelector(".dlv-save:is(.is-error,.is-conflict)");
  for (const [name, el] of [["signature word", sig.querySelector(".dlv-sig-word")], ["revision", rev?.querySelector(".dlv-rev-word") ?? rev], ["save word", save]]) if (el && seen(el) && el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).display !== "inline") out.push("bar: the " + name + " is cut: " + el.scrollWidth + " in " + el.clientWidth);
  if (save && !seen(save)) out.push("bar: the save word is not drawn");
  // Faces and words, never the clear room round them that takes a finger's press.
  const faceOf = (el) => { const r = el.getBoundingClientRect(); const cs = getComputedStyle(el); const px = (k) => parseFloat(cs[k]) || 0; return { left: r.left + px("borderLeftWidth"), right: r.right - px("borderRightWidth"), top: r.top + px("borderTopWidth"), bottom: r.bottom - px("borderBottomWidth") }; };
  const plate = bar.querySelector(".dlv-proposal-pill > .dlv-pill-plate"), toHead = bar.querySelector(".dlv-head-btn"), session = bar.querySelector(".scp");
  // The name is never squeezed away: a few letters and its extension at the least.
  if (title.clientWidth < 40) out.push("bar: the name has " + title.clientWidth + "px");
  const rest = bar.querySelector(".dlv-save:not(.is-error, .is-conflict)");
  const parts = [["name", title.clientWidth ? words(title) : null], ["word at rest", rest && rest.clientWidth > 1 && seen(rest) ? words(rest) : null], ["signature", seen(face)], ["proposals", seen(plate)], ["back to the head", toHead && seen(toHead) ? faceOf(toHead) : null], ["live session", seen(session)], ["revision", rev && seen(rev) ? words(rev.querySelector(".dlv-rev-word") ?? rev) : null], ["save word", save && seen(save) ? words(save) : null], ...[...bar.querySelectorAll(".dlv-back, .dlv-bar-slot[data-slot=right] button")].filter(seen).map((b) => [b.getAttribute("aria-label") || b.title || "a button", faceOf(b)])].filter(([, r]) => r);
  for (let i = 0; i < parts.length; i++) for (let j = i + 1; j < parts.length; j++) {
    const [a, ra] = parts[i], [b, rb] = parts[j];
    const w = Math.min(ra.right, rb.right) - Math.max(ra.left, rb.left), h = Math.min(ra.bottom, rb.bottom) - Math.max(ra.top, rb.top);
    if (w > 1 && h > 1) out.push("bar: " + a + " over " + b + " by " + Math.round(w) + "x" + Math.round(h));
  }
  // The actions are one group at the bar's end: no button left behind beside the name.
  const acts = [...bar.querySelectorAll(".dlv-bar-slot:not([data-slot=left]) button")].filter(seen).map((b) => b.getBoundingClientRect()).sort((a, b) => a.left - b.left);
  if (bar.closest(".dlv").clientWidth < 600) for (let i = 1; i < acts.length; i++) if (acts[i].left - acts[i - 1].right > 24) out.push("bar: " + Math.round(acts[i].left - acts[i - 1].right) + "px between two actions");
  // Under a finger, what a tap really presses: from each button's middle and near both its ends, up and down until the
  // page answers with something else. 44px of it, and nowhere inside it another button. (Not while a popover covers it.)
  if (matchMedia("(pointer: coarse)").matches && !document.querySelector(".dlv-sig-pop, .dlv-rev-menu")) for (const c of [...bar.querySelectorAll("button, a[href]")].filter(seen)) {
    const r = c.getBoundingClientRect(), y = r.top + r.height / 2, round = Math.min(22, r.width / 2 - 1);
    const at = (px, py) => document.elementFromPoint(px, py);
    const mine = (h) => !!h && (h === c || c.contains(h));
    const name = c.getAttribute("aria-label") || c.textContent.trim() || c.className;
    for (const x of [r.left + round, r.left + r.width / 2, r.right - round]) {
      let up = 0, down = 0;
      while (up < 40 && mine(at(x, y - up - 1))) up++;
      while (down < 40 && mine(at(x, y + down))) down++;
      if (up + down < 43.5) { const h = at(x, y - up - 1); const over = up < 21 ? h?.closest("button") : null; out.push("bar: " + name + " takes a tap over " + (up + down) + "px of 44" + (over ? ", then " + (over.getAttribute("aria-label") || over.className) + " does" : "")); break; }
    }
  }
  // The narrow rule names the left slot's parts one by one (never every child: css-has-perf.test.mjs): each takes its order.
  if (bar.closest(".dlv").clientWidth < 600) for (const c of bar.querySelector(".dlv-bar-slot[data-slot=left]").children) if (getComputedStyle(c).order === "0" && !c.matches(".dlv-back, .dlv-drag-handle")) out.push("bar: a part the narrow bar does not name: " + (c.className || c.tagName));
  const br = bar.getBoundingClientRect();
  for (const [a, r] of parts) if (r.left < br.left - 1 || r.right > br.right + 1 || r.top < br.top - 1 || r.bottom > br.bottom + 1) out.push("bar: " + a + " runs past it");
  // What is true of the file stands on one line: none of it falls to a line of its own.
  const middle = (r) => (r.top + r.bottom) / 2;
  for (const [a, r] of parts) if (["proposals", "back to the head", "live session", "revision", "save word", "word at rest"].includes(a) && Math.abs(middle(r) - middle(seen(face))) > 6) out.push("bar: " + a + " is not on the signature's line");
  const two = seen(face).top > title.getBoundingClientRect().top + 12;
  if (bar.closest(".dlv").clientWidth < 600 && !two) out.push("bar: a narrow one on one line");
  if (two) {
    const rtl = getComputedStyle(bar).direction === "rtl";
    const start = (r) => (rtl ? -r.right : r.left);
    const second = parts.filter(([n]) => ["signature", "revision", "save word"].includes(n)).map(([, r]) => start(r));
    const off = start(words(title)) - Math.min(...second);
    if (Math.abs(off) > 1.5) out.push("bar: the name starts " + Math.round(off * 10) / 10 + "px from the second line");
    if (rev?.matches(".dlv-rev-btn")) { const cs = getComputedStyle(rev); if (new Set([cs.borderTopWidth, cs.borderRightWidth, cs.borderBottomWidth, cs.borderLeftWidth]).size > 1) out.push("bar: the revision's pressed face is uneven"); }
  }
  return out;
})()`;

// ------------------------------------------------------------------------------------------------ the run

const audit = [];
let count = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger && ONLY_FRAMES.includes(f.name));
  if (!frames.length) continue;
  const first = frames[0];
  const app = await openApp({ width: first.width, height: first.height, restartable: true, listen: true, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    const project = app.world.projects[0];
    const thread = (title) => {
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const id = rows(app.hub, "thread").find((t) => t.title === title)?.id;
      if (!id) throw new Error(`the thread ${title} was not made`);
      return id;
    };
    const docsThread = thread("Northfield contract");
    const docs = {
      thread: docsThread,
      sent: registerKept(app.hub, { project, thread: docsThread, name: "Northfield order form.pdf", mime: "application/pdf", bytes: textPdf("Northfield order form", ["Annual plan, 25 seats", "Term: 12 months", "Total: USD 31,200", "Signed by both parties below."]) }),
      signed: registerKept(app.hub, { project, thread: docsThread, name: "Mutual NDA.pdf", mime: "application/pdf", bytes: textPdf("Mutual non-disclosure agreement", ["Between Northfield Supply and pill.dev", "Term: 2 years"]) }),
    };
    const money = { thread: thread("December close") };
    // A file with no signature: its bar is one line, Find's row under it.
    docs.plain = registerKept(app.hub, { project, thread: money.thread, name: "Offsite agenda.pdf", mime: "application/pdf", bytes: textPdf("Offsite agenda", ["Day one: planning", "Day two: review"]) });
    const asks = seedPreflights(app.hub, { project, docs, money });
    const ledger = envelopeLedger({ docs, project, ask: asks.docusign.id });
    const edgeThread = EXTRA ? thread("Vendor renewals") : null;
    const more = edgeThread ? seedEdges(app.hub, { project, thread: edgeThread, ask: asks.docusign.id }) : null;
    if (more) ledger.envelopes.push(...more.envelopes);
    writeFileSync(join(app.hub, "docusign-envelopes.json"), J(ledger, null, 2));
    await app.restartHub();
    await sleep(1500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')", 60_000);
    try {
      const seen = hubRead(app.hub, "deliverables.signature_status", { deliverables: [docs.sent, docs.signed] });
      console.log(`signature_status after restart: ${J(seen).slice(0, 400)}`);
    } catch (e) {
      console.log(`signature_status not read from the CLI (app-only read): ${String(e).slice(0, 200)}`);
    }

    const go = (to) => app.run(`__pill.go(${J(to)})`);
    const openAsk = async (ask) => {
      await go({ project, screen: { kind: "needs", ask: ask.id } });
      await app.until(`!!document.querySelector(${J(`.main.akv[data-ask="${ask.id}"] .nip-pf`)})`, 20_000);
    };
    const cardOf = (ask) => `[...document.querySelectorAll('article.ask')].find((c) => (c.textContent || '').includes(${J(ask.title)}) && c.querySelector('.nip-pf'))`;
    const openCard = async (ask) => {
      await go({ project, screen: { kind: "thread", id: ask.thread } });
      await app.until(`(() => { const c = ${cardOf(ask)}; if (c) c.scrollIntoView({ block: 'start' }); return !!c; })()`, 20_000);
    };
    const cardOfDoc = (id) => `document.querySelector(${J(`.dlc[data-deliverable="${id}"]`)})`;
    /** Whether a card's signature token is on screen, under nothing: what a shot of a card is for. */
    const tokenSeen = (id) => `(() => { const t = ${cardOfDoc(id)}?.querySelector('.dlc-sig'); if (!t) return false; const r = t.getBoundingClientRect(); const h = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return !!h && (h === t || t.contains(h)); })()`;
    /**
     * A file's card scrolled into view and staying there. A thread holds itself at its end until its reader scrolls up
     * (thread/follow.ts), so a bare scrollIntoView is taken back before the shot: scroll up as a reader does first. The
     * token is what is centred, never the card: a phone on its side shows a strip of the thread shorter than one card.
     */
    const showCard = async (id, from) => {
      await go({ project, screen: { kind: "thread", id: from } });
      await app.until(`!!${cardOfDoc(id)}?.querySelector('.dlc-sig')`, 20_000);
      for (let still = 0, tries = 0; still < 4; tries++) {
        if (tries > 40) throw new Error("the card's signature token never stayed in view");
        const seen = await app.run(tokenSeen(id));
        still = seen ? still + 1 : 0;
        if (!seen) await app.run(`(() => { const c = ${cardOfDoc(id)}; c.dispatchEvent(new WheelEvent('wheel', { deltaY: -40, bubbles: true, cancelable: true })); c.querySelector('.dlc-sig').scrollIntoView({ block: 'center' }); })()`);
        await sleep(200);
      }
    };
    /** The file opened from its card, as a person opens it: beside the thread from 900px of host, else Expanded / Full screen. */
    const openPanel = async (id, from = docs.thread, by = ".dlc-act") => {
      await go({ project, screen: { kind: "thread", id: from } });
      await app.until(`(() => { const c = ${cardOfDoc(id)}; if (c) c.scrollIntoView({ block: 'center' }); return !!c; })()`, 20_000);
      await app.until(`!!${cardOfDoc(id)}?.querySelector(${J(by)})`, 20_000);
      await app.run(`${cardOfDoc(id)}.querySelector(${J(by)}).click()`);
      await app.until(`!!document.querySelector('.dlv .dlv-sig-btn')`, 20_000);
    };
    const openExpanded = async (id, drawn = ".dlv .dlv-sig-btn") => {
      await go({ project, screen: { kind: "deliverable", id } });
      await app.until(`!!document.querySelector(${J(drawn)})`, 20_000);
    };
    // Pressed as a person presses it (a mouse, or a finger's tap): a script's click() reads as the keyboard's, and the
    // popover's first control would be drawn focused.
    const press = async (sel) => {
      await sleep(250);
      const at = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      if (finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
    };
    const popOpen = async () => {
      await press(".dlv .dlv-sig-btn");
      await app.until(`!!document.querySelector('.dlv-sig-pop .dlv-sig-row')`, 5_000);
    };
    /** Find opened from More, as a person on a phone opens it, and a word looked for. */
    const findOpen = async (words) => {
      const item = `[...document.querySelectorAll('[role=menuitem]')].find((i) => i.textContent.trim().startsWith('Find in file'))`;
      await press('.dlv > .dlv-bar [aria-label="More"]');
      await app.until(`(() => { const i = ${item}; if (i) i.dataset.w6 = 'find'; return !!i; })()`, 10_000);
      await press("[data-w6=find]");
      await app.until("!!document.querySelector('.dlv > .dlv-bar > .dlv-find-row .dlv-find-input')", 10_000);
      await app.run("document.querySelector('.dlv-find-row .dlv-find-input').focus()");
      await app.send("Input.insertText", { text: words });
      await sleep(600);
    };
    /** The page read right to left, as an Arabic or Hebrew app is. */
    const rightToLeft = async () => {
      await app.run("document.documentElement.dir = 'rtl'");
      await sleep(300);
    };
    /**
     * The fullest a narrow bar gets: Save failed beside the signature, with a phone's Undo and Redo among the actions. A
     * PDF seeded here has no edit to fail, so the page is put in that state: the bar's own save word and class, and the
     * tool group OfficeView.tsx draws there, made of the bar's own icon button.
     */
    const fullBar = async ({ failed = true } = {}) => {
      await app.run(`(() => {
        const bar = document.querySelector('.dlv > .dlv-bar');
        const save = bar.querySelector('.dlv-save');
        if (${failed}) save.className = 'dlv-save is-error', save.textContent = 'Save failed';
        const nav = bar.querySelector('.dlv-nav-tools');
        if (!nav) return;
        const group = document.createElement('div');
        group.className = 'dlv-tool-group dlv-nav-history';
        for (const [label, icon] of [['Undo', 'i-undo'], ['Redo', 'i-redo']]) {
          const b = bar.querySelector('[aria-label="More"]').cloneNode(true);
          b.removeAttribute('id');
          b.setAttribute('aria-label', label);
          b.title = label;
          b.className = 'dlv-tool is-icon';
          b.querySelector('use')?.setAttribute('href', b.querySelector('use').getAttribute('href').replace(/#.*/, '#' + icon));
          group.append(b);
        }
        nav.replaceChildren(group);
      })()`);
      await sleep(200);
    };
    /** An older revision, picked from Version history as a person picks it: the bar offers the way back to the head. */
    const older = async (n) => {
      await press(".dlv .dlv-rev-btn");
      await app.until(`(() => { const r = [...document.querySelectorAll('.dlv-rev-menu .dlv-rev-row')].find((x) => x.querySelector('.dlv-rev-seq')?.textContent.trim() === 'Rev ${n}'); if (r) r.dataset.w6 = 'pick'; return !!r; })()`, 10_000);
      await press('.dlv-rev-menu [data-w6="pick"]');
      await app.until(`!document.querySelector('.dlv-rev-menu') && !!document.querySelector('.dlv .dlv-head-btn') && !!document.querySelector('.dlv .dlv-sig-btn')`, 15_000);
    };
    const inView = (revision) => `(document.querySelector('.dlv > .dlv-bar .dlv-rev')?.title ?? '').startsWith(${J(revision)})`;
    /**
     * The file at its head with a proposal waiting. Its card's preview opens the proposal itself (the card's button,
     * Compare), so the head is reached as a person reaches it: Edit Rev 3 in the proposal's strip.
     */
    const waiting = async () => {
      await openPanel(more.edges.proposed, edgeThread, ".dlc-crop");
      await app.until(`${inView("Proposed rev 4")} && !!document.querySelector('.dlv .dlv-proposal .dlv-head-btn')`, 15_000);
      await press(".dlv .dlv-proposal .dlv-head-btn");
      await app.until(`${inView("Rev 3")} && !!document.querySelector('.dlv > .dlv-bar button.dlv-proposal-pill') && !!document.querySelector('.dlv > .dlv-bar .dlv-rev-btn')`, 15_000);
    };
    /**
     * The same bar at every width between the frames, on a file held Expanded and beside its thread: the surface alone is
     * given each width over the page (the page itself out of a tap's way), so its own container rules answer. Says every
     * width each finding is seen at.
     */
    const widths = async (open, from, to) => {
      await open();
      await app.run("(() => { const s = document.createElement('style'); s.id = 'w6-widths'; s.textContent = '*{pointer-events:none!important}.dlv,.dlv *{pointer-events:auto!important}'; document.head.append(s); })()");
      const found = new Map();
      for (let w = from; w <= to; w += w < 600 ? 10 : 20) {
        await app.run(`(() => { const d = document.querySelector('.dlv > .dlv-bar').closest('.dlv'); d.style.cssText = 'position:fixed;inset:0 auto 0 0;z-index:9999;width:${w}px;max-width:none'; })()`);
        await sleep(120);
        for (const f of (await app.run(BAR)) ?? []) (found.get(f) ?? found.set(f, []).get(f)).push(w);
      }
      await app.run("(document.querySelector('.dlv > .dlv-bar').closest('.dlv').style.cssText = '', document.getElementById('w6-widths').remove())");
      console.log(`bar from ${from} to ${to}px: ${found.size ? "" : "nothing found"}`);
      if (found.size) throw new Error([...found].map(([f, at]) => `${f} (at ${at.join(", ")}px)`).join("; "));
    };
    const expandedAtHead = async () => {
      await openExpanded(more.edges.proposed);
      if (await app.run(inView("Proposed rev 4"))) await press(".dlv .dlv-proposal .dlv-head-btn");
      await app.until(`${inView("Rev 3")} && !!document.querySelector('.dlv > .dlv-bar button.dlv-proposal-pill')`, 15_000);
    };
    /** The proposal waiting, opened from its pill: the revision in view is `Proposed rev 4`. */
    const proposal = async () => {
      await press(".dlv > .dlv-bar button.dlv-proposal-pill");
      await app.until(inView("Proposed rev 4"), 15_000);
    };
    /** A paid simulator running with the sidebar away: SessionChromePill puts its pill in the file's bar (the demo's own fixture). */
    const session = async () => {
      await app.run(`__pill.sessions.fixture("ios", ${J({ thread: docs.thread, other: money.thread, frames: 2 })}).then(() => true)`);
      const off = "(document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false)";
      for (const mod of ["ctrlKey", "metaKey"]) if (!(await app.run(off))) (await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ${mod}: true })), true)`), await sleep(400));
      await app.until(`${off} && !!document.querySelector('.dlv > .dlv-bar > .scp-at > .scp')`, 10_000);
      // The file's name keeps the panel's edge, the session after it: never the session first and the name pushed along.
      const [from, name, bar] = await app.run("(() => { const t = document.querySelector('.dlv > .dlv-bar .dlv-title'), b = t.closest('.dlv').getBoundingClientRect(), r = t.getBoundingClientRect(); return [r.left - b.left, r.width, b.width].map(Math.round); })()");
      console.log(`live session in a ${bar}px bar: the name starts at ${from}px and has ${name}px`);
      if (from !== 16) throw new Error(`the live session moved the name to ${from}px`);
    };
    const SHOTS = [
      ["inbox-docusign", () => openAsk(asks.docusign)],
      ["inbox-stripe-refund", () => openAsk(asks.refund)],
      ["inbox-stripe-invoice", () => openAsk(asks.invoice)],
      ["inbox-xero-invoice", () => openAsk(asks.xeroInvoice)],
      ["inbox-xero-journal", () => openAsk(asks.xeroJournal)],
      ["inbox-bigcapital-balanced", () => openAsk(asks.bcBalanced)],
      ["inbox-bigcapital-unbalanced", () => openAsk(asks.bcUnbalanced)],
      ["card-docusign", () => openCard(asks.docusign)],
      ["card-bigcapital-unbalanced", () => openCard(asks.bcUnbalanced)],
      ["thread-cards", () => showCard(docs.sent, docs.thread)],
      ["panel-sent", () => openPanel(docs.sent)],
      ["panel-sent-pop", async () => (await openPanel(docs.sent), await popOpen())],
      ["expanded-signed", () => openExpanded(docs.signed)],
      ["expanded-signed-pop", async () => (await openExpanded(docs.signed), await popOpen())],
      ["expanded-sent-pop", async () => (await openExpanded(docs.sent), await popOpen())],
      ["find-signed", async () => (await openExpanded(docs.signed), await findOpen("Northfield")), ["phone", "phone-s", "phone-xs"]],
      ["find-sent", async () => (await openExpanded(docs.sent), await findOpen("Annual")), ["phone", "phone-s", "phone-xs"]],
      ["find-unsigned", async () => (await openExpanded(docs.plain, '.dlv > .dlv-bar [aria-label="More"]'), await findOpen("planning")), ["phone", "phone-s", "phone-xs"]],
      ["assets-drawer", async () => {
        await go({ project, screen: { kind: "thread", id: docs.thread } });
        await app.until(`!!document.querySelector('.te-ab')`, 20_000);
        await app.run(`document.querySelector('.te-ab').click()`);
        await app.until(`[...document.querySelectorAll('.te-in .te-tk')].some((t) => t.textContent.trim() === 'Sent')`, 20_000);
      }],
      ...(more
        ? [
            ["edge-cards", () => showCard(more.edges.declined, edgeThread)],
            ["edge-cards-long", () => showCard(more.edges.delivered, edgeThread)],
            ["edge-delivered-pop", async () => (await openPanel(more.edges.delivered, edgeThread), await popOpen())],
            ["edge-declined", () => openPanel(more.edges.declined, edgeThread)],
            // Its own parts too: Version history, opened, stands in the bar's left slot as the signature's popover does.
            ["edge-history", async () => {
              await openPanel(more.edges.declined, edgeThread);
              await press(".dlv .dlv-rev-btn");
              await app.until("!!document.querySelector('.dlv-rev-menu .dlv-rev-row')", 10_000);
            }],
            ["edge-declined-pop", async () => (await openPanel(more.edges.declined, edgeThread), await popOpen())],
            ["edge-voided-pop", async () => (await openPanel(more.edges.voided, edgeThread), await popOpen())],
            ["edge-arabic", () => openPanel(more.edges.arabic, edgeThread)],
            ["edge-arabic-rtl", async () => (await openPanel(more.edges.arabic, edgeThread), await rightToLeft())],
            ["edge-latin-rtl", async () => (await openPanel(more.edges.declined, edgeThread), await rightToLeft())],
            ["edge-full-declined", async () => (await openPanel(more.edges.declined, edgeThread), await fullBar())],
            ["edge-full-delivered", async () => (await openPanel(more.edges.delivered, edgeThread), await fullBar())],
            ["edge-full-rtl", async () => (await openPanel(more.edges.delivered, edgeThread), await rightToLeft(), await fullBar())],
            ["edge-older", async () => (await openPanel(more.edges.declined, edgeThread), await older(1))],
            ["edge-older-full", async () => (await openPanel(more.edges.declined, edgeThread), await older(1), await fullBar({ failed: false }))],
            ["edge-proposal", waiting],
            ["edge-find-proposal", async () => (await waiting(), await findOpen("Term")), ["phone", "phone-s", "phone-xs"]],
            ["edge-proposal-full", async () => (await waiting(), await fullBar())],
            ["edge-undo-proposal", async () => (await waiting(), await fullBar({ failed: false }))],
            ["edge-proposal-older", async () => (await waiting(), await older(1))],
            ["edge-proposed", async () => (await waiting(), await proposal())],
            ["edge-compare", () => openPanel(more.edges.proposed, edgeThread)],
            ["edge-wide-older", async () => (await openExpanded(more.edges.declined), await older(1)), ["desk", "tablet", "phone-l", "tablet-xl"]],
            ["edge-wide-proposal", expandedAtHead, ["desk", "tablet", "phone-l", "tablet-xl"]],
            // Every width in turn, as a panel or a window is dragged: 1366 and 1440 wide hosts have the room for them; and
            // every phone's, upright to on its side.
            ...[
              ["plain", () => openExpanded(more.edges.delivered), () => openPanel(more.edges.delivered, edgeThread)],
              ["older", async () => (await openExpanded(more.edges.declined), await older(1)), async () => (await openPanel(more.edges.declined, edgeThread), await older(1))],
              ["proposal", expandedAtHead, waiting],
              ["proposal-older", async () => (await expandedAtHead(), await older(1)), async () => (await waiting(), await older(1))],
              ["proposal-full", async () => (await expandedAtHead(), await fullBar()), async () => (await waiting(), await fullBar())],
            ].map(([n, wide, beside]) => [`edge-widths-${n}`, async (f) => (f.name === "phone-l" ? await widths(beside, 320, 840) : (await widths(wide, 520, 1120), await widths(beside, 360, 760))), ["desk", "tablet-xl", "phone-l"]]),
            ["edge-undo-delivered", async () => (await openPanel(more.edges.delivered, edgeThread), await fullBar({ failed: false }))],
            ["edge-undo-declined", async () => (await openPanel(more.edges.declined, edgeThread), await fullBar({ failed: false }))],
            // Last of the bar's: it leaves the sidebar away, put back after it.
            ["edge-session", async () => (await openPanel(docs.sent), await session()), ["desk", "tablet-xl"]],
            ["edge-drawer", async () => {
              await go({ project, screen: { kind: "thread", id: edgeThread } });
              await app.until(`!!document.querySelector('.te-ab')`, 20_000);
              await app.run(`document.querySelector('.te-ab').click()`);
              await app.until(`[...document.querySelectorAll('.te-in .te-tk')].some((t) => t.textContent.trim() === 'Declined')`, 20_000);
            }],
          ]
        : []),
    ].filter(([n]) => !ONLY.length || ONLY.includes(n));
    // Checks on what each shot must show, beyond the common measure.
    // Find open under a signed file's two lines: Back, then the name, then the actions on the first; the signature's line;
    // then Find's row, whole, edge to edge, over none of them, its field and its close in sight. The field's face is a 32px
    // pill in its 44px target, starting on Back's edge. A file with no signature has the one line over it.
    const find = (signed) => `(() => {
      const out = [], bar = document.querySelector('.dlv > .dlv-bar'), at = (q) => bar.querySelector(q)?.getBoundingClientRect();
      const b = bar.getBoundingClientRect(), row = at('.dlv-find-row'), back = at('.dlv-back'), name = at('.dlv-title'), more = at('[aria-label="More"]'), sig = at('.dlv-sig-face'), field = at('.dlv-find-input');
      if (!row || !back || !name || !more || !field || !sig === ${signed}) return ['find: a part of the bar is not drawn'];
      const mid = (r) => (r.top + r.bottom) / 2;
      if (Math.abs(mid(back) - mid(name)) > 12 || Math.abs(mid(name) - mid(more)) > 12) out.push('find: Back, the name and More are not one line');
      if (!(back.right <= name.left + 1 && name.right <= more.left + 1)) out.push('find: Back, the name and More are not in order');
      if (sig && sig.top < name.top + 12) out.push('find: the signature is not under the name');
      const over = sig ?? name;
      if (row.top < over.bottom - 1) out.push('find: its row is ' + Math.round(over.bottom - row.top) + 'px over ' + (sig ? 'the signature' : 'the name'));
      if (Math.abs(row.left - b.left) > 1 || Math.abs(row.right - b.right) > 1) out.push('find: its row is not edge to edge');
      if (row.bottom > b.bottom + 1) out.push('find: its row runs past the bar');
      if (field.width < 80) out.push('find: the field has ' + Math.round(field.width) + 'px');
      const css = getComputedStyle(bar.querySelector('.dlv-find-input')), face = field.height - parseFloat(css.borderTopWidth) - parseFloat(css.borderBottomWidth);
      if (Math.abs(field.height - 44) > 0.5 || Math.abs(face - 32) > 0.5 || css.backgroundClip !== 'padding-box') out.push('find: the field is ' + field.height + 'px with a face of ' + face + 'px (' + css.backgroundClip + ')');
      const below = bar.nextElementSibling?.getBoundingClientRect();
      if (below && below.height && below.top < b.bottom - 1) out.push('find: the file is under the bar');
      return out;
    })()`;
    const EXPECT = {
      "find-signed": find(true),
      "find-sent": find(true),
      "find-unsigned": find(false),
      "edge-find-proposal": find(true),
      "inbox-bigcapital-unbalanced": `(() => { const b = document.querySelector('.nip-pf .nip-acts .u-btn.pri'); return b && b.disabled && /Out of balance/.test(document.querySelector('.nip-pf .nip-bal')?.textContent || '') ? [] : ['an out-of-balance journal is approvable or says no fault']; })()`,
      "inbox-bigcapital-balanced": `(() => { const b = document.querySelector('.nip-pf .nip-acts .u-btn.pri'); return b && !b.disabled && /Balanced/.test(document.querySelector('.nip-pf .nip-bal')?.textContent || '') ? [] : ['a balanced journal is not approvable']; })()`,
      "thread-cards": `${tokenSeen(docs.sent)} ? [] : ["the card's signature token is not in view"]`,
      ...(more ? { "edge-cards": `${tokenSeen(more.edges.declined)} ? [] : ["the card's signature token is not in view"]`, "edge-cards-long": `${tokenSeen(more.edges.delivered)} ? [] : ["the card's signature token is not in view"]` } : {}),
      "panel-sent": `(() => { const t = document.querySelector('.dlv .dlv-sig-btn')?.textContent || ''; return /Sent/.test(t) && /1\\/2/.test(t) ? [] : ['the pill does not say Sent 1/2: ' + t]; })()`,
      "expanded-signed": `(() => { const t = document.querySelector('.dlv .dlv-sig-btn')?.textContent || ''; return /Signed/.test(t) ? [] : ['the pill does not say Signed: ' + t]; })()`,
      "panel-sent-pop": `(() => { const p = document.querySelector('.dlv-sig-pop'); const ok = p && /DocuSign/.test(p.textContent) && p.querySelectorAll('.dlv-sig-row').length === 2 && /Refresh/.test(p.textContent) && /View approval/.test(p.textContent); return ok ? [] : ['the popover misses its provider, signers, Refresh or View approval']; })()`,
    };

    for (const f of frames) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const mode of MODES) {
        for (const [name, prep, where] of SHOTS) {
          if (where && !where.includes(f.name)) continue;
          // Each shot from a fresh page in its mode: no popover, drawer or panel left from the shot before.
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
          (app.said ?? []).splice(0);
          let errors = [];
          try {
            await prep(f);
          } catch (e) {
            errors.push(`prep: ${e instanceof Error ? e.message : String(e)}`);
          }
          await app.run("document.fonts.ready.then(() => true)");
          await sleep(450);
          const found = (await app.run(AUDIT)) ?? ["not measured"];
          found.push(...((await app.run(BAR)) ?? ["bar not measured"]));
          if (EXPECT[name] && !errors.length) found.push(...((await app.run(EXPECT[name])) ?? []));
          const said = (app.said ?? []).splice(0).filter((x) => x?.level === "error").map((x) => String(x.text).slice(0, 300));
          errors = [...errors, ...said.filter((e) => !/favicon|ResizeObserver/.test(e))];
          const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode}-${f.name}-${name}.png`);
          const shot = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
          writeFileSync(file, Buffer.from(shot.data, "base64"));
          audit.push({ file, frame: f.name, mode, shot: name, findings: found, errors });
          if (name === "edge-session") await app.run("(__pill.sessions.clear(), Object.keys(localStorage).filter((k) => /^pill\\.sidebar/.test(k)).forEach((k) => localStorage.removeItem(k)), true)");
          console.log(`shot: ${file}${found.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
        }
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`ni-w6-preflight-shots: ${count} shots in ${OUT}; ${bad.length} with findings or errors`);
process.exit(bad.length ? 1 : 0);
