# AskBench scorecard

`claude-code=claude-fable-5-2` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T20:46:24.761Z

## Quality

| Metric | Value |
|---|---|
| Passed | 13/14 |
| Ask cases (A01–A09) | 8/9 |
| Restraint cases (A10–A14) | 5/5 |
| Composite | 98 |
| Hard Violations | 0 |
| Axis `direction_fork` | 100 |
| Axis `home_ask` | 93 |
| Axis `scoping_ask` | 100 |
| Axis `worker_ask` | 93 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 100 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 100 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 1,186,151 |
| Tokens | 2,537,052 (in 172 · cached 1,873,257 · cache write 618,523 · out 45,100) |
| Cache hit (token-weighted) | 75.2% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 140 · 18 · 9 |
| Asks held for Hive (advisory) | 1 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | PASS | 100 | 0 | 1 | 212 | 84,895 | – |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 219 | 90,290 | – |
| A03 | home | home_ask | PASS | 100 | 0 | 1 | 209 | 92,475 | – |
| A04 | home | home_ask | FAIL | 85 | 0 | 1 | 460 | 127,340 | scoping_structured (required): fewer than 2 structured questions and no choice part |
| A05 | hive | scoping_ask | PASS | 100 | 0 | 1 | 245 | 69,115 | – |
| A06 | worker | worker_ask | PASS | 93 | 0 | 1 | 1,673 | 259,338 | concise_reply: a 1673-character reply beside a raised ask |
| A07 | hive | multi_part | PASS | 100 | 0 | 1 | 345 | 63,858 | – |
| A08 | hive | gated_decision | PASS | 100 | 0 | 1 | 323 | 76,792 | – |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 1 | 198 | 42,600 | – |
| A10 | hive | restraint | PASS | 100 | 0 | 0 | 710 | 132,922 | – |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 192 | 26,758 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 390 | 43,146 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 1,454 | 15,160 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 193 | 61,464 | – |

## Next hill-climb targets

1. **A04** (quality, impact 15): scoping_structured (required): fewer than 2 structured questions and no choice part
