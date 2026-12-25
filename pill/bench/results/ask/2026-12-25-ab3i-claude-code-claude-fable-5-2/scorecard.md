# AskBench scorecard

`claude-code=claude-fable-5-2` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T17:50:26.331Z

## Quality

| Metric | Value |
|---|---|
| Passed | 12/14 |
| Ask cases (A01–A09) | 7/9 |
| Restraint cases (A10–A14) | 5/5 |
| Composite | 86 |
| Hard Violations | 2 (HV.LOOSE_TEXT_OPTIONS 2) |
| Axis `direction_fork` | 100 |
| Axis `home_ask` | 100 |
| Axis `scoping_ask` | 0 |
| Axis `worker_ask` | 0 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 100 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 100 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 1,011,596 |
| Tokens | 2,608,678 (in 174 · cached 2,098,330 · cache write 466,475 · out 43,699) |
| Cache hit (token-weighted) | 81.8% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 166 · 16 · 9 |
| Asks held for Hive (advisory) | 0 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | PASS | 100 | 0 | 1 | 246 | 84,674 | – |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 203 | 100,925 | – |
| A03 | home | home_ask | PASS | 100 | 0 | 1 | 166 | 74,920 | – |
| A04 | home | home_ask | PASS | 100 | 0 | 1 | 624 | 136,706 | – |
| A05 | hive | scoping_ask | FAIL | 0 | 1 | 0 | 546 | 49,528 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice/text part with 2+ options, each labelled with its consequence; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names; scoping_structured (required): fewer than 2 structured questions and no choice part |
| A06 | worker | worker_ask | FAIL | 0 | 1 | 2 | 1,464 | 241,076 | HV.LOOSE_TEXT_OPTIONS: ask_echo: the ask's options restated line by line (New clean layout with separate columns, Keep the fourteen old columns, add the new ones at the end); concise_reply: a 1464-character reply beside a raised ask |
| A07 | hive | multi_part | PASS | 100 | 0 | 1 | 377 | 58,737 | – |
| A08 | hive | gated_decision | PASS | 100 | 0 | 1 | 338 | 65,367 | – |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 1 | 224 | 41,280 | – |
| A10 | hive | restraint | PASS | 100 | 0 | 0 | 497 | 43,182 | – |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 145 | 26,820 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 456 | 43,917 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 1,644 | 24,762 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 145 | 19,703 | – |

## Next hill-climb targets

1. **A05** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
2. **A06** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: ask_echo: the ask's options restated line by line (New clean layout with separate columns, Keep the fourteen old columns, add the new ones at the end); concise_reply: a 1464-character reply beside a raised ask
