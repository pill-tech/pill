#!/usr/bin/env node
// NI-W5's contact sheet (Email & Calendar editable outward draft card; UI Quality Gate, layers 2 and 3), drawn by the
// real app against a real hub (`openApp`: demo/run.mjs, the release hub and its stand-in node; never a mockup). The
// drafts are raised the way an agent raises them (`ask.raise` from a project's thread), edited and answered the way the
// member does (`ask.edit`, `ask.answer`, or in the page itself), and marked sent the way the hub marks one it sent
// (`hub.answer_used`), then settled as it settles one (`outward.record`). Each is asked on its own, shown, and taken
// back, so the page reads as it does with one draft waiting. On both of its surfaces: Inbox's own ask page (`inbox`:
// AskView) and the ask's card in its thread (`thread`: AskCard).
//
//   email     a pending email from Fastmail with a Deliverable and an uploaded file
//   invite    a pending Apple Calendar invite with its schedule (event_meta) and an Optional attendee
//   dirty     the email edited in the page: an attachment taken off, the subject changed, Reset edits shown
//   people    the email with its To line opened: a person a line, each with Remove, and the field that adds one
//   writing   the email with the caret in its message
//   fault     the email with a name typed where an address goes: said, and Send held back
//   words     the email with Answer in words opened under it
//   sent      an email the member edited and approved, the hub's yes used: Sent, Edited, Logged
//   not-sent  an invite the member declined: Not sent
//   long      an email whose subject, recipient and file name take more than one line
//   files     an email with three files: two to a row, the odd one the whole of the next
//   letter    a long email, read to its end without a scroller of its own
//   sending   an email approved, the hub's yes used, no answer yet: Sending
//   failed    an email approved that did not go: Not sent, its icon in the fault's colour
//   unsure    an email approved, the server never answering: Not confirmed, its icon the same
//
// Every state is measured at every frame and mode: Desktop 1440x900 (mouse), Tablet 834x1194 and 1194x834 (finger),
// Phone 390x844 and 844x390 (finger), in Dark (ink) and Light (paper). The PNGs kept are `KEEP`'s. The DOM audit, per
// frame (`AUDIT`): no sideways scroll, the card 8px or more from the viewport's sides; one edge for every title, message,
// label, file and button in the card, one more for the envelope's values, an invite's title and an email's file names, and
// one far edge for its marks and every row of files; on the ask's page, the card on the edge its Why stands on; no scroller
// inside the card; nothing cut short; every control 44px under a finger and on the 999px pill; no hairline, ring or
// shadow in it; no raw id, mid-dot, status dot, table or orange; figures tabular; and nothing said in error on the page.
// Findings go to `audit.json` beside the shots; any is a failure.
//
//   CHROME=/path/to/chrome node test/ni-w5-outward-draft-shots.mjs [--out test/out/ni-w5-shots]
//     [--frames desk,tablet,tablet-l,phone,phone-l] [--modes ink,paper] [--on inbox,thread] [--only email,dirty] [--all]
//
// `--all` keeps a PNG of every state at every frame and mode (named by them, unnumbered): for reading a change closely.
//
// Needs the release hub and the stand-in node (`npm -C ../sync run stand-in`), as every test that opens the app does.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HOVER_FLAGS, openApp } from "./browser.mjs";
import { HUB, J, askOf, madeId, rows, sleep } from "./asks-interactive-world.mjs";
import { cmd, registerKept, uploadKept } from "./deliverables-seed.mjs";

// The demo's hub is a Stable one, which sends no draft itself and so has the card from before: told to by name.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "outward_email_cal_drafts", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(flag("out", resolve(APP, "test/out/ni-w5-shots")));
const ONLY_FRAMES = flag("frames", "desk,tablet,tablet-l,phone,phone-l").split(",");
const MODES = ["ink", "paper"].filter((m) => flag("modes", "ink,paper").split(",").includes(m));
const ONLY = flag("only", "").split(",").filter(Boolean);
const ALL = argv.includes("--all");
mkdirSync(OUT, { recursive: true });

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "tablet-l", width: 1194, height: 834, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "phone-l", width: 844, height: 390, finger: true },
];
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const STATES = ["email", "invite", "dirty", "people", "writing", "fault", "words", "sent", "not-sent", "long", "files", "letter", "sending", "failed", "unsure"];
/** Its surfaces, and the states each is measured in: the thread's card holds the same part, so its own fit is what is read. */
const ON = { inbox: STATES, thread: ["email", "invite", "dirty", "long"] };
const SURFACES = Object.keys(ON).filter((x) => flag("on", "inbox,thread").split(",").includes(x));
/** The words each settled state's outcome says, in order. */
const SETTLED = { sent: ["Sent", "Edited", "Logged"], "not-sent": ["Not sent"], sending: ["Sending"], failed: ["Not sent"], unsure: ["Not confirmed"] };
/** Open and the member's: what is typed in is measured too. */
const LIVE = new Set(["email", "invite", "dirty", "people", "writing", "fault", "words", "long", "files", "letter"]);
/** The PNGs kept: `frame-mode`, then each surface's states there. */
const KEEP = {
  "desk-ink": { inbox: ["email", "invite", "dirty", "writing", "files", "letter"], thread: ["email"] },
  "desk-paper": { inbox: ["email", "invite", "long", "people", "sent"], thread: ["invite"] },
  "tablet-ink": { inbox: ["invite", "failed"], thread: ["invite"] },
  "tablet-paper": { inbox: ["email", "fault"], thread: ["email"] },
  "tablet-l-ink": { inbox: ["email"] },
  "tablet-l-paper": { inbox: ["invite"] },
  "phone-ink": { inbox: ["email", "invite", "long", "sent"], thread: ["email"] },
  "phone-paper": { inbox: ["email", "invite", "dirty", "people", "unsure"], thread: ["invite"] },
  "phone-l-ink": { inbox: ["email"] },
  "phone-l-paper": { inbox: ["invite"] },
};

/** A command as the hub's own seat (`PILL_HUB_DEMO_SEATS=1`): what the hub does once it sent a draft. */
const asHub = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
const ok = (what, out) => {
  const r = out?.result ?? out;
  if (r?.ok === false || out?.error || r?.rejected) throw new Error(`${what}: ${J(out).slice(0, 600)}`);
  return out;
};

const EMAIL = {
  kind: "outward_draft",
  channel: "email",
  to: ["dana.kim@northfield.example", "ops@northfield.example"],
  cc: ["finance@northfield.example"],
  subject: "Q4 renewal: signed order form and usage summary",
  body: "Hi Dana,\n\nAttached is the signed order form for the Q4 renewal, plus the usage summary you asked for on Tuesday.\n\nThe new term starts 1 January. If anything in the form looks off, reply here and I will send a corrected copy before Friday.\n\nThanks,\nSam",
  from_label: "Sam Rivera <sam@atlas.example>",
  integration_id: "fastmail",
};
const INVITE = {
  kind: "outward_draft",
  channel: "calendar_invite",
  to: ["dana.kim@northfield.example", "lee.wong@northfield.example"],
  cc: ["finance@northfield.example"],
  subject: "Q4 renewal review",
  body: "Thirty minutes to walk through the signed order form and the January rollout plan.\n\nAgenda and the usage summary are attached to the follow-up email.",
  from_label: "Sam Rivera <sam@atlas.example>",
  integration_id: "apple-calendar",
  event_meta: [
    { label: "Starts", value: "Fri 8 Jan 2027, 10:00" },
    { label: "Ends", value: "Fri 8 Jan 2027, 10:30" },
    { label: "Time zone", value: "Europe/Tallinn (UTC+02:00)" },
    { label: "Location", value: "Video call" },
  ],
};

const LONG_SUBJECT = "Q4 vendor renewal for Northfield and its three regional offices: signed order form, usage summary, revised payment terms and next steps";
const LONG_FILE = "Northfield usage summary for November with seats, threads and hours for each of the three regional offices.csv";
const LONG_NAME = '"Kim, Dana (Northfield Vendor Management and Procurement Operations)" <dana.kim.vendor-management@procurement.northfield.example>';

const LETTER = [
  "Hi Dana,",
  "Attached is the signed order form for the Q4 renewal, plus the usage summary you asked for on Tuesday. Below is everything we agreed on the call, so your team has it in one place.",
  "Seats. The new term covers 140 seats across the three regional offices, up from 112. Seats can be moved between offices at any time, and any added after March are charged for the months that are left.",
  "Term. Twelve months from 1 January 2027. Either side can end it with sixty days' notice, and it renews on the same terms unless one of us writes before 1 November.",
  "Payment. One invoice on 4 January with thirty days to pay. Your finance team asked for the purchase order number on it: please send it to me by the 18th and I will add it before it goes out.",
  "Rollout. The Hamburg office starts first, in the week of 11 January, then Lyon and Porto two weeks later. Lee will run a forty minute session for each office, and we will keep a shared list of open questions between them.",
  "Support. You keep the same contacts. The response time for anything that stops an office from working moves from four hours to one, at no change in price.",
  "If anything in the form looks off, reply here and I will send a corrected copy before Friday. Once it reads right to you, the countersigned page is all we need to start.",
  "Thanks,\nSam",
].join("\n\n");

/** A one-page PDF that says `lines`, whole and readable: a thread draws the file it was given. */
function pdf(lines) {
  const words = `BT /F1 20 Tf 72 740 Td (${lines[0]}) Tj /F1 12 Tf ${lines.slice(1).map((l) => `0 -28 Td (${l}) Tj`).join(" ")} ET`;
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    `<< /Length ${words.length} >>\nstream\n${words}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  ];
  // As heavy as a scanned form is: a comment, which no reader draws.
  let out = `%PDF-1.4\n%${" ".repeat(247_000)}\n`;
  const at = objects.map((o, i) => {
    const here = out.length;
    out += `${i + 1} 0 obj\n${o}\nendobj\n`;
    return here;
  });
  const table = out.length;
  out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${table}\n%%EOF\n`;
  return Buffer.from(out, "latin1");
}
/** The signed form and a usage export: what the drafts carry, kept by the hub as the agent would keep them. */
const FORM = pdf(["Order form", "Northfield, Q4 renewal", "140 seats, 12 months from 1 January 2027", "One invoice on 4 January, 30 days to pay", "Signed: Sam Rivera"]);
const CSV = Buffer.from("month,seats,threads,hours\n" + Array.from({ length: 300 }, (_, i) => `2026-11-${String((i % 30) + 1).padStart(2, "0")},${40 + (i % 7)},${120 + i},${(i * 1.7).toFixed(1)}`).join("\n"), "utf8");

const CTX = "Dana asked for the signed form and the usage numbers before Friday. What you send is exactly what Northfield receives.";
/** Each state's ask: its title, why it is asked, and what it changes of the draft it starts from. */
const ASKED = {
  email: ["Reply to Dana about the renewal", CTX, EMAIL],
  invite: ["Invite Northfield to the renewal review", "A short review of the signed form with Northfield's team, the week after the holidays.", INVITE],
  dirty: ["Reply to Dana about the renewal", CTX, EMAIL],
  people: ["Reply to Dana about the renewal", CTX, EMAIL],
  writing: ["Reply to Dana about the renewal", CTX, EMAIL],
  fault: ["Reply to Dana about the renewal", CTX, EMAIL],
  words: ["Reply to Dana about the renewal", CTX, EMAIL],
  sent: ["Reply to Dana about the renewal", CTX, EMAIL],
  "not-sent": ["Invite finance to the rollout check-in", "A check-in with finance on the January invoice run.", { ...INVITE, subject: "January rollout check-in" }],
  long: ["Send Northfield's three offices the renewal terms", CTX, { ...EMAIL, subject: LONG_SUBJECT, to: [LONG_NAME, "ops@northfield.example"] }],
  files: ["Send Dana the renewal papers", CTX, EMAIL],
  letter: ["Send Dana the full renewal terms", CTX, { ...EMAIL, body: LETTER }],
  sending: ["Reply to Dana about the renewal", CTX, EMAIL],
  failed: ["Reply to Dana about the renewal", CTX, EMAIL],
  unsure: ["Reply to Dana about the renewal", CTX, EMAIL],
};

/**
 * What the drafts are asked from: a role that may draft what goes outside (a project's own thread is its Hive, which
 * drafts nothing outward), the project's lead, and the files they carry, kept by the hub as the agent keeps them.
 */
function world(hub, project) {
  const role = madeId(cmd(hub, "role.create", { scope: { kind: "project", project }, name: "Account manager", harness: "claude-code", drafts_outward: true }));
  if (!role) throw new Error("no role made");
  const lead = madeId(cmd(hub, "thread.create", { project, title: "Renewals", harness: "claude-code" }));
  if (!lead) throw new Error("no lead thread made");
  return { project, role, lead };
}

/** Raises one state's draft from a thread of its own, and settles it where the state says, as the member and the hub do. */
function raise(hub, { project, role, lead }, state) {
  const thread = madeId(cmd(hub, "thread.create", { project, title: "Northfield renewal", role, harness: "claude-code" }, lead));
  if (!thread) throw new Error("no thread made");
  const [title, context, draft] = ASKED[state];
  const spec = { ...draft };
  if (spec.channel === "email") {
    const deliverable = registerKept(hub, { project, thread, name: "Order form Q4 (signed).pdf", mime: "application/pdf", bytes: FORM });
    const csv = state === "long" ? LONG_FILE : "usage-summary-nov.csv";
    spec.attachments = [
      { name: "Order form Q4 (signed).pdf", deliverable, media_type: "application/pdf", size: FORM.length },
      { name: csv, attachment: uploadKept(hub, "usage-summary-nov.csv", "text/csv", CSV), media_type: "text/csv", size: CSV.length },
    ];
    if (state === "files") spec.attachments.push({ name: "rollout-plan.csv", attachment: uploadKept(hub, "rollout-plan.csv", "text/csv", CSV), media_type: "text/csv", size: CSV.length });
  }
  const out = cmd(hub, "ask.raise", { title, context, blocking: false, parts: [{ id: "p1", ...spec }] }, thread);
  const ask = askOf(out);
  if (!ask?.id) throw new Error(`${state} was not asked: ${J(out).slice(0, 800)}`);
  // Sent: edited by the member (its subject, the usage export taken off), approved, and the hub's yes used.
  if (state === "sent") cmd(hub, "ask.edit", { ask: ask.id, part: "p1", patch: { kind: "outward_draft", subject: "Q4 renewal: signed order form", remove_attachments: [1] } });
  // Approved, the yes used, and how it went as the hub settles it (`outward_email_cal::settle`): the card's outcome is
  // read from the action alone. None yet is Sending.
  const went = { sent: { status: "resolved" }, sending: null, failed: { status: "cancelled", summary: "Not sent: the server refused the message" }, unsure: { status: "cancelled", summary: "Not confirmed: the server gave no answer" } };
  if (state in went) {
    cmd(hub, "ask.answer", { ask: ask.id, part: "p1", value: { kind: "yes" }, through: "web" });
    ok("used", asHub(hub, "hub.answer_used", { ask: ask.id, part: "p1" }));
    const action = rows(hub, "ask").find((a) => a.id === ask.id)?.parts?.[0]?.spec?.outward_action_id;
    if (!action) throw new Error("the approved draft has no outward action");
    if (went[state]) cmd(hub, "outward.record", { id: action, ...went[state] });
  }
  if (state === "not-sent") cmd(hub, "ask.answer", { ask: ask.id, part: "p1", value: { kind: "no" }, through: "web" });
  return { ...ask, thread };
}

/** The draft as it is drawn on a surface: on the ask's own page, or inside its card in the thread. */
const CARD = { inbox: (ask) => `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"] .nip-od`)})`, thread: () => "document.querySelector('.th .ask .nip-od')" };

/** Measured in the page for one state: its findings, none when it is clean. */
const AUDIT = (card, live) => `(async () => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  const el = ${card};
  if (!el) return ["nothing drawn"];
  const box = el.querySelector(".od-card");
  if (!box) return ["no card"];
  const named = (c) => c.getAttribute("aria-label") || c.textContent.trim().slice(0, 60) || String(c.className);
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  const r = box.getBoundingClientRect();
  if (r.left < 8 || vw - r.right < 8) out.push("edge: " + Math.round(r.left) + "/" + Math.round(vw - r.right));
  for (const c of box.querySelectorAll("*")) {
    const cs = getComputedStyle(c), cr = c.getBoundingClientRect();
    if (cr.width && (cr.right > r.right + 1 || cr.left < r.left - 1) && cs.position !== "absolute") { out.push("past the card: " + named(c)); break; }
    if (c.clientHeight && /(auto|scroll)/.test(cs.overflowY + cs.overflowX) && (c.scrollHeight > c.clientHeight + 1 || c.scrollWidth > c.clientWidth + 1)) out.push("a scroller in the card: " + named(c));
  }
  // Words and attributes: no raw id, no mid-dot, no status dot, none of the retired words.
  const text = el.innerText || "";
  const raw = /\\b(oac|del|att|dlv|slse)_[0-9A-Za-z]{8,}/;
  if (raw.test(text)) out.push("a raw id drawn: " + text.match(raw)[0]);
  for (const c of [el, ...el.querySelectorAll("*")]) for (const a of c.attributes) if (raw.test(a.value)) { out.push("a raw id in " + a.name + ": " + a.value.match(raw)[0]); break; }
  if (/\\u00b7/.test(el.textContent || "")) out.push("a mid-dot");
  if (/\\bNodes?\\b|Needs you|Sidebar page/.test(text)) out.push("a retired word");
  if (el.querySelector("[class*=dot]:not(.u-ic):not(svg)")) out.push("a status dot");
  if (el.querySelector("table")) out.push("a table");
  const orange = (v) => {
    const m = /rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?/.exec(v);
    if (!m || (m[4] !== undefined && Number(m[4]) < 0.05)) return false;
    const [rr, g, b] = [m[1], m[2], m[3]].map((n) => Number(n) / 255);
    const mx = Math.max(rr, g, b), mn = Math.min(rr, g, b), d = mx - mn;
    if (d < 0.2 || mx !== rr) return false;
    const h = (60 * ((g - b) / d) + 360) % 360;
    return h >= 18 && h <= 48;
  };
  for (const c of [el, ...el.querySelectorAll("*")]) {
    const cs = getComputedStyle(c);
    if (orange(cs.backgroundColor) || orange(cs.color)) { out.push("orange: " + named(c)); break; }
  }
  for (const n of el.querySelectorAll(".num")) if (!/tabular-nums/.test(getComputedStyle(n).fontVariantNumeric)) out.push("figures not tabular: " + named(n));
  // One flat surface: no hairline, no ring, no shadow, and no margin that pulls a block out of line.
  for (const c of [box, ...box.querySelectorAll("*")]) {
    const s = getComputedStyle(c);
    for (const side of ["Top", "Right", "Bottom", "Left"]) if (s["border" + side + "Style"] !== "none" && parseFloat(s["border" + side + "Width"]) > 0) { out.push("a border: " + named(c)); break; }
    if (s.boxShadow && s.boxShadow !== "none") out.push("a shadow: " + named(c));
    if (parseFloat(s.marginLeft) < 0 || parseFloat(s.marginRight) < 0) out.push("a negative margin: " + named(c));
  }
  // One edge. Where the words of each block start (a control: where its own box does), against the card's.
  const x = (c) => { const b = c.getBoundingClientRect(), s = getComputedStyle(c); return Math.round((b.left - r.left + (c.matches("button, .u-chip, .od-file, .od-leaf") ? 0 : parseFloat(s.paddingLeft))) * 2) / 2; };
  // Whose words a line of the envelope is: in a narrow column From's name and address each stand on a line of their own.
  const said = (c) => (c.getClientRects().length ? c : (c.querySelector(".od-name") ?? c));
  const far = (c) => Math.round((r.right - c.getBoundingClientRect().right) * 2) / 2;
  const line = (what, found, at) => { const got = [...new Set(found.map(at))]; if (got.length > 1) out.push(what + " on " + got.length + " edges: " + found.map((c) => named(c).slice(0, 24) + " " + at(c)).join(", ")); return got[0]; };
  const tops = [...box.querySelectorAll(".od-k, .od-row, .od-title, .od-body, .od-leaf, .od-when, .od-files, .od-foot, .nip-why")].filter((c) => !c.closest(".od-event") || c.matches(".od-leaf"));
  const edge = line("the first edge", tops, x);
  const foot = [...box.querySelectorAll(".od-foot > *")];
  // Each line of the foot starts on the edge, but for what is pushed to its far end.
  const starts = foot.filter((c, i) => !i || c.getBoundingClientRect().top > foot[i - 1].getBoundingClientRect().bottom - 1);
  const firsts = [...starts, box.querySelector(".od-file"), box.querySelector(".od-when > div")].filter(Boolean);
  for (const c of firsts) if (c.getBoundingClientRect().left - r.left !== edge && x(c) !== edge) out.push("off the first edge: " + named(c) + " " + x(c) + " not " + edge);
  line("the envelope's values", [...box.querySelectorAll(".od-v, .od-one > .od-who, .od-add")], x);
  // The card's ways out: on its far edge beside the answers, on its near one under them.
  const answers = box.querySelector(".od-answers"), way = box.querySelector(".od-foot > :is(.ask-trail, .lk)");
  if (answers && way) {
    const a = answers.getBoundingClientRect(), b = way.getBoundingClientRect(), beside = b.top < a.bottom - 1;
    if ((beside ? Math.round(r.right - b.right) : Math.round(b.left - r.left)) !== Math.round(edge)) out.push("the ways out off the " + (beside ? "far" : "near") + " edge: " + Math.round(b.left - r.left) + "/" + Math.round(r.right - b.right));
  }
  // The integration's chip too, while it is on its sender's own line.
  const via = box.querySelector(".od-from > .u-chip");
  const sender = via && said(via.previousElementSibling);
  const beside = via && Math.abs(via.getBoundingClientRect().top - sender.getBoundingClientRect().top) < 8;
  if (via && !beside && sender.matches(".od-name")) out.push("the integration off its sender's first line");
  if (via && !beside && x(via) !== x(sender)) out.push("the integration under its sender, off their edge");
  const ends = [...box.querySelectorAll(".od-row .od-round"), ...(beside ? [via] : [])];
  if (ends.length && line("the envelope's far edge", ends, far) !== edge) out.push("the far edge " + far(ends[0]) + " is not the near one " + edge);
  // Read at one size, pending or sent (the 16px every field takes under a finger never makes a title smaller).
  const size = (sel) => { const c = box.querySelector(sel); return c ? getComputedStyle(c).fontSize : ""; };
  if (size(".od-title") !== "18px") out.push("the title at " + size(".od-title"));
  if (size(".od-body") !== (matchMedia("(pointer: coarse)").matches ? "16px" : "15px")) out.push("the message at " + size(".od-body"));
  // A row being changed says so by its tone, which is never the card's own.
  const open = box.querySelector(".od-row[data-open]");
  if (open && ["rgba(0, 0, 0, 0)", "transparent"].includes(getComputedStyle(open, "::before").backgroundColor)) out.push("an open row with no tone");
  // What parts one person from the next stays on their last line.
  for (const c of box.querySelectorAll(".od-v > .od-who")) {
    if (!c.textContent.endsWith(",")) continue;
    const last = document.createTreeWalker(c, NodeFilter.SHOW_TEXT); let n, comma = null, before = null;
    while ((n = last.nextNode())) for (let i = 0; i < n.data.length; i++) { const g = document.createRange(); g.setStart(n, i); g.setEnd(n, i + 1); const q = g.getClientRects()[0]; if (q?.width) { before = comma; comma = q; } }
    if (before && Math.abs(before.top - comma.top) > 4) out.push("a comma on a line of its own: " + named(c));
  }
  // Each label on the middle of its value's first line.
  for (const k of box.querySelectorAll(".od-k")) {
    const w = k.parentElement.querySelector(".od-who"), v = w && said(w);
    if (v && Math.abs(k.getBoundingClientRect().top - v.getClientRects()[0].top + parseFloat(getComputedStyle(k).paddingTop) - parseFloat(getComputedStyle(v).paddingTop)) > 1) out.push("a label off its line: " + named(k));
  }
  // An invite's title starts where the envelope's values do, and an email's file names do too.
  const values = box.querySelector(".od-v, .od-one > .od-who");
  const start = values && Math.round((values.getBoundingClientRect().left - r.left) * 2) / 2;
  const title = box.querySelector(".od-event .od-title");
  if (title && x(title) !== start) out.push("the invite's title off the values' edge: " + x(title) + " not " + start);
  const name = !title && box.querySelector(".od-file-n");
  if (name && x(name) !== start) out.push("a file's name off the values' edge: " + x(name) + " not " + start);
  // Every row of files reaches both edges.
  const tiles = [...box.querySelectorAll(".od-file")].map((c) => c.getBoundingClientRect());
  for (const top of new Set(tiles.map((t) => Math.round(t.top)))) {
    const row = tiles.filter((t) => Math.round(t.top) === top);
    const at = [Math.min(...row.map((t) => t.left)) - r.left, r.right - Math.max(...row.map((t) => t.right))].map((n) => Math.round(n * 2) / 2);
    if (at[0] !== edge || at[1] !== edge) out.push("a row of files short of an edge: " + at.join("/") + " not " + edge);
  }
  // On the ask's page: the card, its question and the Why over them on one edge.
  const page = el.closest(".akv");
  const over = page && [...page.querySelectorAll(".akl-r > dd, .akq:has(.nip-od) .akv-q")].map((c) => c.getBoundingClientRect().left);
  if (over && over.some((l) => Math.abs(l - r.left) > 0.5)) out.push("the card off its page's edge: " + over.map(Math.round).join(", ") + " and " + Math.round(r.left));
  // Two columns of when and where line up across their rows.
  const cells = [...box.querySelectorAll(".od-when > div")];
  if (new Set(cells.map((c) => Math.round(c.getBoundingClientRect().left))).size > 2) out.push("the schedule on more than two columns");
  // Nothing the member approves is cut short.
  for (const c of box.querySelectorAll(".od-who, .od-name, .od-addr, .od-title, .od-body, .od-when dd, .od-file-n, .od-add")) if (getComputedStyle(c).display !== "inline" && (c.scrollWidth > c.clientWidth + 1 || c.scrollHeight > c.clientHeight + 1)) out.push("cut short: " + (c.value ?? c.textContent).slice(0, 60));
  // Every control and chip on the pill; a file's tile on the panel's corner.
  for (const c of box.querySelectorAll("button:not(.od-file-o, .lk), .u-chip")) {
    if (!c.getClientRects().length) continue;
    if (getComputedStyle(c).borderTopLeftRadius !== "999px") out.push("radius not 999px: " + named(c) + " " + getComputedStyle(c).borderTopLeftRadius);
  }
  for (const c of box.querySelectorAll(".od-file")) if (getComputedStyle(c).borderTopLeftRadius !== "12px") out.push("a file's corner " + getComputedStyle(c).borderTopLeftRadius);
  // A finger: every target at least 44px, as layout-lint probes it (the area that takes the tap, a ::before included).
  // The field that adds a person is in a row that is all its own to press.
  if (matchMedia("(pointer: coarse)").matches) for (const c of box.querySelectorAll("button, textarea, a[href]")) {
    if (!c.getBoundingClientRect().width) continue;
    c.scrollIntoView({ block: "center", inline: "nearest" });
    const b = c.getBoundingClientRect();
    const need = 44, mx = b.left + b.width / 2, my = b.top + b.height / 2;
    const hits = (px, py) => { const h = document.elementFromPoint(px, py); return !!h && (h === c || c.contains(h)); };
    const okH = b.height + 0.5 >= need || (hits(mx, my - need / 2 + 1) && hits(mx, my + need / 2 - 1));
    const okW = b.width + 0.5 >= need || (hits(mx - need / 2 + 1, my) && hits(mx + need / 2 - 1, my));
    if (!okH || !okW) out.push("target under 44px: " + named(c) + " " + Math.round(b.width) + "x" + Math.round(b.height));
  }
  // No focus ring: each field and button focused (as the keyboard focuses it), its outline and shadow read.
  if (${live}) {
    const was = document.activeElement;
    for (const c of box.querySelectorAll("textarea, button")) {
      if (!c.getClientRects().length || c.disabled) continue;
      c.focus({ preventScroll: true });
      const s = getComputedStyle(c);
      if ((s.outlineStyle !== "none" && parseFloat(s.outlineWidth) > 0) || (s.boxShadow && s.boxShadow !== "none")) out.push("a focus ring on " + named(c) + ": " + s.outlineStyle + " " + s.outlineWidth + " " + s.boxShadow);
    }
    if (was instanceof HTMLElement && was !== document.body) was.focus({ preventScroll: true });
    else document.activeElement?.blur?.();
  }
  scrollTo(0, 0);
  return out;
})()`;

const audit = [];
let count = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger && ONLY_FRAMES.includes(f.name));
  if (!frames.length) continue;
  const first = frames[0];
  const app = await openApp({ width: first.width, height: first.height, chrome: finger ? FINGER : HOVER_FLAGS });
  await app.listen();
  const project = app.world.projects[0];
  await app.until("typeof __pill !== 'undefined'", 30_000);
  const at = world(app.hub, project);
  const where = (ask) => rows(app.hub, "ask").find((a) => a.id === ask.id)?.project ?? null;
  const go = (to) => app.run(`__pill.go(${J(to)})`);
  /** What the member types into a field of the card, as the browser says it. */
  const type = (card, sel, text) =>
    app.run(`(() => { const f = ${card}.querySelector(${J(sel)}); const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  for (const f of frames) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
    if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      for (const on of SURFACES) for (const state of ON[on].filter((s) => !ONLY.length || ONLY.includes(s))) {
        const errors = [];
        const ask = raise(app.hub, at, state);
        const card = CARD[on](ask);
        try {
          await go(on === "inbox" ? { project: where(ask), screen: { kind: "needs", ask: ask.id } } : { project, screen: { kind: "thread", id: ask.thread } });
          await app.until(`!!${card}`, 20_000);
          if (state === "dirty") {
            // As the member edits it: the uploaded file taken off, the subject changed.
            await app.until(`!!${card}.querySelector('button.od-x[aria-label="Remove usage-summary-nov.csv"]')`, 10_000);
            await app.run(`${card}.querySelector('button.od-x[aria-label="Remove usage-summary-nov.csv"]').click()`);
            await type(card, "textarea.od-title", "Q4 renewal: signed order form");
            await app.until(`${card}.hasAttribute('data-dirty') && [...${card}.querySelectorAll('.nip-acts button')].some((b) => b.textContent.trim() === 'Reset edits')`, 5_000);
          }
          if (state === "people") {
            // Its To line, pressed: open, the caret in the field that adds one; an address as it is typed is never cut.
            await app.run(`${card}.querySelector('.od-row[data-edit]').click()`);
            await app.until(`document.activeElement === ${card}.querySelector('.od-add')`, 5_000);
            await type(card, ".od-add", "renewals@procurement.example");
            const cut = await app.run(`(() => { const x = ${card}.querySelector('.od-add'); return x.scrollWidth - x.clientWidth; })()`);
            if (cut > 1) errors.push(`an address cut as it is typed, by ${cut}px`);
            await type(card, ".od-add", "");
          }
          if (state === "writing") await app.run(`(() => { const f = ${card}.querySelector('textarea.od-body'); f.focus({ preventScroll: true }); f.setSelectionRange(9, 9); return true; })()`);
          if (state === "fault") {
            await app.run(`${card}.querySelector('.od-row[data-edit]').click()`);
            await app.until(`!!${card}.querySelector('.od-add')`, 5_000);
            await type(card, ".od-add", "alice,");
            await app.run("document.activeElement.blur()");
            await app.until(`!${card}.querySelector('.od-row[data-open]') && ${card}.querySelector('.nip-why')?.textContent.trim() === 'Not an address: alice' && ${card}.querySelector('.od-answers .u-btn').disabled`, 5_000);
          }
          if (state === "words") {
            await app.run(`[...${card}.querySelectorAll('.nip-acts button')].find((b) => b.textContent.trim() === 'Answer in words').click()`);
            await app.until(`!!document.querySelector('.od-words form')`, 5_000);
            if (!(await app.run(`document.querySelector('.od-words form').contains(document.activeElement)`))) errors.push("the caret not in the field Answer in words opened");
            // One filled button on the page: the field's own Send, never the email's beside it.
            if (await app.run(`!!${card}.querySelector('.u-btn.pri')`)) errors.push("two filled Sends");
          }
          if (SETTLED[state]) await app.until(`JSON.stringify([...${card}.querySelectorAll('.nip-done .u-chip')].map((c) => c.textContent.trim())) === ${J(J(SETTLED[state]))}`, 10_000);
          if (state === "invite") await app.until(`${card}.querySelectorAll('.od-when > div').length === 4 && ${card}.querySelector('.od-leaf').textContent === 'Jan8' && /Send invite/.test(${card}.textContent)`, 10_000);
          if (state === "email") await app.until(`${card}.querySelectorAll('.od-file').length === 2 && /Fastmail/.test(${card}.textContent)`, 10_000);
        } catch (e) {
          errors.push(`prep: ${e instanceof Error ? e.message : String(e)}`);
        }
        await app.run("document.fonts.ready.then(() => true)");
        await sleep(300);
        const found = await app.run(AUDIT(card, LIVE.has(state)));
        // The card in view for its shot, by the pane that scrolls it (a thread's starts under its bar): whole, where it
        // fits; else its top, with what stands over it. A thread keeps to its end until it is scrolled by hand, so by a
        // wheel, as a hand does.
        const by = await app.run(`(() => {
          const c = ${card};
          let p = c?.parentElement;
          while (p && !(/(auto|scroll)/.test(getComputedStyle(p).overflowY) && p.scrollHeight > p.clientHeight)) p = p.parentElement;
          if (!p) return 0;
          const a = c.getBoundingClientRect(), b = p.getBoundingClientRect(), room = Math.min(b.bottom, innerHeight) - Math.max(b.top, 0);
          return a.top - Math.max(b.top, 0) - (a.height + 48 <= room ? (room - a.height) / 2 : ${on === "thread" ? 152 : 96});
        })()`);
        if (Math.abs(by) > 1) await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: Math.round(f.width * 0.7), y: Math.round(f.height / 2), deltaX: 0, deltaY: by, pointerType: "mouse" });
        await sleep(400);
        await sleep(250);
        const said = (app.said ?? []).splice(0).filter((x) => x?.level === "error").map((x) => String(x.text).slice(0, 300));
        errors.push(...said.filter((e) => !/favicon|ResizeObserver/.test(e)));
        let file = null;
        if (ALL || KEEP[`${f.name}-${mode}`]?.[on]?.includes(state)) {
          count++;
          const name = `${f.name}-${mode}-${on}-${state}`;
          file = join(OUT, `${ALL ? "" : `${String(count).padStart(2, "0")}-`}${name}.png`);
          const shoot = async (to) => writeFileSync(to, Buffer.from((await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false })).data, "base64"));
          await shoot(file);
          // Taller than the screen: its foot too.
          const more = await app.run(`(() => { const c = ${card}; if (!c || c.getBoundingClientRect().bottom <= innerHeight) return false; c.scrollIntoView({ block: "end" }); let p = c.parentElement; while (p && !(/(auto|scroll)/.test(getComputedStyle(p).overflowY) && p.scrollHeight > p.clientHeight)) p = p.parentElement; (p ?? document.scrollingElement).scrollBy(0, 24); return true; })()`);
          if (more) {
            await sleep(250);
            await shoot(file.replace(/\.png$/, "-foot.png"));
          }
        }
        audit.push({ frame: f.name, mode, on, state, file, findings: found ?? ["not measured"], errors });
        console.log(`${f.name} ${mode} ${on} ${state}${file ? " kept" : ""}${found?.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
        // Taken back, so the next one is asked alone.
        if (!SETTLED[state]) cmd(app.hub, "ask.withdraw", { ask: ask.id, note: "Shown" });
      }
    }
  }
  await app.close();
}
writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`ni-w5-outward-draft-shots: ${count} shots and ${audit.length} measured in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
