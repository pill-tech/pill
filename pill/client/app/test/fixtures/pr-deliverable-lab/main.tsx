// The pull request lab's page (lab.mjs): one pull request in one place, as its address says, drawn by the real
// Deliverable Surface and pull request adapter (or the real pre-flight approval part) inside the markup of the screen
// it stands in.
//
//   ?surface= thread (a thread's card) | panel (beside a thread) | fullpage (Expanded) | mobile (the phone's Full
//             screen) | compare (rev 1 against rev 2) | inbox (an ask's page in Inbox) | card (the ask's card in a thread)
//   &state=   github (open, rev 2, blocked) | github-r1 (clean, its checks still out) | github-ready (nothing in its way) | gitlab (a draft merge request) | gitlab-open (that one, ready) | forgejo
//             (merged) | balanced (as much out as in, one check) | picture (balanced, then a picture added: a file more, no line) | crowded (seven reviewers, sixty checks, a hundred files, long names and branches) | bad (a link that is not on its host: no card)
//   &mode=    ink | paper;  &compose=1 (Request changes opened);  &reject=1 (the hub refuses the next action)
//   &spoof=1  (the ask's pin is a file kept under the pull request's media type, an Artifact: no pull request actions)
//   &untyped=1 (the ask's pin declares no media type: read by its deliverable's own row)
//   &hub=old|hidden|away  (a hub that does not take the pull request commands; one that takes them and does not offer the
//             card; none welcomed yet)
//   &line=down (opened with the hub's line down: `window.__prLab.back()` opens the next one)
//   &unsettled=1 (the hub took the action but did not settle the ask: `settled: false`); =merged (and answers with the
//             pull request merged, as a merge does)
//   &waits=ok|stuck  (the ask's part waits on an earlier one: answered first as the ask's page does; or it can't be yet)
//   &moves=1  (Refresh finds a new head commit); =passed (Refresh finds every check passed)
//   &dir=rtl  (the page right to left)
//   &intent=approve (the ask is for a review) | none (it says neither: another action) | words (merging, in its words alone)
//   &facts=other (the ask's fact names another base than the pull request's)
//
// `window.__prLabDrawn` says what it drew once the card (or its refusal) is on the page.

import { render } from "@solidjs/web";
import { Show, createSignal } from "solid-js";
import "virtual:pr-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { bootDeliverables } from "../../../src/deliverables/boot";
import { DeliverableSurface } from "../../../src/deliverables/DeliverableSurface";
import { holdLocalFile } from "../../../src/deliverables/localBytes";
import { PR_MEDIA_TYPE } from "../../../src/deliverables/pullRequest/prTypes";
import { PreflightApprovalPart } from "../../../src/asks/PreflightApprovalPart";
import { FORGEJO_MERGED, GITHUB_BALANCED, GITHUB_R1, GITHUB_R2, GITHUB_READY, GITLAB_DRAFT, nameOf } from "./snapshots.mjs";

const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "thread";
const state = q.get("state") ?? "github";
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const phone = innerWidth <= 600 || (matchMedia("(pointer: coarse)").matches && Math.min(innerWidth, innerHeight) <= 600);
const theme = mode === "paper" ? "light" : "dark";

document.documentElement.dataset.mode = mode;
document.documentElement.dataset.uAt = phone ? "phone" : "desk";
if (q.get("dir") === "rtl") document.documentElement.dir = "rtl";
document.body.insertAdjacentHTML("afterbegin", `<div hidden>${sprite}</div>`);
const scrolls = surface === "thread" || surface === "inbox" || surface === "card";
if (scrolls) {
  Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
  Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
}
document.body.style.margin = "0";
document.body.style.background = "var(--u-ground)";
document.body.style.color = "var(--u-text)";

type Snap = typeof GITHUB_R1;
/** A pull request at the edges of what a snapshot holds. */
const CROWDED = {
  ...GITHUB_R2,
  title: "Reconciliation: move the settlement panel, its stories and every caller onto the streaming ledger client",
  repo: "northwind-payments-platform/settlement-reconciliation-service",
  number: 104_182,
  head_branch: "feature/settlement-reconciliation-streaming-client-and-callers",
  base_branch: "release/2027.01-settlement-train",
  author: "a-contributor-with-a-long-handle",
  additions: 18_240,
  deletions: 9_310,
  changed_files: 412,
  commits: 128,
  files: Array.from({ length: 100 }, (_, i) => ({ path: `src/components/settlement/TransactionReconciliationSettlementPanel${i}.stories.tsx`, status: "modified", additions: 260 - i, deletions: (i * 13) % 97 })),
  files_truncated: true,
  checks: Array.from({ length: 60 }, (_, i) => ({ name: `integration / settlement shard ${i + 1} of 60 (node 24, postgres 18)`, state: i < 41 ? "passed" : i < 44 ? "failed" : i < 55 ? "running" : "queued", url: null, summary: null })),
  reviews: ["priya-n", "marcus-lindqvist", "tomas-k", "ines", "hugo-m", "rafa", "a-reviewer-with-a-very-long-handle"].map((author, i) => ({ author, verdict: i === 0 ? "changes_requested" : i < 4 ? "approved" : "commented", at: null })),
} as unknown as Snap;
const SNAPS: Record<string, Snap[]> = {
  github: [GITHUB_R1, GITHUB_R2],
  "github-r1": [GITHUB_R1],
  "github-ready": [GITHUB_READY as unknown as Snap],
  gitlab: [GITLAB_DRAFT as unknown as Snap],
  "gitlab-open": [{ ...GITLAB_DRAFT, state: "open", title: "Terraform plan diff for staging rollouts" } as unknown as Snap],
  forgejo: [FORGEJO_MERGED as unknown as Snap],
  balanced: [GITHUB_BALANCED as unknown as Snap],
  picture: [
    GITHUB_BALANCED as unknown as Snap,
    { ...GITHUB_BALANCED, changed_files: 7, files: [...GITHUB_BALANCED.files, { path: "docs/queue.png", status: "added", additions: 0, deletions: 0 }], revision: 2, fetched_at: GITHUB_BALANCED.fetched_at + 60_000 } as unknown as Snap,
  ],
  crowded: [CROWDED],
  bad: [{ ...GITHUB_R2, url: "https://evil.example/acme/atlas/pull/4182" }],
};
const snaps = SNAPS[state] ?? SNAPS.github!;
const last = snaps[snaps.length - 1]!;
const seq = snaps.length;
const PROJECT = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const THREAD = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const AGENT = { kind: "thread" as const, thread: THREAD };
const ID = "del_01MAF00000000000000000PR01";
const hold = (s: Snap, n: number) => holdLocalFile(new Blob([JSON.stringify(s)], { type: PR_MEDIA_TYPE }), { name: `pr-r${n}.json`, type: PR_MEDIA_TYPE });
const urls = snaps.map((s, i) => hold(s, i + 1));
const record = {
  id: ID,
  name: nameOf(last),
  media_type: PR_MEDIA_TYPE,
  source: { kind: "provider" as const, provider: last.forge, external_id: `${last.host}/${last.repo}#${last.number}`, url: last.url },
  scope: "work" as const,
  project: PROJECT,
  thread: THREAD,
  revision_count: seq,
  head_revision: `rev_${seq}`,
  archived: false,
  created_at: 1797900000000,
  updated_at: 1797960000000,
  created_by: AGENT,
  rev: 1,
  created_rev: 1,
};
const revision = (n: number) => ({
  id: `rev_${n}`,
  deliverable: ID,
  seq: n,
  parents: n > 1 ? [`rev_${n - 1}`] : [],
  state: "committed" as const,
  content_ref: { kind: "attachment" as const, attachment: `att_${n}` },
  sha256: `${n}`.repeat(64).slice(0, 64),
  byte_size: 4000,
  actor: AGENT,
  summary: n > 1 ? "Refreshed from GitHub" : "Snapshot",
  created_at: 1797900000000 + n * 60_000,
  rev: n,
  created_rev: n,
});
const head = revision(seq);

/** `&reject=inactive`: as the hub refuses a part it does not ask under the answers given. */
const REJECT = q.get("reject") === "inactive" ? "that part is not active under the current answers" : "Pull request has new commits \u2014 refresh first";
/** What the ask's page does before a part of its own controls sends (`EnsureActive`): the earlier part's answer, or why not. */
const waits = q.get("waits");
const ensureActive = waits
  ? async (value: unknown) => {
      if (waits === "stuck") return "Answer the question above first.";
      await new Promise((r) => setTimeout(r, 60));
      (globalThis as unknown as { __prLab: { sent: unknown[] } }).__prLab.sent.push({ name: "ask.answer", args: { part: "p0", before: value } });
      return null;
    }
  : undefined;
const spoof = q.get("spoof") === "1";
/** The hub on the line: one that offers the card and takes its commands (none said), see `HUBS`. */
const hub = q.get("hub");
const HUBS: Record<string, { features: string[] } | null> = {
  old: { features: ["app_version", "threads_page_filters", "feat:git_forges_pr_card"] },
  hidden: { features: ["app_version", "integration_pr_card", "feat:inbox_history"] },
  away: null,
};
/** The hub's line: how many have opened, and whether it is down now. */
const [lines, setLines] = createSignal(1);
let down = q.get("line") === "down";
/** What the ask is for: merging (said by what its yes records), a review, neither, or merging in its words alone. */
const INTENTS = {
  merge: { action: "Merge pull request", approve_label: "Merge", outward_kind: "pr_merge" },
  approve: { action: "Review pull request", approve_label: "Approve", outward_kind: "pr_approve" },
  none: { action: "Update pull request", approve_label: "Update" },
  words: { action: "Merge pull request", approve_label: "Merge" },
} as const;
/** `?action=`: an ask in these words alone, saying nothing of what its yes records; `?label=`, its own button's. */
const intent = q.has("action") ? { action: q.get("action")!, approve_label: q.get("label") ?? "Approve" } : (INTENTS[(q.get("intent") ?? "merge") as keyof typeof INTENTS] ?? INTENTS.merge);
const ASK = {
  id: "ask_01MAF00000000000000000ASK1",
  rev: 12,
  thread: THREAD,
  project: PROJECT,
  title: `Merge ${last.repo} #${last.number}`,
  state: "open",
  brief: { context: "The settlement stream is ready for the January train once its checks are green." },
  parts: [
    {
      id: "p1",
      spec: {
        kind: "preflight_approval",
        category: "pull_request",
        ...intent,
        target: `${last.repo} #${last.number}`,
        undo: "Revert the merge commit on main",
        integration_id: last.forge,
        facts: [
          { label: "Into", value: `${q.get("facts") === "other" ? "production" : last.base_branch} from ${last.head_branch}` },
          { label: "Release", value: "2027.01 train" },
        ],
        deliverables: [{ deliverable: ID, title: nameOf(last), ...(q.get("untyped") === "1" ? {} : { media_type: PR_MEDIA_TYPE }) }],
      },
    },
  ],
};

(globalThis as Record<string, unknown>).__prLab = {
  theme,
  rows: { ask: { [ASK.id]: ASK } },
  list: {},
  sent: [],
  link: lines,
  down: () => down,
  back: () => {
    down = false;
    setLines((n) => n + 1);
  },
  ...(hub && hub in HUBS ? { status: HUBS[hub] } : {}),
  reply:
    q.get("reject")
      ? (name: string) => (name === "integration.pr_action" ? { ok: false, reason: REJECT } : null)
      : q.get("unsettled")
        ? (name: string) => (name === "integration.pr_action" ? { ok: true, output: { ok: true, settled: false, ...(q.get("unsettled") === "merged" ? { snapshot: { ...last, state: "merged", revision: seq + 1, fetched_at: last.fetched_at + 60_000 } } : {}) } } : null)
        : q.get("moves") === "1"
          ? (name: string) => (name === "integration.pr_refresh" ? { ok: true, output: { snapshot: { ...last, head_sha: "0f1e2d3c4b5a69788796a5b4c3d2e1f001122334", revision: seq + 1, fetched_at: last.fetched_at + 60_000 } } } : null)
          : q.get("moves") === "passed"
            ? (name: string) => (name === "integration.pr_refresh" ? { ok: true, output: { snapshot: { ...last, checks: last.checks.map((c) => ({ ...c, state: "passed" })), revision: seq + 1, fetched_at: last.fetched_at + 60_000 } } } : null)
            : null,
  // `row`: what the hub's own row says (`deliverables.get`): a spoofed pin's deliverable is a file, not the forge's card.
  deliverables: { [ID]: { record, row: spoof ? { ...record, source: { kind: "artifact" as const, attachment: "att_spoof" } } : record, head, url: urls[urls.length - 1], seq } },
};

bootDeliverables();
const root = document.getElementById("root")!;

function Surface(p: { placement: "inline" | "panel" | "fullpage" | "mobile" | "compare" }) {
  const compare = p.placement === "compare" && seq > 1 ? { revision: revision(1), fileUrl: urls[0]! } : null;
  return (
    <DeliverableSurface
      deliverable={record as never}
      revision={head as never}
      fileUrl={urls[urls.length - 1]!}
      placement={p.placement}
      theme={theme}
      me={{ kind: "member", member: "mem_1" } as never}
      notes={[]}
      latestSeq={seq}
      thread={THREAD}
      compare={compare as never}
      canCompare={seq > 1}
      context="thread"
      sendCommand={async () => ({})}
      onDownload={() => {}}
      onUploadRevision={async () => {}}
      onPlacementChange={() => {}}
      onClose={() => {}}
      authorName={(a: { kind: string }) => (a.kind === "member" ? "You" : "Agent")}
    />
  );
}

const said = <p style="margin:0 0 12px;font:var(--u-t-read);color:var(--u-text)">Fetched the settlement stream pull request again: rev 2 has a new head and one failing check.</p>;

/** A thread's card, as `thread/DeliverableCard.tsx` draws a pull request's: a quiet head, its crop live. */
function Card() {
  return (
    <article class="ue-card dlc" aria-label={last.forge === "gitlab" ? "Merge request" : "Pull request"} data-pr="true" data-deliverable={ID}>
      <header class="dlc-head">
        <span class="dlc-name">{last.forge === "gitlab" ? "Merge request" : "Pull request"}</span>
        <button type="button" class="btn dlc-act" aria-label="Beside" title="Beside">
          <svg class="u-ic" aria-hidden="true">
            <use href="#i-beside" />
          </svg>
        </button>
      </header>
      <div class="dlc-crop dlc-live">
        <div class="dlc-crop-in">
          <Surface placement="inline" />
        </div>
      </div>
    </article>
  );
}

const part = ASK.parts[0] as unknown as Record<string, unknown>;

function screen() {
  if (surface === "thread")
    return (
      <main class="lab-thread" style={`box-sizing:border-box;max-width:${phone ? "none" : "760px"};margin:0 auto;padding:${phone ? "16px" : "32px 16px"}`}>
        {said}
        <div class="dlc-list">
          <Card />
        </div>
      </main>
    );
  if (surface === "panel")
    return (
      <div style="position:fixed;inset:0;display:flex;background:var(--u-ground)">
        <main style="flex:1;min-width:0;padding:32px 24px;box-sizing:border-box">{said}</main>
        <aside class="dlp" style="flex:none;width:480px;height:100%;display:grid">
          <Surface placement="panel" />
        </aside>
      </div>
    );
  if (surface === "inbox")
    return (
      <div class="main nar akv" data-ask={ASK.id} style={{ "grid-area": "auto", height: "auto", overflow: "visible", "box-sizing": "border-box", padding: phone ? "16px" : "24px" }}>
        <article class="akv-a" aria-labelledby="lab-h">
          <header class="akv-h">
            <h1 class="tt akv-t" id="lab-h">
              {ASK.title}
            </h1>
            <p class="akv-ctx">{ASK.brief.context}</p>
          </header>
          <div class="akv-parts">
            <section class="akv-pt akq" data-part="p1">
              <h2 class="akq-h">
                <span class="akv-q">Merge pull request?</span>
              </h2>
              <div class="akq-b">
                <PreflightApprovalPart ask={ASK} part={part} heading={false} live={true} ensureActive={ensureActive} />
              </div>
            </section>
          </div>
        </article>
      </div>
    );
  if (surface === "card")
    return (
      <main class="lab-thread" style={`box-sizing:border-box;max-width:${phone ? "none" : "768px"};margin:0 auto;padding:${phone ? "16px" : "32px 16px"}`}>
        <div style={{ display: "grid", gap: "16px" }}>
          <article class="ask" aria-label={ASK.title}>
            <h3>
              <span>{ASK.title}</span>
            </h3>
            <div class="pt">
              <PreflightApprovalPart ask={ASK} part={part} inline heading={false} live={true} />
            </div>
          </article>
        </div>
      </main>
    );
  const placement = surface === "compare" ? "compare" : surface === "mobile" ? "mobile" : "fullpage";
  return (
    <div style="position:fixed;inset:0;display:grid;background:var(--u-ground)">
      <Show when={placement === "compare"} fallback={<Surface placement={placement as "fullpage" | "mobile"} />}>
        <Surface placement="compare" />
      </Show>
    </div>
  );
}

render(
  () => (
    <div class="bd">
      <div class={["scr pd app r27", { phn: phone }]} data-mode={mode} style="display:block;height:auto;min-height:100vh;overflow:visible;background:var(--u-ground);color:var(--u-text)">
        {screen()}
      </div>
    </div>
  ),
  root,
);

// Drawn once the card (or the adapter's refusal) is there, and once Request changes is opened when asked for.
const t0 = Date.now();
const until = setInterval(() => {
  const card = document.querySelector(".fpr");
  const refused = document.querySelector(".fpr-host .dla-notice");
  const delta = document.querySelector(".fpr-delta");
  const bar = document.querySelector(".fpr-bar");
  const wantsBar = (surface === "inbox" || surface === "card") && !spoof && !hub && (last.state === "open" || last.state === "draft");
  // A spoofed pin draws the part's own actions (no card) once its row is read.
  const plain = spoof && (surface === "inbox" || surface === "card") && document.querySelector(".nip-acts .u-btn");
  // The line down: its ask with no card and no buttons is all there is.
  const away = down && document.querySelector(".nip-files, .nip-facts, .nip-h, .nip");
  // A hub that does not offer the card: the plain file, or the ask's own buttons. None welcomed yet: the card's wait.
  const asks = surface === "inbox" || surface === "card";
  const file = hub === "hidden" && document.querySelector(asks ? ".nip-acts .u-btn" : ".dlv-fallback");
  const waits = hub === "away" && document.querySelector(".fpr-wait");
  const ready = away || file || waits || (card && (surface !== "compare" || seq < 2 || delta) && (!wantsBar || bar)) || refused || plain;
  if (ready || Date.now() - t0 > 20_000) {
    clearInterval(until);
    if (q.get("compose") === "1") document.querySelector<HTMLButtonElement>(".fpr-changes")?.click();
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        (window as unknown as Record<string, unknown>).__prLabDrawn = { surface, state, mode, card: !!card, refused: !!refused, delta: !!delta, bar: !!document.querySelector(".fpr-bar"), compose: !!document.querySelector(".fpr-compose") };
      }),
    );
  }
}, 50);
