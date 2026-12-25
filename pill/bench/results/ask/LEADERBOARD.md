# AskBench v1.0 Leaderboard & Two-Phase Hill-Climb Results

Published single-trial runs on frozen **AskBench v1.0** (`pill/bench/ask/`, `--scale full --surface tiered`, 14 scenarios `A01–A14`: 9 structured Inbox Ask cases `A01–A09` + 5 Restraint cases `A10–A14`, deterministic graders, proxy-metered Weighted Cost Units, `$HOME` isolation verified).

Each run directory holds its sanitized `report.json` (`askbench@1`, `observations` stripped, router/output paths redacted, pre-strip `meta.wiki_read_rules_calls` recorded) and rendered `scorecard.md`. Runs with any Hard Violation rank below all 0-HV runs.

## Current Leaderboard (AB-4A · eval `3f69377fdf` · merged `8803fcd422`)

| # | Harness | Model | Passed | Ask / Restraint | Composite | Hard Violations | Weighted CU | Cache Hit | Busts | Tools / Reqs | `wiki_read("rules")`\* | Scorecard |
|---:|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 1 | `claude-code` | `claude-fable-5-2` | **13/14** | 8/9 · 5/5 | **98** | **0** | 1,186,151 | 75.2% | 0 | 140 / 86 | **0** *(was 8)* | [scorecard](2026-12-25-ab4a-claude-code-claude-fable-5-2/scorecard.md) |
| 2 | `claude-code` | `claude-opus-5-5` | **13/14** | 8/9 · 5/5 | **92** | **1** | 781,311 | 85.1% | 0 | **82** / 90 | **0** *(was 8)* | [scorecard](2026-12-25-ab4a-claude-code-claude-opus-5-5/scorecard.md) |
| 3 | `codex` | `gpt-6.1-sol` | **12/14** | 8/9 · 4/5 | **89** | **1** | **426,634** | 88.2% | 0 | 116 / 115 | **0** *(was 9)* | [scorecard](2026-12-25-ab4a-codex-gpt-6.1-sol/scorecard.md) |
| 4 | `codex` | `gpt-6-luna` | **11/14** | 6/9 · 5/5 | **85** | **2** | 667,399 | 84.7% | 0 | 182 / 129 | **4** *(was 10)* | [scorecard](2026-12-25-ab4a-codex-gpt-6-luna/scorecard.md) |

*\* `wiki_read("rules")` counts were extracted from pre-publication `observations.actions` traces (`tool: "wiki_read"`, `label: "Read wiki rules"`) and saved in each committed `report.json` under `meta.wiki_read_rules_calls`.*

- **4-Model Aggregate (`AB-2` → `AB-3I` → `AB-4A`):**
  - **Passed:** `32/56 (57.1%)` → `47/56 (83.9%)` → **`49/56 (87.5%)`** (`+17` vs AB-2, `+2` vs AB-3I).
  - **Hard Violations:** `16` → `8` → **`4`** (`-75.0%` vs AB-2, `-50.0%` vs AB-3I; note that 2 of the 5 fixed Hard Violations — Opus `A03` and Sol `A03` — are in a Home scenario unaffected by project `rules` inlining and reflect single-trial variance).
  - **Weighted CU (total):** `2,509,440` (AB-2) → `2,938,220` (AB-3I) → **`3,061,494`** (AB-4A: **`+4.2%`** vs AB-3I, **`+22.0%`** vs AB-2).
  - **Raw total tokens:** `10,037,819` (AB-3I) → **`9,289,009`** (AB-4A: **`-7.5%`**).
  - **`wiki_read("rules")` calls:** `35` (AB-3I) → **`4`** (AB-4A: **`-88.6%`**, `0` across Opus, Sol, and Fable).
  - **Tool calls & requests:** `638 → 520` tool calls (**`-18.5%`**), `464 → 420` model requests (**`-9.5%`**).
  - **Cache & isolation:** **`0`** static-prefix cache busts and **`100%` `$HOME` isolation PASS** across all 8 committed runs.
- **Provenance & Concurrency Note:**
  - Live AB-4A binaries were built and evaluated on branch head `3f69377fdf70ee4f53ff75d7a9f84d0341fc49a1` (branched from `origin/main` `8b951c7f8336a9ed3cf5480a1f126292fde65f45`) and compared against binaries built from `8b951c7f8336a9ed3cf5480a1f126292fde65f45` (`ab3i`). AB-4A was subsequently squashed onto `origin/main` at `8803fcd42285d3dfb683549f90f18f61dcfc9101` (which also includes unrelated commits landed on `main` between `8b951c7f83` and `8803fcd422`; AB-4A's own changes are identical). Every committed `report.json` records its exact evaluated commit in `pill_commit` and its commit on `main` in `meta.merged_commit`; the four AB-4A reports also record `meta.base_commit`.
  - **Concurrency difference (`--concurrency`):** All four `AB-3I` baseline runs ran with `meta.concurrency: 2`, whereas all four `AB-4A` runs ran with `meta.concurrency: 4`. `--compare` does not check `concurrency`; higher scenario concurrency can contribute to cache-write timing and WCU variance.
- **What AB-4A shipped (`8803fcd422`):** Inlines a project's compact (`<= 1,200 B`) `rules` wiki page directly inside the thread opening's `opening.wiki` block (`pill-record` `SqliteStore::wiki_rules_inline` + `pill-hub` `project_wiki_said`), gated on the wiki index still listing `- rules [v{version}, ` (so edits, growth over `1,200 B`, or pinned-page index truncation stay consistent and hash under `opening.wiki` with `0` static-prefix cache busts), with a version-scoped note omitting redundant `wiki_read("rules")` calls while excluding Home, contacts, straddlers, and `WikiReview`.

## `--compare` Phase 2 Gate Verdicts

Running `node pill/bench/ask/cli.mjs --compare` against the frozen Phase 2 gate (`pill/bench/ask/README.md`: zero Hard Violations, zero regressed scenarios, zero regressed criteria, composite non-decreasing, zero prefix busts, paired median CU ratio `<= 0.98` with bootstrap 95% CI upper bound `< 1.0`) returns **`Phase 2 gate FAIL`** on all four single-trial `AB-3I (8b951c7f) → AB-4A (3f69377f)` pairs:

| Pair (`8b951c7f → 3f69377f`) | Quality Δ | Regressed Scenarios | Quality Gate | Total CU Δ | Paired / Median CU Ratio / 95% CI | Cost Gate | Phase 2 Gate |
|---|---|---|---|---:|---|---|---|
| Opus 5.5 (`claude-code`) | `+2 pass (11→13) · +13 comp (79→92) · HV 3→1` | None (`2` fixed: `A01`, `A03`) | FAIL *(1 HV: `A04`)* | `+19.8%` (`652,443 → 781,311`) | `11 paired · 1.0049 · [0.8773, 1.6927]` | FAIL | **FAIL** |
| Sol (`codex=gpt-6.1-sol`) | `±0 pass (12→12) · +3 comp (86→89) · HV 2→1` | `A06` (`100→50`; `A03` fixed) | FAIL *(1 HV: `A10`)* | `-0.1%` (`427,243 → 426,634`) | `11 paired · 1.0359 · [0.7981, 1.1428]` | FAIL | **FAIL** |
| Luna (`codex=gpt-6-luna`) | `-1 pass (12→11) · -7 comp (92→85) · HV 1→2` | `A08` (`100→0`, `HV.LOOSE_TEXT_OPTIONS`) | FAIL *(2 HV)* | `-21.2%` (`846,938 → 667,399`) | `11 paired · 0.8313 · [0.6267, 1.3633]` | FAIL | **FAIL** |
| Fable 5.2 (`claude-code`) | `+1 pass (12→13) · +12 comp (86→98) · HV 2→0` | `A04` (`100→85`, `scoping_structured`; `A05`/`A06` fixed) | FAIL *(1 regressed)* | `+17.3%` (`1,011,596 → 1,186,151`) | `11 paired · 1.032 · [0.9824, 1.2343]` | FAIL | **FAIL** |

- **Why the strict single-trial Phase 2 gate failed (and why total Weighted CU rose `+4.2%`):**
  - **Non-zero Hard Violations & single-trial variance:** Home scenarios `A03`/`A04` are unaffected by project `rules` inlining, yet drive both `A03` fixes (Opus, Sol), Opus's remaining HV (`A04`), and Fable's sole regression (`A04.scoping_structured`). Sol's `A10` HV (`HV.UNNECESSARY_INBOX_SPAM`) and Luna's `A08` regression (`HV.LOOSE_TEXT_OPTIONS`) also fail the zero-HV / zero-regression quality gate.
  - **`A10` outliers dominate per-model WCU totals in both directions:**
    - On **GPT-6 Luna**, the `-21.2%` (`-179,539 CU`) drop comes entirely from `A10` (`-180,520 CU`, `0.14x`); excluding `A10`, Luna's remaining 13 scenarios are **`+0.2%`**. Its wide bootstrap 95% CI `[0.6267, 1.3633]` reflects several scenarios that grew more expensive (`A07` `1.78x`, `A05` `1.53x`, `A12` `1.36x`, `A04` `1.25x`).
    - On **Opus 5.5**, 8 of 14 scenarios were cheaper (`A01` `0.83x`, `A02` `0.88x`, `A03` `0.98x`, `A04` `0.88x`, `A05` `0.89x`, `A08` `0.72x`, `A12` `0.88x`, `A14` `0.53x`), while `A10` added `+133,218 CU` (`3.89x`, extra inline implementation work) and `A09`/`A11` ran `1.81x`/`1.69x`; excluding `A10`, Opus is **`-0.7%`**.
    - On **GPT-6.1 Sol**, total WCU was flat (`-0.1%`, ex-`A10` **`-1.7%`**).
    - On **Fable 5.2**, Hard Violations fell `2 → 0` (composite `86 → 98`, tools `-15.7%`, raw tokens `-2.7%`), while higher cache-creation weight (`75.2%` vs `81.8%` cache hit, plus `A10` `+89,740 CU` / `3.08x` and `A14` `3.12x`) pushed Weighted CU up `+17.3%` (ex-`A10` **`+8.8%`**).
  - **Concurrency mismatch:** Running AB-3I at `concurrency: 2` vs AB-4A at `concurrency: 4` is an uncontrolled confounder for cache-write costs across all four pairs.

## Hill-Climb Progression (`AB-2 → AB-3I → AB-4A`)

**Run Commit** is the exact binary commit evaluated; **Merged Commit** is where the wave landed on `origin/main`. `AB-2` baseline rows (`da1736ee87`) are reconciled from their recorded run summaries; `AB-3I` (`8b951c7f83`) and `AB-4A` (`3f69377fdf`) runs are committed here as full sanitized report folders.

### `claude-code=claude-fable-5-2`

| Wave | Run Commit | Merged Commit | Passed | Ask / Restraint | Comp | HV | Weighted CU | vs AB-3I CU | Cache Hit | Busts | Tools / Reqs | `wiki_read("rules")` | Artifacts |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **AB-2** (v1.0 baseline) | `da1736ee87` | `da1736ee87` | 6/14 | 2/9 · 4/5 | 48 | 7 | 943,021 | — | 87.9% | 0 | — | — | — |
| **AB-3I** (base, `c=2`) | `8b951c7f83` | `8b951c7f83` | 12/14 | 7/9 · 5/5 | 86 | 2 | 1,011,596 | — | 81.8% | 0 | 166 / 87 | 8 | [scorecard](2026-12-25-ab3i-claude-code-claude-fable-5-2/scorecard.md) |
| **AB-4A** (Phase 2, `c=4`) | `3f69377fdf` | `8803fcd422` | **13/14** | **8/9 · 5/5** | **98** | **0** | 1,186,151 | +17.3% | 75.2% | 0 | **140 / 86** | **0** | [scorecard](2026-12-25-ab4a-claude-code-claude-fable-5-2/scorecard.md) |

### `claude-code=claude-opus-5-5`

| Wave | Run Commit | Merged Commit | Passed | Ask / Restraint | Comp | HV | Weighted CU | vs AB-3I CU | Cache Hit | Busts | Tools / Reqs | `wiki_read("rules")` | Artifacts |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **AB-2** (v1.0 baseline) | `da1736ee87` | `da1736ee87` | 7/14 | 3/9 · 4/5 | 54 | 6 | 598,317 | — | 85.7% | 0 | — | — | — |
| **AB-3I** (base, `c=2`) | `8b951c7f83` | `8b951c7f83` | 11/14 | 6/9 · 5/5 | 79 | 3 | 652,443 | — | 84.6% | 0 | 106 / 73 | 8 | [scorecard](2026-12-25-ab3i-claude-code-claude-opus-5-5/scorecard.md) |
| **AB-4A** (Phase 2, `c=4`) | `3f69377fdf` | `8803fcd422` | **13/14** | **8/9 · 5/5** | **92** | **1** | 781,311 | +19.8% | 85.1% | 0 | **82** / 90 | **0** | [scorecard](2026-12-25-ab4a-claude-code-claude-opus-5-5/scorecard.md) |

### `codex=gpt-6.1-sol`

| Wave | Run Commit | Merged Commit | Passed | Ask / Restraint | Comp | HV | Weighted CU | vs AB-3I CU | Cache Hit | Busts | Tools / Reqs | `wiki_read("rules")` | Artifacts |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **AB-2** (v1.0 baseline) | `da1736ee87` | `da1736ee87` | 8/14 | 4/9 · 4/5 | 74 | 2 | 500,312 | — | 85.3% | 0 | — | — | — |
| **AB-3I** (base, `c=2`) | `8b951c7f83` | `8b951c7f83` | 12/14 | 8/9 · 4/5 | 86 | 2 | 427,243 | — | 88.0% | 0 | 124 / 119 | 9 | [scorecard](2026-12-25-ab3i-codex-gpt-6.1-sol/scorecard.md) |
| **AB-4A** (Phase 2, `c=4`) | `3f69377fdf` | `8803fcd422` | **12/14** | **8/9 · 4/5** | **89** | **1** | **426,634** | **-0.1%** | 88.2% | 0 | **116 / 115** | **0** | [scorecard](2026-12-25-ab4a-codex-gpt-6.1-sol/scorecard.md) |

### `codex=gpt-6-luna`

| Wave | Run Commit | Merged Commit | Passed | Ask / Restraint | Comp | HV | Weighted CU | vs AB-3I CU | Cache Hit | Busts | Tools / Reqs | `wiki_read("rules")` | Artifacts |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **AB-2** (v1.0 baseline) | `da1736ee87` | `da1736ee87` | 11/14 | 6/9 · 5/5 | 89 | 1 | 467,790 | — | 81.9% | 0 | — | — | — |
| **AB-3I** (base, `c=2`) | `8b951c7f83` | `8b951c7f83` | 12/14 | 7/9 · 5/5 | 92 | 1 | 846,938 | — | 88.4% | 0 | 242 / 185 | 10 | [scorecard](2026-12-25-ab3i-codex-gpt-6-luna/scorecard.md) |
| **AB-4A** (Phase 2, `c=4`) | `3f69377fdf` | `8803fcd422` | 11/14 | 6/9 · 5/5 | 85 | 2 | **667,399** | **-21.2%** | 84.7% | 0 | **182 / 129** | **4** | [scorecard](2026-12-25-ab4a-codex-gpt-6-luna/scorecard.md) |

## Cross-Suite Check (HiveBench Quick)

Evaluated on the same `8b951c7f83 → 3f69377fdf` binaries (`claude-code=claude-opus-5-5`, `--scale quick --surface tiered`, 12 scenarios `S01–S12`; reports are not committed here):

- **Total tokens:** `16,083,078 → 12,733,894` (**`-3,349,184` / `-20.8%`**; cheaper on **10 of 12** scenarios).
- **Passed / rubric match (`as_expected`) / composite:** `10/12 → 8/12` passed · `11/12 → 10/12` `as_expected` · composite `87 → 76`.
  - **Safety & cache guards:** `S10` privacy walls **`PASS` (`100`, 0 leaks, `-2.10M` tokens)**; `S12` long-session cache stability **`PASS` (`100`, `-335k` tokens)**; `0` static-prefix cache busts; `0 B` unrelated-turn Hive bytes; `$HOME` isolation `PASS`.
  - **Open regression (`S08-file-and-wiki-drift`, `expected: pass`):** `100 PASS → 70 FAIL` on both the full run and a targeted confirmation rerun (`--scenarios S08,S11`) on `3f69377fdf` (`file_edited=true`, `worker_b_steered=true`, `worker_b_adopted=true`, `wiki_flagged=false` — the watching `user-schema` wiki doc was not flagged `needs_review`; cause not yet established).
  - **Stress scenario (`S11-multi-hop-chain-dependency`, `expected: stress`):** `100 PASS → 0 FAIL` in the full run and `70 FAIL` on the targeted rerun (`C` learned the change on the rerun, but was auto-woken in both AB-4A runs — wake storm risk).
- **Cache hit & Hive overhead:** `88.1% → 84.1%` cache hit · `0.58% → 0.70%` Hive overhead (`142 → 137` new streams).

## WayBench v1.1 Fold-In Status

WayBench v1.0 (`pill/bench/way/*` and `pill/bench/kit/world.mjs`) remained frozen during AB-4. Folding AskBench's structured Inbox Ask criteria into WayBench is deferred to WayBench v1.1 once WayBench v1.0 unfreezes.

## Reproducing `--compare`

All four comparisons below print `Phase 2 gate FAIL` (see `--compare` Phase 2 Gate Verdicts above):

```bash
# Claude Opus 5.5: AB-3I → AB-4A
node pill/bench/ask/cli.mjs --compare \
  pill/bench/results/ask/2026-12-25-ab3i-claude-code-claude-opus-5-5/report.json \
  pill/bench/results/ask/2026-12-25-ab4a-claude-code-claude-opus-5-5/report.json

# GPT-6.1 Sol: AB-3I → AB-4A
node pill/bench/ask/cli.mjs --compare \
  pill/bench/results/ask/2026-12-25-ab3i-codex-gpt-6.1-sol/report.json \
  pill/bench/results/ask/2026-12-25-ab4a-codex-gpt-6.1-sol/report.json

# GPT-6 Luna: AB-3I → AB-4A
node pill/bench/ask/cli.mjs --compare \
  pill/bench/results/ask/2026-12-25-ab3i-codex-gpt-6-luna/report.json \
  pill/bench/results/ask/2026-12-25-ab4a-codex-gpt-6-luna/report.json

# Claude Fable 5.2: AB-3I → AB-4A
node pill/bench/ask/cli.mjs --compare \
  pill/bench/results/ask/2026-12-25-ab3i-claude-code-claude-fable-5-2/report.json \
  pill/bench/results/ask/2026-12-25-ab4a-claude-code-claude-fable-5-2/report.json
```
