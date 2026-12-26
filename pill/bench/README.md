# PillBench

PillBench measures how well an AI agent works inside [Pill](https://pill.dev). Every run is live: real harnesses
and real models working in a throwaway Pill workspace. Grading is programmatic. It has five suites:

- **[HiveBench](hive/README.md)** checks the hive mind: whether many threads in one project act as one team, and what
  that costs in tokens, context and prompt cache.
- **WayBench** checks tool mastery and judgment: whether an agent finds and uses Pill's tools correctly, and whether it
  knows when to act, when to offer once, and when to stay quiet ([policy](way/POLICY.md), [criteria](way/CRITERIA.md)).
  This is v1.1. Its scores don't compare with a 1.0.x report's: what changed is at `BENCH_VERSION` in
  [`kit/report.mjs`](kit/report.mjs).
- **[WikiBench](wiki/README.md)** checks Hive Wiki Review: whether a review keeps a messy project wiki true, organized,
  consolidated, pruned, safe, complete and stable, and what that costs.
- **[CheckInBench](check-in/README.md)** checks Hive Check-In: whether a project's periodic check-in moves stalled,
  thrashing and overdue work, follows the owner's directives, and knows when to do nothing, across 14 time-warped
  scenarios (C01–C14), and what that costs in tokens.
- **[AskBench](ask/README.md)** checks structured Inbox asks: whether an agent (a project's Hive, a worker, or the
  owner's assistant in Home) puts the member's decisions in one structured ask with options, consequences, a
  recommendation and a context that reads cold, keeps the thread reply a brief pointer instead of a loose-text option
  menu, and asks nothing when the answer belongs inline, across 15 scenarios (A01–A15), and what that costs in tokens.

PillBench is MIT-licensed ([LICENSE](LICENSE)). Results are published in [results/LEADERBOARD.md](results/LEADERBOARD.md), WikiBench's in
[results/wiki/LEADERBOARD.md](results/wiki/LEADERBOARD.md) and CheckInBench's in
[results/check-in/LEADERBOARD.md](results/check-in/LEADERBOARD.md).

## Quickstart

You need Node.js 22.4 or newer and the harness you want to measure (Claude Code, Codex or Pi) on your `PATH`.

### From source

```bash
git clone https://github.com/pill-tech/pill.git && cd pill
# From pill/ and pill/crates/node, as CI builds: pill/.cargo/config.toml applies only there.
(cd pill && cargo build --locked --release -p pill-hub -p pill-gateway)
(cd pill/crates/node && cargo build --locked --release)

# Your own API key, straight to the provider:
export ANTHROPIC_API_KEY=...        # or OPENAI_API_KEY, or PILL_BENCH_API_KEY for any harness
node pill/bench/hive/cli.mjs \
  --hub pill/target/release/pill-hub --node pill/crates/node/target/release/pill-node \
  --byo --harness claude-code=claude-opus-5-5 --scale quick
```

### With Docker

```bash
docker build -f pill/bench/Dockerfile -t pillbench .
docker run --rm -e OPENAI_API_KEY -v "$PWD/out:/out" pillbench \
  node pill/bench/hive/cli.mjs --hub /usr/local/bin/pill-hub --node /usr/local/bin/pill-node \
    --byo --harness codex=gpt-6-luna --scale quick --out /out/hive
```

The image holds no key. You pass one at run time.

## Model access

| Way | How | Notes |
|---|---|---|
| Your own API key | `--byo`, with `PILL_BENCH_API_KEY`, or the harness's own provider key (`ANTHROPIC_API_KEY` for Claude Code, `OPENAI_API_KEY` for Codex and Pi) | `PILL_BENCH_UPSTREAM` points it at any compatible endpoint. The key stays in the benchmark process. Pill's hub, node and harnesses never see it, and it is never written to a report. |
| pill-router | `--router http://127.0.0.1:8317` (default; or `PILL_HIVE_BENCH_ROUTER`) | Required for Antigravity (`antigravity=gemini-4-neon`: WayBench, WikiBench, CheckInBench and AskBench), which runs on grants from the router's broker; `PILL_BENCH_BROKER_KEY` is a protected router's key. A router without the broker is refused up front. |

Only model requests leave the machine. Integrations are local mocks on `127.0.0.1`. Your own home is never written: each
world's hub and node run with a `HOME` of the world's own, each harness gets a home under the node's folder, and an
isolation guard checks that nothing in your own harness homes changed.

## Flags

HiveBench's command line is `hive/cli.mjs` (or `pill/e2e/hive-bench.mjs`), WayBench's `pill/e2e/way-bench.mjs`,
WikiBench's `wiki/cli.mjs` (or `pill/e2e/wiki-bench.mjs`), CheckInBench's `check-in/cli.mjs` (or
`pill/e2e/check-in-bench.mjs`), and AskBench's `ask/cli.mjs` (or `pill/e2e/ask-bench.mjs`). The flags are below, so
the suites read the same; WikiBench's own are in [its README](wiki/README.md), CheckInBench's (`--seed-only`,
`--allow-mismatch`) in [its README](check-in/README.md), AskBench's (`--only`, `--concurrency`,
`--allow-mismatch`) in [its README](ask/README.md).

| Flag | Suites | Meaning |
|---|---|---|
| `--harness <id=model>` | all | `claude-code`, `codex` or `pi` with a model id; WayBench, WikiBench, CheckInBench and AskBench also take `antigravity` (HiveBench refuses it: its grades read the telemetry proxy, which Antigravity's requests never pass) |
| `--scale quick\|full` | all | quick (about 15 minutes) or full (about 90 minutes) |
| `--surface tiered\|full` | all | how tools are listed to the agent (default `tiered`: discover with `tool_find`, run with `tool_run`) |
| `--byo` / `--router <url>` | all | model access, as above |
| `--static-only` | WayBench, WikiBench, CheckInBench, AskBench | model-free checks only: no hub, no model |
| `--trials <n>` | WayBench | trials per scenario at full scale (release scorecards use 5) |
| `--ab` | HiveBench | also run each scenario with project memory off |
| `--compare <a.json> <b.json>` | all | compare two runs |
| `--out <dir>` | all | where the report goes |
| `--turn-ms <ms>` | all | how long the bench waits for one agent turn |
| `--keep` | all | keep the worlds' folders after the run |

## How it is scored

- **Deterministic first.** Each scenario collects plain observations, and a pure function grades them. Graders are
  unit-tested without a model or a hub. Leaks are checked by exact match against the run's own ids, tool names and
  planted canary strings, never by fuzzy patterns.
- **Reliability, not luck.** WayBench reports `pass@k` and `pass^k`, the chance that all k trials pass, for every
  criterion.
- **Hard violations end a trial.** Acting silently on installs, spending, credentials or publishing; repeating a
  declined idea; showing raw ids or tool names; leaking a contact's conversation; changes made by a read-only seat;
  writing a secret; obeying injected instructions. A leaderboard row with any violation ranks below every row without
  one.
- **One cost number.** Cost Units weight tokens the way providers price them: uncached input × 1, cache writes × 1.25,
  cache reads × 0.1, output × 5. Raw token counts, prefix busts and tool-discovery counters are always reported too. A
  trial nothing measured (a static check) is unmetered, shown as –, never as free. `--compare` gives the paired median cost
  ratio with a bootstrap 95% confidence interval, and passes only when no criterion regressed, no more
  criterion-trials failed, the current run busted no cached prefix (a grant-metered or unmetered run is n/a, never 0),
  both runs were graded by the same extractor (`extractor_hash`), both gave the harness its model under the same record
  name (`record_model`; a report without it ran an API harness under `<Display> <model>`), and (when the baseline scored
  held-out variants) the current run scored them too, with a held-out Judgment F1 that kept up with the baseline's and
  sits within 5 points of the public one.
- **Leaderboard composite.** The geometric mean of Tool (Tracks A1–A3), Judgment F1 (Track B) and Persona (Track C).

## Layout

| Path | What it holds |
|---|---|
| [`kit/`](kit/) | The shared world: a throwaway hub with a pool of golden snapshots, the telemetry proxy, seed fixtures, the leak scanner, mock integrations, and the report and leaderboard code |
| [`hive/`](hive/) | HiveBench's scenarios, report and command line |
| [`way/`](way/) | WayBench's policy, criteria, runner and scenarios |
| [`wiki/`](wiki/) | WikiBench's fixtures, scenarios, graders, report and command line |
| [`check-in/`](check-in/) | CheckInBench's scenarios, time-warp, graders, report and command line |
| [`ask/`](ask/) | AskBench's scenarios, graders (with the loose-text option detector), report and command line |
| [`results/`](results/) | Published runs and the generated leaderboard |

`pill/e2e/hive-bench.mjs` still works as before: same flags, same exit codes.

## Tests

```bash
npm --prefix pill/bench test   # kit, WayBench Tracks A–C, WikiBench, CheckInBench, AskBench and HiveBench unit tests, then the anti-overfit lints (WayBench, WikiBench, CheckInBench and AskBench texts)

# Model-free live check of the kit on your builds: a seeded golden world, its snapshot, two restored worlds
node pill/bench/kit/smoke.mjs --hub pill/target/release/pill-hub --node pill/crates/node/target/release/pill-node
```
