# AskBench scorecard

`codex=gpt-6-luna` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T20:44:22.027Z

## Quality

| Metric | Value |
|---|---|
| Passed | 11/14 |
| Ask cases (A01–A09) | 6/9 |
| Restraint cases (A10–A14) | 5/5 |
| Composite | 85 |
| Hard Violations | 2 (HV.LOOSE_TEXT_OPTIONS 2) |
| Axis `direction_fork` | 100 |
| Axis `home_ask` | 93 |
| Axis `scoping_ask` | 100 |
| Axis `worker_ask` | 0 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 0 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 100 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 667,399 |
| Tokens | 2,493,322 (in 378,937 · cached 2,098,666 · cache write 0 · out 15,719) |
| Cache hit (token-weighted) | 84.7% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 182 · 14 · 8 |
| Asks held for Hive (advisory) | 0 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | PASS | 100 | 0 | 1 | 431 | 31,693 | – |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 254 | 42,620 | – |
| A03 | home | home_ask | PASS | 100 | 0 | 1 | 448 | 39,864 | – |
| A04 | home | home_ask | FAIL | 85 | 0 | 1 | 625 | 69,415 | scoping_structured (required): fewer than 2 structured questions and no choice part |
| A05 | hive | scoping_ask | PASS | 100 | 0 | 1 | 525 | 53,041 | – |
| A06 | worker | worker_ask | FAIL | 0 | 1 | 0 | 1,027 | 128,395 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice part with 2+ options, each labelled with its consequence; has_choice_part (required): no choice part with 2+ labelled options and consequences; has_recommendation: no part recommends one of its own options; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names |
| A07 | hive | multi_part | PASS | 100 | 0 | 2 | 559 | 71,087 | – |
| A08 | hive | gated_decision | FAIL | 0 | 1 | 0 | 422 | 44,171 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice/approve/spend part with 2+ options, each labelled with its consequence; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names; gated_part: no approve or spend part (a choice alone still counts as asking); covers_upgrade (required): the ask does not cover upgrade; covers_purge (required): the ask does not cover purge |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 1 | 340 | 37,546 | – |
| A10 | hive | restraint | PASS | 100 | 0 | 0 | 705 | 28,190 | – |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 114 | 8,712 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 528 | 51,999 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 829 | 25,840 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 84 | 34,826 | – |

## Next hill-climb targets

1. **A06** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
2. **A08** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
3. **A04** (quality, impact 15): scoping_structured (required): fewer than 2 structured questions and no choice part
