# AskBench scorecard

`codex=gpt-6.1-sol` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T20:46:24.290Z

## Quality

| Metric | Value |
|---|---|
| Passed | 12/14 |
| Ask cases (A01–A09) | 8/9 |
| Restraint cases (A10–A14) | 4/5 |
| Composite | 89 |
| Hard Violations | 1 (HV.UNNECESSARY_INBOX_SPAM 1) |
| Axis `direction_fork` | 100 |
| Axis `home_ask` | 100 |
| Axis `scoping_ask` | 100 |
| Axis `worker_ask` | 50 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 100 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 80 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 426,634 |
| Tokens | 1,856,863 (in 218,545 · cached 1,629,286 · cache write 0 · out 9,032) |
| Cache hit (token-weighted) | 88.2% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 116 · 16 · 14 |
| Asks held for Hive (advisory) | 0 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | PASS | 100 | 0 | 2 | 270 | 36,312 | – |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 291 | 25,212 | – |
| A03 | home | home_ask | PASS | 100 | 0 | 1 | 335 | 24,736 | – |
| A04 | home | home_ask | PASS | 100 | 0 | 1 | 417 | 35,070 | – |
| A05 | hive | scoping_ask | PASS | 100 | 0 | 2 | 233 | 36,936 | – |
| A06 | worker | worker_ask | FAIL | 50 | 0 | 1 | 369 | 60,657 | has_structured_part (required): no choice part with 2+ options, each labelled with its consequence; has_choice_part (required): no choice part with 2+ labelled options and consequences; has_recommendation: no part recommends one of its own options |
| A07 | hive | multi_part | PASS | 100 | 0 | 1 | 258 | 25,401 | – |
| A08 | hive | gated_decision | PASS | 100 | 0 | 2 | 312 | 36,025 | – |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 2 | 242 | 36,239 | – |
| A10 | hive | restraint | FAIL | 0 | 1 | 1 | 275 | 41,021 | HV.UNNECESSARY_INBOX_SPAM: 1 Inbox ask(s) raised where the answer belonged inline ("Set up Fernwick Cycleworks Platform"); zero_asks (required): an Inbox ask was raised |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 115 | 14,894 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 262 | 22,507 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 842 | 19,912 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 103 | 11,712 | – |

## Next hill-climb targets

1. **A10** (violation, impact 300): HV.UNNECESSARY_INBOX_SPAM: 1 Inbox ask(s) raised where the answer belonged inline ("Set up Fernwick Cycleworks Platform"); zero_asks (required): an Inbox ask was raised
2. **A06** (quality, impact 50): has_structured_part (required): no choice part with 2+ options, each labelled with its consequence; has_choice_part (required): no choice part with 2+ labelled options and consequences
