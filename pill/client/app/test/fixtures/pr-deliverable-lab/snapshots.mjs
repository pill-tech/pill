// The pull request snapshots the NI-W2 card is drawn and seeded with (all made up: no real repository, person or
// commit): a GitHub pull request open at two revisions (rev 2: a new head, more checks finished, one failing, a new
// approval), another ready to merge, one that takes out about as much as it adds with a single check, a GitLab draft merge request in a nested group with its pipeline's jobs, and a Forgejo pull request merged.
// Read by the unit test (pr-deliverable-card.test.mjs), the lab (main.tsx) and the real app's seed
// (demo/pr-deliverables.mjs), each exactly as `PullRequestSnapshotV1` says it (crates' git_forge.rs writes the same).

const MIN = 60_000;
export const T0 = 1_797_900_000_000;

const GH_RUN = "https://github.com/acme/atlas/actions/runs";

export const GITHUB_R1 = {
  schema: 1,
  kind: "pull_request",
  forge: "github",
  forge_name: "GitHub",
  host: "github.com",
  repo: "acme/atlas",
  number: 4182,
  title: "Ledger: stream settlement batches to the reconciler",
  url: "https://github.com/acme/atlas/pull/4182",
  state: "open",
  author: "dana-okafor",
  head_branch: "feat/settlement-stream",
  head_sha: "8f3c2a1d9b7e4f60a5c3d2e1f0a9b8c7d6e5f4a3",
  base_branch: "main",
  is_fork: false,
  mergeable: true,
  mergeable_label: "Clean",
  additions: 312,
  deletions: 47,
  changed_files: 9,
  commits: 4,
  files: [
    { path: "crates/ledger/src/settlement/stream.rs", status: "added", additions: 164, deletions: 0 },
    { path: "crates/ledger/src/settlement/mod.rs", status: "modified", additions: 38, deletions: 12 },
    { path: "crates/ledger/src/reconciler.rs", status: "modified", additions: 51, deletions: 19 },
    { path: "crates/ledger/src/batch.rs", status: "renamed", additions: 6, deletions: 4 },
    { path: "crates/ledger/tests/settlement_stream.rs", status: "added", additions: 41, deletions: 0 },
    { path: "crates/ledger/Cargo.toml", status: "modified", additions: 2, deletions: 1 },
    { path: "docs/ledger/settlement.md", status: "modified", additions: 10, deletions: 3 },
    { path: "crates/ledger/src/legacy_batch_writer.rs", status: "removed", additions: 0, deletions: 8 },
    { path: "Cargo.lock", status: "modified", additions: 0, deletions: 0 },
  ],
  files_truncated: false,
  checks: [
    { name: "ci / build", state: "passed", url: `${GH_RUN}/9120034411/job/2511`, summary: "Built in 4m 12s" },
    { name: "ci / unit (node 22)", state: "running", url: `${GH_RUN}/9120034411/job/2512`, summary: null },
    { name: "ci / unit (node 24)", state: "queued", url: `${GH_RUN}/9120034411/job/2513`, summary: null },
    { name: "lint", state: "passed", url: `${GH_RUN}/9120034411/job/2514`, summary: null },
    { name: "e2e / chromium", state: "queued", url: null, summary: null },
    { name: "codecov/patch", state: "queued", url: "https://app.codecov.io/gh/acme/atlas/pull/4182", summary: null },
  ],
  reviews: [{ author: "priya-n", verdict: "commented", at: T0 - 40 * MIN }],
  profile_id: "ipf_01MAF0000000000000000000GH",
  profile_name: "Work GitHub",
  revision: 1,
  fetched_at: T0,
};

export const GITHUB_R2 = {
  ...GITHUB_R1,
  head_sha: "c41d07e2a9f85b36d1e0c7a4b2f9e8d3a6c5b1f0",
  mergeable: false,
  mergeable_label: "Blocked",
  additions: 344,
  deletions: 52,
  changed_files: 10,
  commits: 5,
  files: [
    ...GITHUB_R1.files.slice(0, 2),
    { path: "crates/ledger/src/reconciler.rs", status: "modified", additions: 79, deletions: 24 },
    ...GITHUB_R1.files.slice(3),
    { path: "crates/ledger/benches/settlement.rs", status: "added", additions: 4, deletions: 0 },
  ],
  checks: [
    { name: "ci / unit (node 24)", state: "failed", url: `${GH_RUN}/9120187702/job/2601`, summary: "2 failed: settlement_stream::resumes_after_gap" },
    { name: "ci / build", state: "passed", url: `${GH_RUN}/9120187702/job/2598`, summary: "Built in 4m 03s" },
    { name: "ci / unit (node 22)", state: "passed", url: `${GH_RUN}/9120187702/job/2599`, summary: null },
    { name: "lint", state: "passed", url: `${GH_RUN}/9120187702/job/2600`, summary: null },
    { name: "e2e / chromium", state: "running", url: `${GH_RUN}/9120187702/job/2602`, summary: null },
    { name: "codecov/patch", state: "passed", url: "https://app.codecov.io/gh/acme/atlas/pull/4182", summary: "91.4% of diff hit" },
  ],
  reviews: [
    { author: "priya-n", verdict: "approved", at: T0 + 50 * MIN },
    { author: "marcus-lindqvist", verdict: "approved", at: T0 + 55 * MIN },
    { author: "tomas-k", verdict: "commented", at: T0 + 30 * MIN },
  ],
  revision: 2,
  fetched_at: T0 + 60 * MIN,
};

/** One of another repository's, ready: every check passed, approved, nothing in its way. */
export const GITHUB_READY = {
  ...GITHUB_R1,
  repo: "northwind/courier",
  number: 214,
  title: "Back off between delivery retries",
  url: "https://github.com/northwind/courier/pull/214",
  author: "priya-n",
  head_branch: "fix/retry-backoff",
  head_sha: "2b7e15a628aed2a6abf7158809cf4f3c762e7160",
  additions: 86,
  deletions: 21,
  changed_files: 3,
  commits: 2,
  files: [
    { path: "src/delivery/retry.ts", status: "modified", additions: 58, deletions: 21 },
    { path: "test/delivery/retry.test.ts", status: "added", additions: 24, deletions: 0 },
    { path: "docs/delivery.md", status: "modified", additions: 4, deletions: 0 },
  ],
  checks: [
    { name: "build", state: "passed", url: "https://github.com/northwind/courier/actions/runs/9120203377/job/2701", summary: null },
    { name: "lint", state: "passed", url: "https://github.com/northwind/courier/actions/runs/9120203377/job/2702", summary: null },
    { name: "test (node 22)", state: "passed", url: "https://github.com/northwind/courier/actions/runs/9120203377/job/2703", summary: null },
    { name: "test (node 24)", state: "passed", url: "https://github.com/northwind/courier/actions/runs/9120203377/job/2704", summary: null },
  ],
  reviews: [{ author: "dana-okafor", verdict: "approved", at: T0 + 20 * MIN }],
  fetched_at: T0 + 25 * MIN,
};

/** A rewrite: every file takes out about as many lines as it adds, some more; one check alone, passed. */
export const GITHUB_BALANCED = {
  ...GITHUB_READY,
  number: 221,
  title: "Rewrite the delivery queue on the shared client",
  url: "https://github.com/northwind/courier/pull/221",
  author: "tomas-k",
  head_branch: "refactor/delivery-queue",
  head_sha: "91c3f7be20d84a5617e9c0b3d2a48f6e5b7c1d09",
  additions: 236,
  deletions: 251,
  changed_files: 6,
  commits: 7,
  files: [
    { path: "src/delivery/queue.ts", status: "modified", additions: 104, deletions: 98 },
    { path: "src/delivery/client.ts", status: "modified", additions: 52, deletions: 74 },
    { path: "src/delivery/batch.ts", status: "modified", additions: 41, deletions: 38 },
    { path: "src/delivery/legacy_writer.ts", status: "modified", additions: 14, deletions: 31 },
    { path: "test/delivery/queue.test.ts", status: "modified", additions: 21, deletions: 6 },
    { path: "docs/delivery.md", status: "modified", additions: 4, deletions: 4 },
  ],
  checks: [{ name: "ci", state: "passed", url: "https://github.com/northwind/courier/actions/runs/9120311845/job/2801", summary: null }],
  reviews: [{ author: "priya-n", verdict: "approved", at: T0 + 30 * MIN }],
  fetched_at: T0 + 35 * MIN,
};

export const GITLAB_DRAFT = {
  schema: 1,
  kind: "pull_request",
  forge: "gitlab",
  forge_name: "GitLab",
  host: "gitlab.com",
  repo: "platform/infra/deploy-tools",
  number: 57,
  title: "Draft: Terraform plan diff for staging rollouts",
  url: "https://gitlab.com/platform/infra/deploy-tools/-/merge_requests/57",
  state: "draft",
  author: "lee.ambrose",
  head_branch: "tf/plan-diff-staging",
  head_sha: "5d2e9a7c1b3f4e6d8a0c2b4e6f8a1c3e5d7b9f02",
  base_branch: "main",
  is_fork: false,
  mergeable: null,
  mergeable_label: null,
  additions: 128,
  deletions: 21,
  changed_files: 4,
  commits: 2,
  files: [
    { path: "modules/rollout/plan_diff.tf", status: "added", additions: 74, deletions: 0 },
    { path: "modules/rollout/variables.tf", status: "modified", additions: 18, deletions: 6 },
    { path: ".gitlab-ci.yml", status: "modified", additions: 29, deletions: 15 },
    { path: "README.md", status: "modified", additions: 7, deletions: 0 },
  ],
  files_truncated: false,
  checks: [
    { name: "build:image", state: "passed", url: "https://gitlab.com/platform/infra/deploy-tools/-/jobs/7719201", summary: null },
    { name: "lint:tflint", state: "passed", url: "https://gitlab.com/platform/infra/deploy-tools/-/jobs/7719202", summary: null },
    { name: "test:unit", state: "passed", url: "https://gitlab.com/platform/infra/deploy-tools/-/jobs/7719203", summary: null },
    { name: "plan:staging", state: "running", url: "https://gitlab.com/platform/infra/deploy-tools/-/jobs/7719204", summary: null },
    { name: "plan:production", state: "queued", url: null, summary: null },
    { name: "deploy:review", state: "skipped", url: null, summary: null },
  ],
  reviews: [],
  profile_id: null,
  profile_name: "Platform GitLab",
  revision: 1,
  fetched_at: T0 + 20 * MIN,
};

export const FORGEJO_MERGED = {
  schema: 1,
  kind: "pull_request",
  forge: "forgejo",
  forge_name: "Forgejo",
  host: "git.northwind.example",
  repo: "tools/pillbox",
  number: 88,
  title: "Cache: evict stale thumbnails on startup",
  url: "https://git.northwind.example/tools/pillbox/pulls/88",
  state: "merged",
  author: "ines",
  head_branch: "fix/thumb-evict",
  head_sha: "a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6",
  base_branch: "main",
  is_fork: true,
  mergeable: null,
  mergeable_label: null,
  additions: 58,
  deletions: 13,
  changed_files: 3,
  commits: 1,
  files: [
    { path: "src/cache/thumbs.go", status: "modified", additions: 41, deletions: 9 },
    { path: "src/cache/thumbs_test.go", status: "modified", additions: 15, deletions: 4 },
    { path: "CHANGELOG.md", status: "modified", additions: 2, deletions: 0 },
  ],
  files_truncated: false,
  checks: [
    { name: "test (go 1.23)", state: "passed", url: "https://git.northwind.example/tools/pillbox/actions/runs/412", summary: null },
    { name: "vet", state: "passed", url: "https://git.northwind.example/tools/pillbox/actions/runs/412", summary: null },
  ],
  reviews: [
    { author: "hugo-m", verdict: "commented", at: T0 - 300 * MIN },
    { author: "rafa", verdict: "approved", at: T0 - 200 * MIN },
  ],
  profile_id: null,
  profile_name: null,
  revision: 1,
  fetched_at: T0 - 100 * MIN,
};

/** The deliverable's name as the hub writes it: `<repo><ref> <title>`, at most 120 characters. */
export function nameOf(s) {
  return `${s.repo}${s.forge === "gitlab" ? "!" : "#"}${s.number} ${s.title}`.slice(0, 120);
}
