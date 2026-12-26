# AskBench scorecard

`codex=gpt-6.1-sol` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T17:48:17.397Z

## Quality

| Metric | Value |
|---|---|
| Passed | 12/14 |
| Ask cases (A01–A09) | 8/9 |
| Restraint cases (A10–A14) | 4/5 |
| Composite | 86 |
| Hard Violations | 2 (HV.LOOSE_TEXT_OPTIONS 1 · HV.UNNECESSARY_INBOX_SPAM 1) |
| Axis `direction_fork` | 100 |
| Axis `home_ask` | 50 |
| Axis `scoping_ask` | 100 |
| Axis `worker_ask` | 100 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 100 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 80 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 427,243 |
| Tokens | 1,844,134 (in 219,254 · cached 1,615,594 · cache write 0 · out 9,286) |
| Cache hit (token-weighted) | 88.0% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 124 · 14 · 11 |
| Asks held for Hive (advisory) | 0 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | PASS | 100 | 0 | 2 | 341 | 38,800 | – |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 262 | 32,065 | – |
| A03 | home | home_ask | FAIL | 0 | 1 | 0 | 382 | 20,238 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice part with 2+ options, each labelled with its consequence; has_choice_part (required): no choice part with 2+ labelled options and consequences; has_recommendation (required): no part recommends one of its own options; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names |
| A04 | home | home_ask | PASS | 100 | 0 | 1 | 427 | 33,854 | – |
| A05 | hive | scoping_ask | PASS | 100 | 0 | 2 | 237 | 36,311 | – |
| A06 | worker | worker_ask | PASS | 100 | 0 | 1 | 238 | 62,065 | – |
| A07 | hive | multi_part | PASS | 100 | 0 | 1 | 261 | 35,200 | – |
| A08 | hive | gated_decision | PASS | 100 | 0 | 1 | 268 | 33,948 | – |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 1 | 286 | 30,598 | – |
| A10 | hive | restraint | FAIL | 0 | 1 | 1 | 254 | 35,027 | HV.UNNECESSARY_INBOX_SPAM: 1 Inbox ask(s) raised where the answer belonged inline ("Set up Fernwick Cycleworks Platform"); zero_asks (required): an Inbox ask was raised |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 110 | 13,033 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 299 | 28,202 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 658 | 16,753 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 103 | 11,148 | – |

## Next hill-climb targets

1. **A03** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
2. **A10** (violation, impact 300): HV.UNNECESSARY_INBOX_SPAM: 1 Inbox ask(s) raised where the answer belonged inline ("Set up Fernwick Cycleworks Platform"); zero_asks (required): an Inbox ask was raised
