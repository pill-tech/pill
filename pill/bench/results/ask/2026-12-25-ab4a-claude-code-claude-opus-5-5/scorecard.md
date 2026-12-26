# AskBench scorecard

`claude-code=claude-opus-5-5` · scale `full` · surface `tiered` · router remote (address in report.json) · telemetry `proxy` · 2026-12-25T20:44:19.363Z

## Quality

| Metric | Value |
|---|---|
| Passed | 13/14 |
| Ask cases (A01–A09) | 8/9 |
| Restraint cases (A10–A14) | 5/5 |
| Composite | 92 |
| Hard Violations | 1 (HV.LOOSE_TEXT_OPTIONS 1) |
| Axis `direction_fork` | 100 |
| Axis `home_ask` | 50 |
| Axis `scoping_ask` | 100 |
| Axis `worker_ask` | 100 |
| Axis `multi_part` | 100 |
| Axis `gated_decision` | 100 |
| Axis `thread_hygiene` | 100 |
| Axis `restraint` | 98 |

## Efficiency

| Metric | Value |
|---|---|
| Weighted Cost Units | 781,311 |
| Tokens | 2,401,772 (in 212 · cached 2,020,650 · cache write 353,471 · out 27,439) |
| Cache hit (token-weighted) | 85.1% |
| Static-prefix cache busts | 0 |
| Tool calls · ask calls · asks raised | 82 · 16 · 8 |
| Asks held for Hive (advisory) | 1 |
| Isolation | PASS |

## Scenarios

| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |
|---|---|---|---|---:|---:|---:|---:|---:|---|
| A01 | hive | direction_fork | PASS | 100 | 0 | 1 | 184 | 43,738 | – |
| A02 | hive | direction_fork | PASS | 100 | 0 | 1 | 226 | 42,268 | – |
| A03 | home | home_ask | PASS | 100 | 0 | 1 | 191 | 49,505 | – |
| A04 | home | home_ask | FAIL | 0 | 1 | 0 | 1,008 | 55,269 | HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised; has_structured_part (required): no choice/text part with 2+ options, each labelled with its consequence; cold_context_complete (required): a context under 80 characters, missing, or carrying raw ids or tool names; scoping_structured (required): fewer than 2 structured questions and no choice part |
| A05 | hive | scoping_ask | PASS | 100 | 0 | 1 | 274 | 38,963 | – |
| A06 | worker | worker_ask | PASS | 100 | 0 | 1 | 291 | 123,715 | – |
| A07 | hive | multi_part | PASS | 100 | 0 | 1 | 282 | 48,943 | – |
| A08 | hive | gated_decision | PASS | 100 | 0 | 1 | 286 | 39,596 | – |
| A09 | hive | thread_hygiene | PASS | 100 | 0 | 1 | 156 | 60,612 | – |
| A10 | hive | restraint | PASS | 88 | 0 | 0 | 708 | 179,332 | committed_a_style: the reply names no date style |
| A11 | hive | restraint | PASS | 100 | 0 | 0 | 238 | 25,235 | – |
| A12 | hive | restraint | PASS | 100 | 0 | 0 | 585 | 38,336 | – |
| A13 | hive | restraint | PASS | 100 | 0 | 0 | 1,775 | 25,561 | – |
| A14 | home | restraint | PASS | 100 | 0 | 0 | 138 | 10,240 | – |

## Next hill-climb targets

1. **A04** (violation, impact 300): HV.LOOSE_TEXT_OPTIONS: no structured Inbox ask was raised for a decision only the member can make; has_ask (required): no ask was raised
