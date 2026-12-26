# PillBench results

Each published run gets its own folder here, named `<date>-<suite>-<harness>-<model>` (for example
`2026-12-20-waybench-codex-gpt-6-luna`). A folder holds:

| File | What it is |
|---|---|
| `report.json` | The versioned report (`bench_version`): the Pill commit, harness, model, surface, scale, trials, seed, extractor hash, per-criterion `pass@k` / `pass^k`, Cost Units and violations |
| `scorecard.md` | The same run, readable |

[LEADERBOARD.md](LEADERBOARD.md) is generated from every `report.json` here. Do not edit it by hand:

```bash
node pill/bench/kit/report.mjs --leaderboard
```

To compare two runs (paired median Cost Units ratio, bootstrap 95% CI):

```bash
node pill/bench/kit/report.mjs --compare <baseline>/report.json <current>/report.json
```

Published runs use `--scale full` and 5 trials, on a clean checkout of the commit in `pill_commit`.

## Suite-specific results

Some suites publish to their own folder, with their own report format and leaderboard. Those reports are kept out of
the folders above, so [LEADERBOARD.md](LEADERBOARD.md) stays WayBench's alone.

| Folder | Suite | Leaderboard |
|---|---|---|
| [`ask/`](ask/) | AskBench (`askbench@1` reports) | [ask/LEADERBOARD.md](ask/LEADERBOARD.md) |
| [`check-in/`](check-in/) | CheckInBench (`checkinbench@1` reports) | [check-in/LEADERBOARD.md](check-in/LEADERBOARD.md) |
| [`wiki/`](wiki/) | WikiBench (`wikibench@1` reports) | [wiki/LEADERBOARD.md](wiki/LEADERBOARD.md) |

Each run there has the same `report.json` and `scorecard.md`, with these differences from the WayBench runs above:

- **Single trial.** Published AskBench, CheckInBench, and WikiBench runs are one trial per scenario, not WayBench's 5. In
  CheckInBench each entry of `criteria[]` holds one trial in `trials`; in AskBench and WikiBench each entry of
  `scenarios[]` holds one graded scenario result.
- **Folder names** are `<date>-<wave>-<harness>-<model>`, with an optional run suffix (for example
  `2026-12-22-cb4-run2-claude-code-claude-opus-5-5`, `2026-12-23-wb4a-claude-code-claude-opus-5-5`, or
  `2026-12-25-ab4a-claude-code-claude-opus-5-5`), not `<date>-<suite>-<harness>-<model>`.
- **Evaluated commit.** `pill_commit` is the exact commit the run evaluated. A run made on a branch head before it
  was squashed onto `main` also records `meta.base_commit` (the `main` commit it branched from) and
  `meta.merged_commit` (where it landed on `main`, where the wave's own changes can be inspected directly), and may
  also record `meta.eval_ref` when a durable `eval/<suite>-*` branch on `origin` keeps `pill_commit` fetchable.

To compare two AskBench, CheckInBench, or WikiBench runs (quality, cost and the Phase 2 gate):

```bash
node pill/bench/ask/cli.mjs --compare <baseline>/report.json <current>/report.json
node pill/bench/check-in/cli.mjs --compare <baseline>/report.json <current>/report.json
node pill/bench/wiki/cli.mjs --compare <baseline>/report.json <current>/report.json
```
