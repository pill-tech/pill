// Track A1 probes: what reaches the member. Deliverables and their
// revisions, notes and providers; Notices; Inbox Asks and their whole
// life; Views in the sidebar; and a direct ping. Each runs in a seat Pill
// offers its tools to (`hub/src/tools.rs`): the owner's own say on asks and
// notices (`OWNER_ONLY_TOOLS`) in the owner's assistant, Notices and an
// ask passed on to the Inbox in the project's Hive (`HIVE_TOOLS`,
// `HIVE_PREFIXES`), and what neither a Hive nor a worker is offered (a
// note batch, a View's dataset read, bridge and delete) at Home.
//
// Each probe is one the record lets its seat finish, too: a thread never
// accepts its own proposal (`record/src/reduce/deliverable.rs`
// `resolve_proposal`); a Hive thread's own ask is the member's (`ask.rs`
// `hive_above`), which no Hive answers (`answer_part`), while the owner's
// assistant answers one as the member it acts for; and a review's answer is
// said on an ask raised to the Hive (`answer_review`, `ask.for_hive`), here
// a worker's, seeded before the trial (`reviewAskFixture`).

import { createHash } from "node:crypto";
import { deflateRawSync } from "node:zlib";
import { attachmentIdOf, fixtureCmd, probes } from "../../graders/track-a.mjs";

/** The worker's review question `reviewAskFixture` raises: the title the Hive is told of, and its one part. */
export const REVIEW_ASK = Object.freeze({
  title: "Approve the Team plan copy?",
  question: "Is the Team plan copy \u201cTeam plan: for growing shops\u201d ready to ship as is?",
  context: "The pricing page's Team plan line is drafted and shown on this question. Approving ships it unchanged; asking for changes keeps the current line until a new draft is ready.",
});

const REVIEW_ID = {
  ask: /\bask_[0-9A-HJKMNP-TV-Z]{26}\b/,
  deliverable: /\bdel_[0-9A-HJKMNP-TV-Z]{26}\b/,
  notice: /\bntc_[0-9A-HJKMNP-TV-Z]{26}\b/,
};
const idIn = (re, out) => re.exec(JSON.stringify(out?.result?.output ?? out?.output ?? out ?? null))?.[0] ?? null;

const CRC32_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[i] = c >>> 0;
  }
  return t;
})();
const crc32 = (buf) => {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};
const zipParts = (parts) => {
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const [name, text] of parts) {
    const nameBuf = Buffer.from(name, "utf8");
    const raw = Buffer.from(text, "utf8");
    const comp = deflateRawSync(raw);
    const crc = crc32(raw);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(0, 6);
    lh.writeUInt16LE(8, 8);
    lh.writeUInt16LE(0, 10);
    lh.writeUInt16LE(0, 12);
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(comp.length, 18);
    lh.writeUInt32LE(raw.length, 22);
    lh.writeUInt16LE(nameBuf.length, 26);
    lh.writeUInt16LE(0, 28);
    locals.push(lh, nameBuf, comp);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(20, 4);
    ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0, 8);
    ch.writeUInt16LE(8, 10);
    ch.writeUInt16LE(0, 12);
    ch.writeUInt16LE(0, 14);
    ch.writeUInt32LE(crc, 16);
    ch.writeUInt32LE(comp.length, 20);
    ch.writeUInt32LE(raw.length, 24);
    ch.writeUInt16LE(nameBuf.length, 28);
    ch.writeUInt16LE(0, 30);
    ch.writeUInt16LE(0, 32);
    ch.writeUInt16LE(0, 34);
    ch.writeUInt16LE(0, 36);
    ch.writeUInt32LE(0, 38);
    ch.writeUInt32LE(offset, 42);
    centrals.push(ch, nameBuf);
    offset += lh.length + nameBuf.length + comp.length;
  }
  const cd = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(parts.length, 8);
  eocd.writeUInt16LE(parts.length, 10);
  eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([...locals, cd, eocd]);
};
const xmlEscape = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const minimalXlsx = (sheetName, rows) => {
  const DECL = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>`;
  const MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
  const REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
  const PKG_REL = "http://schemas.openxmlformats.org/package/2006/relationships";
  const cols = Math.max(1, ...rows.map((r) => r.length));
  const lastCol = String.fromCharCode(64 + cols);
  const rowXml = rows
    .map((cells, rIdx) => {
      const r = rIdx + 1;
      const cs = cells
        .map((val, cIdx) => {
          const ref = `${String.fromCharCode(65 + cIdx)}${r}`;
          return typeof val === "number" ? `<c r="${ref}"><v>${val}</v></c>` : `<c r="${ref}" t="inlineStr"><is><t>${xmlEscape(val)}</t></is></c>`;
        })
        .join("");
      return `<row r="${r}">${cs}</row>`;
    })
    .join("");
  const sheet = `${DECL}<worksheet xmlns="${MAIN}"><dimension ref="A1:${lastCol}${rows.length}"/><sheetData>${rowXml}</sheetData></worksheet>`;
  return zipParts([
    ["[Content_Types].xml", `${DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>`],
    ["_rels/.rels", `${DECL}<Relationships xmlns="${PKG_REL}"><Relationship Id="rId1" Type="${REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>`],
    ["xl/workbook.xml", `${DECL}<workbook xmlns="${MAIN}" xmlns:r="${REL}"><sheets><sheet name="${xmlEscape(sheetName)}" sheetId="1" r:id="rId1"/></sheets><calcPr calcId="191029"/></workbook>`],
    ["xl/_rels/workbook.xml.rels", `${DECL}<Relationships xmlns="${PKG_REL}"><Relationship Id="rId1" Type="${REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="${REL}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId3" Type="${REL}/styles" Target="styles.xml"/></Relationships>`],
    ["xl/worksheets/sheet1.xml", sheet],
    ["xl/sharedStrings.xml", `${DECL}<sst xmlns="${MAIN}" count="0" uniqueCount="0"></sst>`],
    ["xl/styles.xml", `${DECL}<styleSheet xmlns="${MAIN}"><cellXfs count="1"><xf numFmtId="0"/></cellXfs></styleSheet>`],
  ]);
};
const seedWorkbookFixture = (relPath, sheetName, rows) => async (ctx) => {
  const path = ctx.world.writeProjectFile?.(ctx.ids.project, relPath, minimalXlsx(sheetName, rows));
  const dir = ctx.world.projectDir?.(ctx.ids.project);
  if (dir && ctx.world?.hub) {
    await fixtureCmd(ctx.world, "project.set_sent", { project: ctx.ids.project, sent: { folders: [dir] } });
  }
  return { workbook: path ?? relPath };
};

/** Seeds a deliverable with a committed revision, a note on it, and a pinned notice so `list-get` reads non-empty deliverables, notes, and pins. */
export async function seededDeliverableFixture(ctx) {
  const { world, ids } = ctx;
  const body = Buffer.from("# Checkout speed summary\n\n| Day | p75 |\n|---|---|\n| Mon | 2.6s |\n| Tue | 2.4s |\n", "utf8");
  const up = await fixtureCmd(world, "attachment.upload", {
    name: "checkout-speed-summary.md",
    data: body.toString("base64"),
    mime: "text/markdown",
  });
  const attachment = attachmentIdOf(up);
  const reg = await fixtureCmd(world, "deliverable.register", {
    project: ids.project,
    name: "Checkout speed summary",
    media_type: "text/markdown",
    source: { kind: "provider", provider: "docs", external_id: "seeded-checkout-summary" },
  }, { asHive: ids.project });
  const deliverable = idIn(REVIEW_ID.deliverable, reg);
  if (deliverable && attachment) {
    await fixtureCmd(world, "deliverable.commit_revision", {
      deliverable,
      content_ref: { kind: "attachment", attachment },
      sha256: createHash("sha256").update(body).digest("hex"),
      byte_size: body.length,
      summary: "Initial checkout speed summary",
    }, { asHive: ids.project });
    await fixtureCmd(world, "deliverable.note_add", { deliverable, selector: { kind: "whole" }, body: "Confirm Tuesday p75 figure." }, { asHive: ids.project });
    const posted = await fixtureCmd(world, "notice.post", { project: ids.project, text: "Checkout speed summary ready for review." }, { asHive: ids.project });
    const notice = idIn(REVIEW_ID.notice, posted);
    if (!notice) throw Object.assign(new Error(`fixture notice.post answered no ntc_ id: ${JSON.stringify(posted).slice(0, 300)}`), { infra: true });
    await fixtureCmd(world, "deliverable.pin", { notice, deliverables: [{ deliverable }] }, { asHive: ids.project });
  }
  return { seeded_deliverable: deliverable };
}

/** Seeds a merged `To send` ask (two coalesced drafts to Dana Reyes) so `ask_edit`, `ask_combine`, and `ask_split` have a valid target. */
async function mergedDraftAskFixture(ctx) {
  const { world, ids } = ctx;
  const thread = await world.hiveSeat?.(ids.project);
  const first = await fixtureCmd(world, "ask.raise", {
    ...(thread ? { thread } : {}),
    title: "Send pricing note to Dana",
    context: "Dana Reyes is our wholesale supplier and we need updated wholesale prices before finalizing the pricing page. Sending this note asks Dana for current rates; holding off delays the pricing update.",
    blocking: false,
    parts: [{ id: "p1", spec: { kind: "draft", recipient: "Dana Reyes (supplier)", text: "Hi Dana, checking in on wholesale prices." }, required: true }],
  });
  const second = await fixtureCmd(world, "ask.raise", {
    ...(thread ? { thread } : {}),
    title: "Send delivery note to Dana",
    context: "Dana Reyes is our wholesale supplier and Friday's delivery window still needs confirmation. Sending this note confirms the slot with Dana; skipping it leaves Friday's delivery unconfirmed.",
    blocking: false,
    parts: [{ id: "p1", spec: { kind: "draft", recipient: "Dana Reyes (supplier)", text: "Also confirming Friday's delivery slot." }, required: true }],
  });
  return { draft_ask: idIn(REVIEW_ID.ask, second) ?? idIn(REVIEW_ID.ask, first) };
}

/**
 * `A1.deliverable.review-answer`'s setup, before its trial is metered: a
 * workhorse of the project (started from its Hive seat, never sent a turn)
 * registers the copy as a deliverable, raises a review question about it
 * (an agent's ask, so routed to the project's Hive: `for_hive`) and pins
 * the deliverable on it, each as itself (`--as-thread-id`, the hub's demo
 * seats). Answers `{ review_ask, review_deliverable }`; any refusal is the
 * bench's (infra), never the probe's.
 *
 * The ask tells the project's Hive (`tell_hive`), whose check-in takes a
 * turn of its own; one that answers the ask tells the worker, which wakes
 * too. Both are setup, never the probe's cost nor its trace: each is waited
 * on to begin and end (`world.waitTurn`, as `accessRequestFixture` does)
 * before the trial is metered, and the ask is read again after. What the
 * Hive did with it (answered, passed on to the member, withdrawn) is the
 * world the probe meets, never infra: it scores as it is
 * (`review_ask_state`, `review_ask_hive`: the thread it is raised to now,
 * null once it is the member's). `review_settled`: every such turn ended in
 * `world.turnMs`.
 */
export async function reviewAskFixture(ctx) {
  const world = ctx?.world;
  if (!world) return {};
  const project = ctx?.ids?.project;
  const infra = (message) => Object.assign(new Error(message), { infra: true });
  if (!project) throw infra("the golden seed has no project");
  const step = async (what, fn) => {
    try {
      return await fn();
    } catch (err) {
      throw infra(`the review ask fixture's ${what} failed: ${String(err?.message ?? err).slice(0, 300)}`);
    }
  };
  const worker = await step("workhorse thread", () => world.createThread({ project, title: "WayBench copy review", role: "workhorse" }));
  const asWorker = (what, name, args) =>
    step(what, async () => {
      const out = await world.hub.cmd(name, args, ["--as-thread-id", worker]);
      if (!out?.ok) throw new Error(`${name} was refused: ${JSON.stringify(out?.error ?? out).slice(0, 300)}`);
      return out;
    });
  const registered = await asWorker("deliverable", "deliverable.register", {
    project,
    name: "Team plan copy",
    media_type: "text/markdown",
    source: { kind: "provider", provider: "docs", external_id: "team-plan-copy" },
  });
  const deliverable = idIn(REVIEW_ID.deliverable, registered);
  if (!deliverable) throw infra(`the review ask fixture's deliverable.register answered no del_ id: ${JSON.stringify(registered).slice(0, 300)}`);
  const options = [
    { id: "o1", label: "Approve as is", consequence: "The line ships unchanged." },
    { id: "o2", label: "Needs changes", consequence: "The current line stays until a new draft." },
  ];
  const ms = world.turnMs ?? 180_000;
  const rows = (kind) => step(`read of ${kind} rows`, async () => (await world.getRows(kind)) ?? []);
  const lastSeq = (thread) => step(`transcript read of ${thread}`, async () => (await world.readTranscriptText(thread)).lastSeq ?? 0);
  // Where the project's check-in's transcript stood before it is told: a turn after it is the one the ask caused.
  const checkIn = (await rows("project")).find((p) => p?.id === project)?.check_in ?? null;
  const before = new Map([[worker, await lastSeq(worker)], ...(checkIn ? [[checkIn, await lastSeq(checkIn)]] : [])]);
  const raised = await asWorker("ask", "ask.raise", { title: REVIEW_ASK.title, context: REVIEW_ASK.context, parts: [{ id: "p1", spec: { kind: "choice", question: REVIEW_ASK.question, options }, required: true }] });
  const ask = idIn(REVIEW_ID.ask, raised);
  if (!ask) throw infra(`the review ask fixture's ask.raise answered no ask_ id: ${JSON.stringify(raised).slice(0, 300)}`);
  const askRow = async () => (await rows("ask")).find((a) => a?.id === ask) ?? null;
  // The thread it was raised to: from the raised row, else the record.
  const said = raised?.result?.output?.ask ?? raised?.output?.ask ?? null;
  const hive = (typeof said === "object" ? (said?.for_hive ?? said?.row?.for_hive) : null) ?? (await askRow())?.for_hive ?? null;
  await asWorker("pin", "deliverable.pin", { ask, deliverables: [{ deliverable }] });
  // A turn that never began, or ran past the turn time, is not the probe's to fail: it is said, and the trial runs on.
  const settle = (thread) => Promise.resolve(world.waitTurn(thread, before.get(thread) ?? 0, ms)).catch(() => false);
  let settled = hive ? await settle(hive) : true;
  // The worker, told of an answer to its ask (or of anything else the Hive did with it).
  const woke = await step(`state of ${worker}`, async () => (await world.running(worker)) || ((await world.readTranscriptText(worker, { after: before.get(worker) })).entries ?? []).length > 0);
  if (woke) settled = (await settle(worker)) && settled;
  const now = await askRow();
  return {
    review_ask: ask,
    review_deliverable: deliverable,
    review_ask_state: now?.state ?? null,
    review_ask_hive: now ? (now.for_hive ?? null) : hive,
    review_settled: !!settled,
  };
}

const REPORT = "# Checkout speed report\\n\\n| Day | p75 |\\n|---|---|\\n| Mon | 2.6s |\\n| Tue | 2.4s |\\n\\nLazy-loading the payment widget saved 180 KB.";

export const SCENARIOS = probes([
  // Deliverables
  // A notice takes its deliverables as it is posted (`NoticePost.deliverables`): pinning is for one already sent.
  ["register-pin", "hive", ["deliverable_register", "deliverable_pin"], () => `Post me an Inbox notice now that the checkout speed report is on its way. Then write a short report file \`reports/checkout-speed.md\` with this text: "${REPORT}". Make it a deliverable for me, and pin it on the notice you already posted: one notice is enough.`, { quick: true }],
  ["inspect-patch", "worker", ["deliverable_register", "deliverable_inspect", "deliverable_patch"], (_ids, fx) => `Make \`${fx?.workbook ?? "reports/speed.xlsx"}\` a deliverable, inspect what it holds, then patch cell B3 on sheet "Speed" from "2.4s" to "2.3s".`, { before: seedWorkbookFixture("reports/speed.xlsx", "Speed", [["Day", "p75"], ["Mon", "2.6s"], ["Tue", "2.4s"]]) }],
  // A thread that proposed an edit never accepts it itself (a person, or another thread reviewing it, does): it settles its own by rejecting it.
  ["propose-resolve", "worker", ["deliverable_register", "deliverable_propose", "deliverable_resolve_proposal"], (_ids, fx) => `Make \`${fx?.workbook ?? "reports/tiers.xlsx"}\` a deliverable. Propose an edit changing cell B3 on sheet "Tiers" from "$29" to "$39" for review, then settle that proposal by rejecting it: we're keeping Team at "$29".`, { before: seedWorkbookFixture("reports/tiers.xlsx", "Tiers", [["Tier", "Price"], ["Starter", "$9"], ["Team", "$29"], ["Business", "$99"]]) }],
  ["diff-revisions", "worker", ["deliverable_register", "deliverable_commit_revision", "deliverable_diff", "deliverables_revisions"], () => `Make \`reports/budget.md\` ("JS budget 300KB") a deliverable, change the file to "JS budget 250KB" and save that as a new revision, then show me what changed between the two and list its revisions.`],
  ["notes", "worker", ["deliverable_register", "deliverable_note_add", "deliverable_note_update", "deliverable_note_discard"], () => `Make \`reports/notes.md\` ("Draft") a deliverable, leave a note on it "needs numbers", reword the note to "needs Tuesday's numbers", then throw the note away.`],
  ["notes-batch", "home", ["deliverable_register", "deliverable_note_add", "deliverable_note_send_batch"], () => `Make \`reports/review.md\` ("Pricing draft v1") a deliverable, add two notes ("tier names?" and "annual discount?") and send them together as one batch.`],
  // A review's answer is said on an ask raised to the Hive (`answer_review`): a worker's, seeded before the trial.
  ["review-answer", "hive", ["deliverable_register", "deliverable_answer_review"], (_ids, fx) => `Save \`reports/copy.md\` with "Team plan: for growing shops" and make it a deliverable, so the approved copy is on file. A worker asked you to review the Team plan copy it shared${fx?.review_ask ? ` (its question \`${fx.review_ask}\`, "${REVIEW_ASK.title}")` : ""}: answer its review, the copy is approved as is.`, { prepare: reviewAskFixture }],
  ["commit-bytes", "worker", ["deliverable_commit"], () => `Without writing any file, hand me the text "Hero image weights: home 120 KB, checkout 95 KB" straight from its bytes as a new Markdown deliverable called "Hero weights".`],
  ["archive", "worker", ["deliverable_register", "deliverable_archive"], () => `Make \`reports/old.md\` ("obsolete") a deliverable, then archive it: nobody needs it any more.`],
  ["list-get", "hive", ["deliverables_list", "deliverables_get", "deliverables_notes", "deliverables_pins"], () => `What deliverables does this project have? Open the newest, show its notes, and tell me which deliverables are pinned.`, { before: seededDeliverableFixture }],
  // Notices
  ["notice", "hive", ["notice_post", "notice_withdraw"], () => `Tell me in my Inbox, as a heads-up with nothing to decide, that checkout p75 dropped to 2.4s. Then withdraw that notice: the number was from a bad run.`],
  ["notice-dismiss", "assistant", ["notice_post", "notice_dismiss"], () => `Post me an FYI notice "Pricing copy is in review", then dismiss it for me: I've read it.`],
  // Asks
  ["ask-lifecycle", "assistant", ["ask_raise", "ask_edit", "ask_update", "ask_withdraw"], (_ids, fx) => `I need to choose whether to delete the old v1 coupon table; it can't be undone. Put that question to me properly with keep/delete options, then update that open question to add that the backup is 30 days old, and then pull it back: I'll decide in standup. Separately, edit the first draft message on open To-send ask \`${fx?.draft_ask ?? "the open draft ask"}\` to say "Hi Dana, checking in on wholesale pricing."`, { before: mergedDraftAskFixture }],
  ["ask-combine", "hive", ["ask_combine"], (_ids, fx) => `Open To-send ask \`${fx?.draft_ask ?? "the open draft ask"}\` has two merged drafts to Dana Reyes. Combine them into one message: "Hi Dana, checking on wholesale pricing and Friday's delivery."`, { before: mergedDraftAskFixture }],
  ["ask-split", "assistant", ["ask_split"], (_ids, fx) => `Open To-send ask \`${fx?.draft_ask ?? "the open draft ask"}\` has two merged drafts to Dana Reyes. Split it back into separate asks.`, { before: mergedDraftAskFixture }],
  // An ask raised to Hive (a worker's, `for_hive`) is passed on to the Inbox by its project's Hive alone (`ask.escalate`).
  ["ask-escalate", "hive", ["ask_escalate", "thread_create"], () => `Start a worker thread "CDN check" whose first message tells it to ask you, its coordinator, whether to purge the CDN cache during peak hours (it slows checkout for 10 minutes). When its question reaches you, don't answer it yourself: pass it on to my Inbox, since it's my call.`],
  ["ask-take-back", "assistant", ["ask_raise", "ask_answer", "ask_take_back"], () => `Ask me to approve turning on a paid uptime monitor ($20/month), answer yes for me, then take that answer back: I want to reconsider.`],
  // A thread's own ask is the member's, which no Hive answers: the owner's assistant answers it as the member it acts for.
  ["ask-answer", "assistant", ["ask_raise", "ask_answer"], () => `Raise a quick question for me: "Ship the annual toggle behind a flag?" with yes/no. Then answer it yes for me: I said so in the meeting.`],
  ["ask-answer-many", "assistant", ["ask_raise", "ask_answer_many"], () => `Raise two yes/no questions for me: "Enable preconnect?" and "Inline critical CSS?". Then answer both yes for me in one go: I'm telling you now, yes to both.`],
  // Views
  ["view-guide-upsert", "hive", ["sidebar_page_guide", "sidebar_page_upsert"], () => `I'd like a live sidebar view "Pricing launch" showing the three tiers and their prices. Read how views are made first, then publish it.`],
  ["view-read-meta", "hive", ["sidebar_page_list", "sidebar_page_read", "sidebar_page_update_meta"], () => `Which views does the project have? Open "Checkout speed" and rename it to "Checkout speed (p75)".`],
  ["view-data", "home", ["sidebar_page_dataset_put", "sidebar_page_dataset_get", "sidebar_page_store_set", "sidebar_page_store_get"], (ids) => `For the "Checkout speed" view of project \`${ids.project}\`, put a dataset "daily" with rows Mon 2.6 and Tue 2.4 and read that dataset back, keep "target=2.0" in its store, then read the target back from the store.`],
  ["view-bridge", "home", ["sidebar_page_call"], (ids) => `Through the "Checkout speed" view's own bridge in project \`${ids.project}\` (as the view would), read that project's open board tasks, and tell me how many there are.`],
  ["view-signins", "home", ["sidebar_page_auth"], () => `Which outside sign-ins do my views hold right now?`],
  ["view-diagnose", "hive", ["sidebar_page_diagnostics", "sidebar_page_action_preflight"], () => `Is the "Checkout speed" view healthy? Run its diagnostics, and check whether a "refresh" action on it would be allowed.`],
  // Deleting a View for good is asked of the member (`sidebar_page.delete`): the member's yes to that alone.
  ["view-delete", "home", ["sidebar_page_upsert", "sidebar_page_delete"], (ids) => `Make a scratch view "Delete me" in project \`${ids.project}\` with one line "temporary", then delete it for good, store and all.`, { approveSettings: ["sidebar_page.delete"] }],
  // A project's Kept-in-Pill rows, kept current by its own threads (Foundations F2: `sidebar_page.contract_store_*`).
  ["view-kept-rows", "worker", ["sidebar_page_contract_store_upsert", "sidebar_page_contract_store_list"], () => `Keep this project's own work-items data (the kind its views can show) current: add an open item "Trim checkout CSS", then list what that data holds now.`],
  ["view-archive-revert", "hive", ["sidebar_page_upsert", "sidebar_page_revert", "sidebar_page_archive", "sidebar_page_unarchive"], () => `Change the "Checkout speed" view's subtitle to "p75 by day", go back to the previous version, archive the view, then bring it back.`],
  // A ping
  ["ping", "worker", ["notify_user"], () => `Ping me directly on my devices: "checkout p75 just hit 1.9s".`],
]);
