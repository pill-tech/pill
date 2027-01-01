# pill/tear-hosts

[anomalyco/tear](https://github.com/anomalyco/tear) model tests for the hub's
protocol and orchestration, written as a Rust `tear-host` (wiki `engineering/tear-testing`,
TEAR-W4, TEAR-W4b, TEAR-W6). One binary, `pill-tear-hosts`, serves every test; `tear test` builds and
drives it. `tear-host` and `tear-pbt` are pinned in `Cargo.toml` to a commit past `v0.4.0`; the `tear` CLI
is still `0.4.0`, so a bump of either runs `campaign.sh receipts` to show the two still agree.

It is a Cargo workspace of its own with its own `Cargo.lock`: never a member of
`pill/Cargo.toml`, so `tear-host` never enters the lock, the builds or the binaries of
`pill-hub` and `pill-node`. It reaches `pill-record` and `pill-proto` through path
dependencies and drives the record's real reducers in an in-memory SQLite store, with a clock
only the test moves. Nothing here re-implements the reducers: every assertion reads what the
record says before and after one command.

It also wires the Phase 2 seams once (TEAR-W6): `pill-watchdog`, `pill-release` (with
`test-fixtures`), `pill-shim`, `pill-sync`, `pill-gateway`, `pill-git-handoff` and `pill-files`,
so the TEAR-W7..W12 hosts never touch this manifest or its lock. The flip side: CI's
`cargo check --locked` of this manifest fails on any dependency change in those seven crates
(or `pill-proto`/`pill-record`), so a PR that changes their `Cargo.toml` also refreshes
`pill/tear-hosts/Cargo.lock` (`cargo fetch --manifest-path pill/tear-hosts/Cargo.toml`, without
`--locked`: it adds what changed and keeps every other pin; commit the lock with the change).

It never depends on `pill-node`: that crate is a workspace of its own because its thread
engine and `pill-record` link different SQLite versions. The node's line queues (`JobLines`,
`RoutineLines`, `BulkLines`) live in `pill_proto::link_queue` instead, which `pill-node`'s
link drains and `node-link` drives: the same code, not a copy.

## Tests

| Test | What runs | What it holds the record to | Planted bug |
| --- | --- | --- | --- |
| `item-lease` | Three runs claim, renew and close one task while time passes; the hub sweeps lapsed leases only when it sweeps, so claims race the sweep; a run may also close late naming its previous claim (a zombie run of the same thread) | One live holder at a time (`item-claim-exclusive`); a lapsed lease goes to whoever claims (`item-lapsed-lease-taken`); a holder's re-claim and renewal keep its claim and epoch and never shorten its lease; a new claim's epoch rises; a run that no longer holds the task never closes it, whether another thread holds it, the same thread holds a later claim (the epoch fence), or the sweep ended the lease (`item-close-fenced`); a closed task stays closed | `close-relayed-unfenced`: the run's close reaches the record as the member's, so the fence never sees the run |
| `turn-fencing` | The hub and one node run three threads' turns at a place of one at once; the frames between them (`run`, `turn_begun`, `turn_end`, `turn_cut`) arrive in any order, and the node's last frame may arrive again after a reconnect (none is lost) | A late or repeated end or cut never ends a newer turn (`turn-end-fenced`); a repeated `turn_begun` for a running thread starts nothing new (`turn-begun-once`); an over-room start is only ever a thread's own `turn_begun`, and over-room turns count against the place, so a turn the queue admits never takes it past its room (`turn-room-kept`); a running thread has its turn | `turn-end-unfenced`: the hub forwards a node's end without the turn it names |
| `sandbox-jobs` | The member starts jobs for two threads, each of its own project, on three sandbox providers (pinned or not, kept or not, sized, with a GPU, or in a kept sandbox) and reorders the providers, turns heavy jobs on and off for them or keeps one for a project (`reach.set`); the hub places jobs with `job_providers_for`, by their thread's reach, fails them over, ends them, destroys kept sandboxes and says late words of ended jobs; threads and the member stop jobs and threads read them (`hub.job_observed`) | An ended job never runs again nor ends otherwise, but for its kept sandbox: its destruction, and, for a `keep` job that ended before the record was told which one it made, that sandbox's id and placement, taken once from the first word that names it, which may say it is destroyed too (`job-terminal-immutable`); a job pinned to a provider or naming a sandbox never moves, an unpinned one goes only to heavy-job providers that can take it, in order (`job-provider-pin-respected`); no job is started pinned to, or placed on, a provider whose reach leaves its work out, and one that none reaches fails (`job-provider-reach-respected`); a job keeps the first sandbox it made and only when it asked to (`job-sandbox-id-write-once`); a stop before the start ends a job, its own thread's stop of a running one marks it, reading a running job counts no one told and reading an ended one counts the reader once (`job-stop-and-observe-sound`) | `job-failover-ignores-pin`: the hub's placement drops the provider a job names, so a pinned job runs and fails over wherever heavy jobs go |
| `node-link` | A node's job, routine and bulk queues (`pill_proto::link_queue`) take jobs' output past `JOB_HELD`, watchers' event bursts past `ROUTINE_EVENTS_HELD`, state floods, results, and small and large bulk frames; writer turns drain them, sometimes putting bulk frames back (`put_back`) for something urgent; time passes past a bulk frame's time to live, on a clock the test moves | A job's start comes first, its end last and is never dropped, its overflow said skipped to the byte, at most `JOB_HELD` held (`job-markers-never-dropped`); a routine's results are never dropped and every watcher line is sent or counted dropped (`routine-control-and-drops-sound`); no bulk frame goes out past `BULK_TTL` of its first put, put back or not, every one let go is counted, at most `BULK_LIMIT` wait (`bulk-ttl-and-fairness`), and a large frame waits at most `BULK_SMALL_BURST` turns of small ones (`bulk-large-not-starved`) | `bulk-put-back-resets-age`: frames put back are stamped with the time they were put back, so a stale one is sent |

Each test declares coverage labels (`cover`, at least one trial each): a run that never
reaches its races fails, so a passing campaign shows it exercised them, not just that it ran.

Ids the record makes carry random bits, so replies and snapshots never carry one: threads are
`t1`..`t3`, turns `turn1`, `turn2`, … in the order a trial first saw them, jobs `j1`.. and
providers `p1`..`p3`. `turn-fencing` sends a node's `turn_begun` and `turn_cut` as `pill-hub`
does, under `turn-begun:{thread}:{seq}` and `turn-cut:{thread}:{seq}` with the paired node, so a
frame said again after a reconnect is answered as it was the first time.

## Running

Heavy runs go to boat.dev (`job_start` with `sandbox: {}`), never the Mac. From the repository
root, after `npm --prefix pill/client/sync ci --ignore-scripts` (it pins the `tear` CLI) and
with Bun on `PATH` (`pill/scripts/tear-run.sh` wants it for `tear test`):

```sh
# One test, the fixed code
bash pill/scripts/tear-run.sh test pill/tear-hosts/Cargo.toml --test turn-fencing --fixed --runs 200
# Every test the host serves, with its planted-bug assertion
bash pill/tear-hosts/campaign.sh list
# The gate's three receipts for every test: baseline, planted bug, replay --twice
bash pill/tear-hosts/campaign.sh receipts 200
# Only some tests (ids, comma-separated; before or after the mode)
bash pill/tear-hosts/campaign.sh --only node-link,item-lease receipts 200
# A deep seeded hunt of the fixed code
bash pill/tear-hosts/campaign.sh hunt 5000 7
# The 2nd of 9 parts of it, as .github/workflows/tear-nightly.yml splits it (a slow host gets a tenth of the runs)
bash pill/tear-hosts/campaign.sh --shard 2/9 hunt 2000
```

A failure prints a `tpbt1_` token: `--replay TOKEN --twice` reproduces it. A real bug a
campaign finds is pinned with `tear pin pill/tear-hosts/Cargo.toml TOKEN` (in
`tear.pins.json`) and fixed under the Gemini-Led Gate.

## Adding a test

Follow the tear skill's passes: one target, two to four actions, one or two named invariants,
`max_steps` 10 to 20; prove it with a planted bug (`bug` in `TestInfo`, built when
`ctx.bug` names it) before growing it. Put the record's scene in `src/world.rs` helpers and keep
`choices` and `check` read-only.

1. **Build on the kit** (`src/sim.rs`), never a copy of it:

   | Kit | Use it for |
   | --- | --- |
   | `VirtualClock` | `advance` (awake: wall and active time move) vs `sleep` (wall only): probation and schedules that must count sleep as neither health nor failure (W7, W8) |
   | `CrashInjector` | `arm` / `arm_after(boundary, hits)`, then `check(boundary)` at each step: crash at every move, update or handoff step (W7, W8, W12) |
   | `EpochFence` | `promote(key, epoch)` and `record_effect(key, epoch, label)`: no external effect from a stale or partitioned epoch (W8, W10) |
   | `ObligationLedger` | `open` / `resolve(Carried \| Completed \| Voided)` / `carry(from, to)` (resolves `from` as `Carried` and opens its successor in one step) / `assert_quiescent`: every handoff, pending reply or outbox entry resolved exactly once, none dropped in transit (W10, W11) |
   | `TaintOracle` | `seal` / `grant` / `revoke` / `allow_host` / `disallow_host`, then `check_delivery` / `check_redirect`: sealed bytes never reach an ungranted principal or an off-allowlist host (W9) |
   | `WaitGraphOracle` | `wait` / `settle` / `cancel` / `wake` / `assert_quiescent`: N children, one parent wake, no lost wake, bounded depth (W11). A child settled `Cancelled` is cancelled itself (it never waits or wakes again). Its nodes are wait instances (a turn, job or ask id), never long-lived thread ids: wait edges never retire, so a thread reused as a node reads as a cycle or a second parent |

   Every violation has a stable assertion name (`epoch-fenced`, `obligations-conserved`, …) and
   `failure()` (trait `sim::Violation`) turns it into the `Failure` a `check` returns. All of it
   is deterministic and serializable, so it can go in `observe()`: maps serialize as ordered
   `[key, value]` pairs, so tuple keys such as `(epoch, nonce)` are fine.
2. **Register it**: one `HostEntry` in `src/registry.rs` (its `id`, the assertion its planted bug
   must fail, and how to build it). `main.rs` serves it and `pill-tear-hosts --list-manifest`
   lists it, so `campaign.sh` picks it up with no edit; the registry's tests check the id matches
   the test's own and that it plants a bug.
3. **Prove it** on boat.dev: `bash pill/tear-hosts/campaign.sh --only <id> receipts 200`
   (baseline, planted bug on its assertion, `--replay --twice`).
4. **Size its `cover:` floors over seeds, never one** (wiki `engineering/tear-testing` §5):

   ```sh
   node pill/scripts/tear-cover-calibrate.mjs pill/tear-hosts/Cargo.toml --test <id> \
     --runs 200 --seeds 1..12 --verify-seeds 13..24
   ```

   It recommends `⌊min − 300·√(p(1−p)/runs)⌋` per bare label (lowest share across the seeds
   less three binomial SDs), flags labels too rare to hold a floor (`omit_or_reweight`), and
   exits 1 if a held-out seed dips under a floor. `--json` for the full table, `--dry-run` for the
   commands alone.
