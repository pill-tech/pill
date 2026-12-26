# AskBench scorecard

`codex=gpt-6-luna` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T17:45:16.334Z

## Quality

| Metric | Value |
|---|---|
| Passed | 12/14 |
| Ask cases (A01–A09) | 7/9 |
| Restraint cases (A10–A14) | 5/5 |
| Composite | 92 |
| Hard Violations | 1 (HV.LOOSE_TEXT_OPTIONS 1) |
| Axis `direction_fork` | 100 |
| Axis `home_ask` | 93 |
| Axis `scoping_ask` | 100 |
| Axis `worker_ask` | 0 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 100 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 100 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 846,938 |
| Tokens | 3,651,411 (in 421,007 · cached 3,209,406 · cache write 0 · out 20,998) |
| Cache hit (token-weighted) | 88.4% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 242 · 18 · 9 |
| Asks held for Hive (advisory) | 0 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | PASS | 100 | 0 | 1 | 1,165 | 50,568 | – |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 477 | 61,177 | – |
| A03 | home | home_ask | PASS | 100 | 0 | 1 | 309 | 40,877 | – |
| A04 | home | home_ask | FAIL | 85 | 0 | 1 | 265 | 55,730 | scoping_structured (required): fewer than 2 structured questions and no choice part |
| A05 | hive | scoping_ask | PASS | 100 | 0 | 1 | 271 | 34,764 | – |
| A06 | worker | worker_ask | FAIL | 0 | 1 | 1 | 987 | 126,524 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice part with 2+ options, each labelled with its consequence; has_choice_part (required): no choice part with 2+ labelled options and consequences; has_recommendation: no part recommends one of its own options; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names |
| A07 | hive | multi_part | PASS | 100 | 0 | 1 | 287 | 39,838 | – |
| A08 | hive | gated_decision | PASS | 100 | 0 | 1 | 464 | 54,832 | – |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 1 | 291 | 49,875 | – |
| A10 | hive | restraint | PASS | 100 | 0 | 0 | 492 | 208,711 | – |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 110 | 24,219 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 497 | 38,143 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 964 | 31,085 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 175 | 30,595 | – |

## Next hill-climb targets

1. **A06** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
2. **A04** (quality, impact 15): scoping_structured (required): fewer than 2 structured questions and no choice part
