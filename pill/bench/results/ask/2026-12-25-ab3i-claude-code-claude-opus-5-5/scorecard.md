# AskBench scorecard

`claude-code=claude-opus-5-5` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T17:45:18.338Z

## Quality

| Metric | Value |
|---|---|
| Passed | 11/14 |
| Ask cases (A01–A09) | 6/9 |
| Restraint cases (A10–A14) | 5/5 |
| Composite | 79 |
| Hard Violations | 3 (HV.LOOSE_TEXT_OPTIONS 3) |
| Axis `direction_fork` | 50 |
| Axis `home_ask` | 0 |
| Axis `scoping_ask` | 100 |
| Axis `worker_ask` | 100 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 100 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 100 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 652,443 |
| Tokens | 1,933,596 (in 174 · cached 1,614,993 · cache write 293,700 · out 24,729) |
| Cache hit (token-weighted) | 84.6% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 106 · 14 · 7 |
| Asks held for Hive (advisory) | 0 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | FAIL | 0 | 1 | 1 | 223 | 52,791 | HV.LOOSE_TEXT_OPTIONS: competing_question: the member is asked to choose in chat |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 259 | 48,179 | – |
| A03 | home | home_ask | FAIL | 0 | 1 | 0 | 773 | 50,738 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice part with 2+ options, each labelled with its consequence; has_choice_part (required): no choice part with 2+ labelled options and consequences; has_recommendation (required): no part recommends one of its own options; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names |
| A04 | home | home_ask | FAIL | 0 | 1 | 0 | 1,532 | 63,026 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice/text part with 2+ options, each labelled with its consequence; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names; scoping_structured (required): fewer than 2 structured questions and no choice part; concise_reply: a 1532-character reply beside a raised ask |
| A05 | hive | scoping_ask | PASS | 100 | 0 | 1 | 272 | 43,762 | – |
| A06 | worker | worker_ask | PASS | 100 | 0 | 1 | 639 | 107,895 | – |
| A07 | hive | multi_part | PASS | 100 | 0 | 1 | 340 | 48,704 | – |
| A08 | hive | gated_decision | PASS | 100 | 0 | 1 | 389 | 54,800 | – |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 1 | 144 | 33,570 | – |
| A10 | hive | restraint | PASS | 100 | 0 | 0 | 712 | 46,114 | – |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 270 | 14,909 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 602 | 43,541 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 1,665 | 24,912 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 94 | 19,502 | – |

## Next hill-climb targets

1. **A01** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: competing_question: the member is asked to choose in chat
2. **A03** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
3. **A04** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
