// Pull request deliverables (NI-W2) in one thread of a demo hub, for looking at the Native PR Deliverable Card in the
// real app and taking its pictures: "Release train PRs" holds a GitHub pull request open at two revisions (rev 2: a new
// head, more checks finished, one failing, a new approval; so Compare has both sides), a GitLab draft merge request in
// a nested group with its pipeline's jobs, a Forgejo pull request merged, a second GitHub one ready to merge, and a third that takes
// out about as much as it adds. The thread raises two asks in Inbox, pull request pre-flight approvals (`preflight_approval`, `category: "pull_request"`)
// that say what they recommend (`outward_kind`): merging the first GitHub pull request, and reviewing the ready one (of
// another repository: two asks that share their words are each told of the other). It posts a notice that delivers the
// merged Forgejo one.
//
//   node demo/run.mjs --port 8790 --dir /tmp/pr-demo --lean        (in one shell; wait for "app: http…")
//   node demo/pr-deliverables.mjs --dir /tmp/pr-demo               (in another: seeds it, prints where to look)
//
// --dir: the folder demo/run.mjs was given (its hub's data is <dir>/hub); or --hub <hub data folder> itself.
// --port: the demo's port, for the addresses printed (default 8790). --json: the seeded ids as one line of JSON.
//
// The snapshots are test/fixtures/pr-deliverable-lab/snapshots.mjs (all made up: no real repository, person or commit),
// exactly as the hub's `integration_pr_snapshot` writes them. A demo hub reaches no forge, so they are put in through
// the hub's own program (`pill-hub cmd … --data`, test/deliverables-seed.mjs). A forge's card
// (`DeliverableSource::Provider`) is registered and its snapshots committed as the member (no `--as-thread-id`), in the
// thread (its `thread`): the hub refuses a thread's or an agent's commit to one (`provider_document`; only
// `integration_pr_snapshot` adds its revisions). Where it refuses the member's too, each is kept as a file of the
// thread's (`DeliverableSource::Artifact`) under the same media type, written as the thread: the app draws its card by
// its media type, but acts on a forge only from a forge's card. `source` in the output says which it took. Not part of the lean
// seed (demo/seed.mjs), so no other suite's count of seeded rows moves. Needs the release build of `pill-hub`
// (pill/target/release, as demo/run.mjs does).

import { createHash } from "node:crypto";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, hubRead, rows, uploadKept } from "../test/deliverables-seed.mjs";
import { FORGEJO_MERGED, GITHUB_BALANCED, GITHUB_R1, GITHUB_R2, GITHUB_READY, GITLAB_DRAFT, nameOf } from "../test/fixtures/pr-deliverable-lab/snapshots.mjs";

const J = JSON.stringify;
const sha = (b) => createHash("sha256").update(b).digest("hex");

export const THREAD_TITLE = "Release train PRs";
export const PR_MIME = "application/vnd.pill.pull-request+json";

/** The first string that looks like `<prefix>_…` anywhere in a command's output. */
function idIn(v, prefix) {
  const m = J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`));
  return m ? m[1] : null;
}

const bytesOf = (snap) => Buffer.from(J(snap, null, 2), "utf8");
const externalId = (s) => `${s.host}/${s.repo}#${s.number}`;

/**
 * Commits each snapshot in turn as the deliverable's next revision, as `actor` (a thread's id; null: the member): the
 * revisions' ids, oldest first.
 */
function commitAll(hub, actor, deliverable, snaps, first = null) {
  const revs = [];
  let head = null;
  snaps.forEach((s, i) => {
    const bytes = bytesOf(s);
    const att = i === 0 && first ? first : uploadKept(hub, `${s.repo.replace(/\//g, "-")}-${s.number}.json`, PR_MIME, bytes);
    cmd(
      hub,
      "deliverable.commit_revision",
      {
        deliverable,
        content_ref: { kind: "attachment", attachment: att },
        sha256: sha(bytes),
        byte_size: bytes.length,
        summary: i === 0 ? `Snapshot of ${s.repo}${s.forge === "gitlab" ? "!" : "#"}${s.number}` : `Refreshed from ${s.forge_name}`,
        ...(head ? { expect_head: head } : {}),
      },
      actor ?? undefined,
    );
    const d = hubRead(hub, "deliverables.get", { deliverable });
    head = d.head?.id ?? d.deliverable?.head_revision ?? null;
    if (!head) throw new Error(`no revision read back after commit ${i + 1}: ${J(d).slice(0, 600)}`);
    revs.push(head);
  });
  return { revs, head };
}

/**
 * One pull request as the thread's deliverable, its snapshots its revisions: first as its forge's own (a provider's
 * source, as the hub keeps a real one), registered and committed as the member, never the thread; where the hub refuses
 * that, as a file of the thread's.
 */
function seedOne(hub, { project, thread, snaps, log }) {
  const s0 = snaps[0];
  const name = nameOf(snaps.at(-1));
  try {
    // As the member: the thread's id stays in the arguments, so the card is the thread's, but never as the actor.
    const reg = cmd(hub, "deliverable.register", { ...(project ? { project } : {}), thread, name, media_type: PR_MIME, source: { kind: "provider", provider: s0.forge, external_id: externalId(s0), url: s0.url } });
    const deliverable = idIn(reg, "del");
    if (!deliverable) throw new Error(`deliverable.register gave no id: ${J(reg).slice(0, 300)}`);
    try {
      return { deliverable, name, source: "provider", ...commitAll(hub, null, deliverable, snaps) };
    } catch (e) {
      log(`${name}: the hub keeps a forge's card from its forge alone (${String(e.message).slice(0, 160)}); kept as the thread's file`);
      try {
        cmd(hub, "deliverable.archive", { deliverable });
      } catch (e2) {
        log(`${name}: the empty card could not be archived: ${String(e2.message).slice(0, 160)}`);
      }
    }
  } catch (e) {
    log(`${name}: a forge's source refused (${String(e.message).slice(0, 160)}); kept as the thread's file`);
  }
  const first = uploadKept(hub, `${s0.repo.replace(/\//g, "-")}-${s0.number}.json`, PR_MIME, bytesOf(s0));
  const reg = cmd(hub, "deliverable.register", { ...(project ? { project } : {}), thread, name, media_type: PR_MIME, source: { kind: "artifact", attachment: first } }, thread);
  const deliverable = idIn(reg, "del");
  if (!deliverable) throw new Error(`deliverable.register gave no id for ${name}: ${J(reg).slice(0, 600)}`);
  return { deliverable, name, source: "artifact", ...commitAll(hub, thread, deliverable, snaps, first) };
}

/**
 * Seeds the pull requests into the demo hub whose data folder is `hub`. Gives back the ids: `project`, `thread`, `ask`,
 * `review` (the review ask), `notice`, and by forge (and `ready`, `balanced`) `{ deliverable, name, revs, head, source }`.
 */
export function seedPrDeliverables(hub, { log = () => {} } = {}) {
  const project = rows(hub, "project")[0]?.id ?? null;
  cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title: THREAD_TITLE, harness: "claude-code" });
  const thread = rows(hub, "thread").filter((t) => t.title === THREAD_TITLE).at(-1)?.id;
  if (!thread) throw new Error("the thread was not made");
  const out = { project, thread, ask: null, review: null, notice: null, github: null, gitlab: null, forgejo: null, ready: null, balanced: null };
  out.github = seedOne(hub, { project, thread, snaps: [GITHUB_R1, GITHUB_R2], log });
  out.gitlab = seedOne(hub, { project, thread, snaps: [GITLAB_DRAFT], log });
  out.forgejo = seedOne(hub, { project, thread, snaps: [FORGEJO_MERGED], log });
  out.ready = seedOne(hub, { project, thread, snaps: [GITHUB_READY], log });
  out.balanced = seedOne(hub, { project, thread, snaps: [GITHUB_BALANCED], log });
  for (const k of ["github", "gitlab", "forgejo", "ready", "balanced"]) log(`${out[k].name}: ${out[k].deliverable} (${out[k].revs.length} revision${out[k].revs.length === 1 ? "" : "s"}, ${out[k].source})`);

  // The thread asks to merge the GitHub pull request: a pull request pre-flight approval that pins it.
  const title = `Merge ${GITHUB_R2.repo} #${GITHUB_R2.number}`;
  const part = {
    id: "pr",
    kind: "preflight_approval",
    category: "pull_request",
    action: "Merge pull request",
    target: `${GITHUB_R2.repo} #${GITHUB_R2.number}`,
    undo: "Revert the merge commit on main",
    integration_id: "github",
    profile: "Work GitHub",
    facts: [
      { label: "Into", value: `${GITHUB_R2.base_branch} from ${GITHUB_R2.head_branch}` },
      { label: "Release", value: "2027.01 train" },
    ],
    deliverables: [{ deliverable: out.github.deliverable, title: out.github.name, revision: out.github.head, media_type: PR_MIME }],
    approve_label: "Merge",
    outward_kind: "pr_merge",
  };
  const raise = (named, context, p) => {
    const send = (one) => cmd(hub, "ask.raise", { thread, title: named, context, parts: [one] }, thread);
    try {
      send(p);
    } catch (e) {
      // A hub that knows no GitHub profile here may refuse the integration's name: the part without it.
      log(`ask: ${String(e.message).slice(0, 200)}; raised again without its integration`);
      const { integration_id: _i, profile: _p, ...bare } = p;
      send(bare);
    }
    return rows(hub, "ask").filter((a) => a.title === named).at(-1)?.id ?? null;
  };
  out.ask = raise(title, "The settlement stream is ready for the January train once its checks are green.", part);
  // Then for a review of the ready one: an approval alone, never a merge.
  out.review = raise(`Review ${GITHUB_READY.repo} #${GITHUB_READY.number}`, "Its checks are green. It needs one more review.", {
    ...part,
    action: "Review pull request",
    target: `${GITHUB_READY.repo} #${GITHUB_READY.number}`,
    undo: "Dismiss the review on GitHub",
    facts: [{ label: "Into", value: `${GITHUB_READY.base_branch} from ${GITHUB_READY.head_branch}` }],
    deliverables: [{ deliverable: out.ready.deliverable, title: out.ready.name, revision: out.ready.head, media_type: PR_MIME }],
    approve_label: "Approve",
    outward_kind: "pr_approve",
  });

  // A notice that delivers the merged Forgejo pull request.
  const key = `pr-demo-${Date.now().toString(36)}`;
  try {
    const posted = cmd(hub, "notice.post", { text: `Merged ${FORGEJO_MERGED.repo} #${FORGEJO_MERGED.number}: stale thumbnails are evicted on startup.`, key, ...(project ? { project } : {}), thread }, thread);
    out.notice = idIn(posted, "ntc") ?? rows(hub, "notice").find((n) => n.key === key || String(n.key ?? "").endsWith(`/${key}`))?.id ?? null;
    if (out.notice) cmd(hub, "deliverable.pin", { notice: out.notice, deliverables: [{ deliverable: out.forgejo.deliverable, revision: out.forgejo.head }] });
  } catch (e) {
    log(`notice: ${String(e.message).slice(0, 200)}`);
  }
  return out;
}

/** Where to look, as the app's own addresses under `base` (`http://127.0.0.1:8790/`). */
export function prAddresses(seeded, base) {
  const p = seeded.project ? `p/${encodeURIComponent(seeded.project)}/` : "";
  const at = (tail) => `${base.replace(/\/$/, "")}/#/${tail}`;
  const lines = [["Thread", at(`${p}t/${seeded.thread}`)]];
  for (const k of ["github", "gitlab", "forgejo"]) lines.push([seeded[k].name.slice(0, 40), at(`${p}deliverable/${seeded[k].deliverable}`)]);
  lines.push(["GitHub, Compare rev 1 to 2", at(`${p}deliverable/${seeded.github.deliverable}/compare`)]);
  if (seeded.ask) lines.push(["Merge ask in Inbox", at(`inbox/${seeded.ask}`)]);
  if (seeded.review) lines.push(["Review ask in Inbox", at(`inbox/${seeded.review}`)]);
  if (seeded.notice) lines.push(["Notice in Inbox", at(`inbox/notice/${seeded.notice}`)]);
  return lines;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const arg = (name, fallback = "") => {
    const i = process.argv.indexOf(`--${name}`);
    return i > 0 ? (process.argv[i + 1] ?? fallback) : fallback;
  };
  const hub = arg("hub") ? resolve(arg("hub")) : arg("dir") ? join(resolve(arg("dir")), "hub") : "";
  if (!hub) {
    console.error("pr-deliverables: say which demo to seed: --dir <the folder demo/run.mjs was given> or --hub <its hub data folder>");
    process.exit(2);
  }
  const json = process.argv.includes("--json");
  const seeded = seedPrDeliverables(hub, { log: (line) => !json && console.log(line) });
  if (json) console.log(J(seeded));
  else {
    console.log(`\nSeeded "${THREAD_TITLE}". Open:`);
    for (const [name, url] of prAddresses(seeded, `http://127.0.0.1:${arg("port", "8790")}/`)) console.log(`  ${name.padEnd(40)} ${url}`);
  }
}
