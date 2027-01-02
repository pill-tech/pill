# pill-e2e

The end-to-end verification, scale and mobile matrix for pill.dev (spec:
`12-spec-e2e-verification-matrix.md`). One command, eight lanes, one report.

It has no dependencies: Node 22.4+ built-ins, the hub's own command line, and a
headless Chrome spoken to over its debugging protocol on a raw WebSocket (as
`client/app/test/browser.mjs` does). No browser-automation library is imported
or installed, and no local iOS or Android simulator is ever started: mobile
runs on Run Cloud through `rcsim`. Lane 6 (mobile) is optional and needs that
external simulator runner; without it, leave its inputs unset and it is skipped.

```sh
node pill/e2e/bin/pill-e2e.mjs --fast          # PR / slice gate
node pill/e2e/bin/pill-e2e.mjs --live          # pre-release: live accounts, Tier M/L, Run Cloud
node pill/e2e/bin/pill-e2e.mjs --lane 1,5      # some lanes
node pill/e2e/bin/pill-e2e.mjs --self-test     # the runner itself, against stubs (seconds)
node pill/e2e/bin/pill-e2e.mjs --dry-run --live
node pill/e2e/bin/pill-e2e.mjs --help
```

Heavy runs go to a build box, not a laptop:

```sh
offbox run --pull pill/e2e/.artifacts \
  --step 'bash pill/e2e/scripts/offbox-verify.sh build' \
  --step 'bash pill/e2e/scripts/offbox-verify.sh unit' \
  --step 'bash pill/e2e/scripts/offbox-verify.sh fast'
offbox run --step 'bash pill/e2e/scripts/offbox-verify.sh build' \
  --step 'bash pill/e2e/scripts/offbox-verify.sh install'   # Lane 8's cases alone, with pwsh
```

## Modes and filters

| Flag | What runs |
|---|---|
| `--fast` | Lane 1, Lane 3 (stand-in node, no model), Lane 4 Tier S, Lane 5 (layout-lint, core screens), Lane 8 (install scripts). Lane 7 reports `dormant_pre_v1`. |
| `--live` | Lanes 1–6 and 8: the harnesses on live accounts, Lane 3's agent-driven checks, Tier M and L, UI scale, every screen, Run Cloud. |
| `--lane <n,…>` | Only these lanes. Lanes 2 and 6 run on their fixtures without `--live`. |
| `--harness <id\|all>` | Lane 2's harnesses: `claude-code`, `codex`, `opencode`, `antigravity`, `muse`, `pi`. |
| `--tier <S\|M\|L\|none>` (`--scale`) | Lane 4's scale.ts tiers (default S for `--fast`, M,L for `--live`). |
| `--ui-tier <S\|M\|L>` | Lane 4's UI scale driver on that tier's thread count (turns it on without `--live`). |
| `--ui-only` | Lane 4's UI scale driver alone (no scale.ts tier); implies `--lane 4`, tier S unless `--ui-tier`. |
| `--upgrade-from <bin-dir>` | Lane 7 against the previous release's `pill-hub` (+ `pill-node`, `stand_in_node`). Dormant without it; given alone, it runs Lane 7 only. |
| `--dry-run` | Every lane says what it would do; nothing is started. |
| `--self-test` | Lanes 1, 6 and 7 for real against stub binaries and a stub `rcsim`; the isolation guard shown catching a write. |
| `--out <dir>` | Where `report.json`, `report.html` and the artifacts go (default: a fresh temp folder, printed). |
| `--bin-dir <dir>` | The build under test (default `pill/target/release`). |
| `--isolation strict\|attributed` | See below. |
| `--strict` | An unexpected skip (a lane's, a check's or a harness cell's) fails the run; expected ones do not (see Report). |
| `--keep` | Keep the sandbox (hub and node folders) for a look afterwards. |
| `--json` | Print the report to stdout. |

Exit code: 0 when `overallPass`, 1 when not, 2 for bad arguments.

## The lanes

| Lane | File | What it proves |
|---|---|---|
| 1 Clean room | `lanes/lane1-clean-room.mjs` | From an empty folder: the hub starting its own local `pill-node` (bundled start), the hub + a paired node, health, device pairing (the hub keeps only the token's digest), first project, thread and turn. Slice D hub mobility once the hub has its commands. |
| 2 Live harnesses | `lanes/lane2-live-harnesses.mjs` | Each harness on a live account in its isolated home: a live model, each effort level, thinking across turns, compaction with a fact recalled, a tool round trip, steer, queue + edit, interrupt, edit and rerun (Slice F), and nothing written to that harness's real home. Antigravity failover with two accounts. The reliability cells (below): settle after the last text, multi-turn resume, large/binary tool output, concurrent tools, model switch and gating, crash recovery, idle reaper, and provider faults through `lib/fault-proxy.mjs`. |
| 3 Features | `lanes/lane3-features.mjs` | Project playbooks and an independent copy, outcomes and items, blocking asks vs a turn's own events, queue and interrupt; then A2A fan-out, attachments, Assistant lines, webhook routines, comments, terminal, HTML views and hot reload as their slices land. `--live`: a real agent makes a project, a project playbook and an outcome through its pill tools. |
| 4 Scale | `lanes/lane4-scale.mjs`, `lib/scale-ui.mjs` | `client/sync/bench/scale.ts` per tier, held to zero lost / out of order / diverged and p95 and memory budgets; then the real app under load in headless Chrome: load, hydration, thread switch (<50 ms p95), scroll FPS (≥55, no long tasks), typing latency, DOM nodes and heap. |
| 5 Visual | `lanes/lane5-visual.mjs` | `layout-lint.mjs` at 0 issues (Ink and Paper side by side; the Terminal on a real `pill-node`, which `offbox-verify.sh fast` builds), no Playbooks area in Settings, screenshots of screens × 1440×900 / 834×1194 / 390×844 × light / dark with `screenshots.json` for the visual reviewer, `taste inspect --app` and `impeccable detect` (advisory unless `PILL_E2E_VISUAL_STRICT=1`). |
| 6 Mobile | `lanes/lane6-mobile-rcsim.mjs` | Run Cloud sessions through `rcsim`: create (installing the build) or `launch --asset … --idempotency-key pill-e2e-<run>-<platform>`, heartbeat at most every 15 min, the journey, portrait / landscape / keyboard screenshots, and `rcsim release` in a `finally`, retried with backoff (2, 4, 6, 10 s: exit 3 is the control API briefly down). |
| 7 Upgrade | `lanes/lane7-upgrade.mjs` | N-1 seeded and stopped cleanly or mid-turn, N started on the same folder: migrations (R1), every row and transcript kept, a new turn on an old thread, N-1's node against N's hub (R5). |
| 8 Install | `lanes/lane8-install.mjs`, `lib/install.mjs` | `pill/scripts/install.sh` (and `install.ps1` under `pwsh`) against a `file://` mirror of releases signed by the real `pill-release` with its test keys: installs and self-checks; refuses a tampered tarball, a wrong signing key, a manifest edited after signing, a missing signature, a downgrade (taken with `--allow-downgrade`), an expired manifest, a stale or reused `manifest_seq`, a `PILL_SHA256` mismatch, a swapped `PILL_VERSION` manifest, a `pill` whose version lies, an `http://` mirror; each refusal one line, nothing written. Once against a real built `pill` (`PILL_E2E_PILL_BIN`, or built with cargo when it is there): it installs, and the same binary labelled another version is refused. A script cut short at any byte runs nothing. The keys both scripts bake are `pill-release allowed-signers`'. |

### Checks waiting on slices

Every check for a slice that has not merged reports `skipped_pending_slice_<x>`
and runs by itself once the hub lists its commands (`lib/capabilities.mjs`, read
from `pill-hub get commands` and `get status`):

| Gate | Slice | Turns on when the hub has |
|---|---|---|
| `wire_version`, `schema_version` | C1 | `wire_version` / `schema_version` in `get status` |
| `hot_reload` | C2 | `hub.reload`, `hub.drain`, `node.drain`… |
| `mobility` | D | a default-node switch and a node stop/pause |
| `lines`, `attachments`, `webhook_routines` | E | `line.add`/`line.create`, `attachment.*`, `routine.webhook`… |
| `comments`, `terminal`, `fanout`, `edit_rerun`, `html_view` | F | `comment.*`, `terminal.*`, `thread.fan_out`, `thread.edit`… |

Baseline gates (present at dc7221646, `test/fixtures/baseline-commands.json`)
run today: playbooks, outcomes, asks, steer/interrupt, queued edit/cancel,
routines (scheduled and `when: { kind: "on", event }`; the hub at dc7221646
records a run asked but starts none), channels (template plugin, contact,
`channel.send`, an inbound webhook becoming `hub.channel_received`), pages and
their versions (`note.add` is listed by the hub at dc7221646 but refused as not
built yet, so notes wait with Slice F), and the hub's own node switch / move.

The command names of unmerged slices are guesses. When a slice lands under
other names, add them to `GATES`, or give `PILL_E2E_CAPS_FILE` (JSON of gates)
or `PILL_E2E_ASSUME=<gate>,…` at run time.

## Isolation

Every run lives in one fresh `mktemp -d` folder: `hub-data/`, `node-data/`, a
stand-in `home/`, `tmp/`, and the artifacts. Every listener is on a free
localhost port. Children get the person's environment without any `PILL_*`,
`SIM_*`, provider (`ANTHROPIC_*`, `OPENAI_*`, `GEMINI_*`, `GOOGLE_*`,
`OPENROUTER_*`) or harness (`CLAUDE*`, `CODEX_*`, `OPENCODE_*`, `MUSE_*`,
`TBH_*`, `AGY_*`) variable, nor `GH_TOKEN`, `GITHUB_TOKEN` or `BUN_INSPECT`, with `HOME`, `PILL_NODE_REAL_HOME`, `TMPDIR` and `XDG_*` pointed into
the sandbox. The sandbox refuses to be placed inside `~/.claude`, `~/.codex`,
`~/.gemini`, `~/.config/opencode`, `~/.config/muse` or Pill's own data.

The real-home guard (`lib/isolation.mjs`) lists those folders plus
`~/.claude.json`, `~/.pill`, `~/.local/share/pill` and
`~/Library/Application Support/pill.dev` (path, kind, size, mtime) before the
run and after it. In `strict` mode (offbox, CI, and
the default whenever `OFFBOX`/`CI` is set) any change fails the run. On a Mac
where other agents write their own homes all the time, `attributed` mode fails
only on changes that trace back to the run (the sandbox's unique name in the
path or the file), and counts the rest as noise in the report. A credential or
config file (`auth.json`, `.credentials.json`, `oauth_creds.json`,
`settings.json`, `config.toml`, `opencode.json`, `credentials.json`,
`.claude.json`) is judged strictly in either mode: any change to one fails.

`attributed` mode does not walk a live host pill-node's own runtime under
`~/.pill/node`: `threads/`, `ephemeral/`, `engine/`, `sandbox-packs/`,
`git-handoffs/` and `run/` (`ATTRIBUTED_PILL_SKIP_DIRS`). On a busy Mac they
hold hundreds of thousands of entries that change all the time for reasons no
run caused, and walking them blocked the event loop for seconds. This is an
accepted gap: a write a run made only there is not seen in `attributed` mode.
`strict` mode walks them all, and the rest of `~/.pill` (`node/homes`, the
node's databases, `release-trust.json`, ...) stays guarded in both modes.

No lane runs with the real `HOME`. Lanes 2 and 3 (live) put the harness
programs' folders on `PATH` (the run's PATH, `~/.local/bin`, `~/.bun/bin`,
`~/.npm-global/bin`, `/opt/homebrew/bin`, ..., plus `PILL_E2E_HARNESS_PATH`);
the node gives each harness its own home under its folder (Spec B), and the
guard, per harness and for the whole run, is the proof that nothing escaped.
Copied sign-ins, the node's `homes/` and the hub's key store are scrubbed at
every cleanup, `--keep` or not.

Ctrl-C / SIGTERM: the first signal stops every child process group, releases
every Run Cloud session Lane 6 holds (and any `rcsim list` names
`pill-e2e <run id>`), writes the partial report (`aborted`, never a pass) and
removes the sandbox, then exits 130 / 143. A second signal exits at once.

## Live fixtures (Lane 2)

For a harness `<id>` (`PILL_E2E_` + the id in capitals, `.` and `-` as `_`):

| Slot | Use |
|---|---|
| `PILL_E2E_<ID>_CREDENTIAL` | the account's API key or token |
| `PILL_E2E_<ID>_CREDENTIAL_2` | a second account (Antigravity failover) |
| `PILL_E2E_<ID>_AUTH_FILE` | a sign-in file copied into the harness's isolated home only |
| `PILL_E2E_<ID>_MODEL`, `_MODEL_NAME` | the model to test, by pill's name and the provider's |

Or the macOS Keychain: service `pill-e2e/<id>`, accounts `credential` and
`credential-2` (`PILL_E2E_KEYCHAIN=0` turns that off). A value goes to the hub's
store on standard input (`pill-hub secret`), never on a command line, and is
never printed or written to the report. Budgets: `PILL_E2E_TURN_TIMEOUT_S`
(120), `PILL_E2E_HARNESS_TIMEOUT_S` (2400), `PILL_E2E_MAX_TURNS` (60).

| Setting | Use |
|---|---|
| `PILL_E2E_<ID>_MODEL_2`, `_MODEL_2_NAME` | a second model on the same accounts, for the model-switch half of `modelSwitchAndGating` |
| `PILL_E2E_<ID>_FORMAT`, `_ADDRESS` | point a harness's key account at another wire or address (Pi: an Anthropic key by default) |
| `PILL_E2E_SETTLE_AFTER_TEXT_S` | how long a turn may run on after its reply text (30): `freshStartAndCompletion` |
| `PILL_E2E_IDLE_REAP_S` | turns on `idleReaper`: the hub gives its node this idle limit (`PILL_HUB_IDLE_MS`, the node's `ZERON_SESSION_IDLE_MS`) |
| `PILL_E2E_CELLS` | run only these cells, comma-separated (`model,faultInjection`); `signIn` always runs and `isolation` is always judged, every other cell is `skipped_not_selected`; an unknown cell name is refused |

### Reliability cells

Each guards a failure seen live; `CELL_REGISTRY` in the lane names which,
and which harnesses each applies to (`cellsFor`). A cell that does not apply
to a harness is neither run nor in its row: `failover` is Antigravity's
alone, and `faultInjection` the key-account harnesses' alone
(`KEY_ACCOUNT_HARNESSES`; a sign-in account such as Antigravity's or Muse's is
reached at an address the proxy cannot stand in front of). A cell that applies
but cannot run says why (`skipped_no_second_model`, `skipped_no_warm_process`,
`skipped_no_idle_override`, `skipped_no_key_account`), never a pass.

| Cell | What it proves |
|---|---|
| `freshStartAndCompletion` | a fresh thread's first turn ends within `PILL_E2E_SETTLE_AFTER_TEXT_S` of its reply text (Antigravity's 10-minute post-text hang) |
| `multiTurnResume` | a fact, an unrelated turn, the fact recalled on the same warm session |
| `largeToolAndBinary` | ≥256 KiB of tool output with emoji, ANSI escapes, an unmatched quote and control characters, then a clean computed turn |
| `concurrentMcp` | three tool calls at once in one turn, all on disk, the turn settled |
| `modelSwitchAndGating` | a model only another harness serves never reaches this one (the gateway's request records); with `_MODEL_2`, a switch on a live thread |
| `crashRecovery` | the warm harness process (found by its program and this run's sandbox in its environment) SIGKILLed; the next turn respawns and recalls |
| `idleReaper` | the warm process gone after the idle limit; a cold resume recalls |
| `faultInjection` | a proxied key account through `lib/fault-proxy.mjs`: a 429, a 502 empty completion, a truncated stream, a premature end, an empty 200, post-finish silence and a keep-alive-only zombie; each turn ends, and the next one answers in full |

### The fault proxy (`lib/fault-proxy.mjs`)

A zero-dependency HTTP/SSE proxy for any provider wire (`messages`,
`responses`, `chat`, `gemini` incl. `v1internal`). Requests pass through
byte for byte unless its script (a list of steps, or a function of the
request) says otherwise:

```js
import { startFaultProxy } from "./lib/fault-proxy.mjs";
const proxy = await startFaultProxy({ upstream: "https://api.anthropic.com" });
proxy.setScript([{ kind: "usageLimit429", retryAfter: 1 }, { kind: "emptyCompletion502", count: 2 }]);
// point an account's address at proxy.url; proxy.seen / proxy.stats say what happened
await proxy.close();
```

Fault kinds (`FAULT_KINDS`), each in its wire's own shape: `usageLimit429`
(Antigravity's `Usage Limit Reached`), `overload503` (`no_room` bursts),
`emptyCompletion502`, `unknownToken401` (the gateway's `the token belongs to
no thread`), `invalidToolCalls400`, `invalidArgument400`, `contextLimit400`,
`invalidToolCallHistory400`, `truncatedSse`, `stalledStream`,
`trailingSilence`, `postFinishSilence`, `keepaliveZombie`, `stalledToolCall`,
`empty200`, `refusal200` (a 200 with no text and `stop_reason: "refusal"`),
`prematureEof`, `splitDataFrames`, `orphanToolUse`,
`foreignThoughtSignature`, `invalidWordRateLimit`, `longReset429`,
`codexChatgptModel400` and `largeBody`. `Retry-After` comes as seconds, an
HTTP-date, ISO-8601 or a reset past 300 s (`retryAfterStyle`); `parseSse`
and `parseRetryAfter` are exported for tests.

Sign-in accounts (Antigravity, Muse): the credential slot holds a
refresh token; the account is added as `kind: "sign_in"`, started with
`account.sign_in` and finished with `account.finish_sign_in { refresh_token }`
over the hub's command socket (never a command line).

Every turn is judged only by the pieces it made (numbered after the last piece
before the send, read page by page past 1,000), by kind: the reply is `text`,
never the member's own `message`; tools need an `action` piece and the file on
disk; compaction a `compaction` piece. No prompt contains the answer it waits
for: each asks for a computed value (a reversed string, a sum).

A harness whose program is not installed, or without a fixture, is reported
`skipped_harness_not_installed` / `skipped_no_fixture_account`, never failed.

## Mobile (Lane 6)

Optional. Lane 6 needs `rcsim`, the command line of an external mobile
simulator service (Run Cloud). It isn't part of this repository and isn't
installed by anything here. The lane only runs with `--live` or `--lane 6`, and
then only when one of the inputs below is set; otherwise it reports
`skipped_live_only` or `skipped_no_mobile_artifact`, which don't fail a run. With
an input set and no `rcsim` on the PATH (`PILL_E2E_RCSIM` names another program),
the lane fails. `--self-test` drives it against a stub `rcsim`, so it needs nothing.

`PILL_E2E_IOS_APP` / `PILL_E2E_IOS_ASSET`, `PILL_E2E_ANDROID_APK` /
`PILL_E2E_ANDROID_ASSET`, or `PILL_E2E_MOBILE_URL` (the e2e hub's web client,
reachable from Run Cloud). `PILL_E2E_MOBILE_SERVE=1` with no URL starts the app
and a hub of the run's own and opens `PILL_E2E_MOBILE_URL_TEMPLATE` with
`{port}` filled (default `http://127.0.0.1:{port}/`: point it at whatever
exposes that port to Run Cloud). With none, the lane is
`skipped_no_mobile_artifact`. `PILL_E2E_MOBILE_JOURNEY` is a
JSON list of steps (`tap` x/y, `type`, `key`, `button`, `rotate`, `keyboard`,
`wait`, `expect` text, `shot` name). A session that could not be released fails
the lane and names the `rcsim release <id>` to run.

## Install (Lane 8)

Needs `pill-release` (`PILL_RELEASE_BIN`, beside `--bin-dir`, or
`pill/target/release/pill-release`; `offbox-verify.sh build` makes it), else
the lane is `skipped_no_pill_release`. `install.ps1`'s cases run when `pwsh` is
on `PATH`, else `skipped_no_pwsh`; `offbox-verify.sh install`, `unit` and `fast`
set up PowerShell 7.7.0 from its official tarball, pinned by SHA-256
(`PILL_E2E_PWSH=0` turns that off). The same cases run as
`node --test pill/e2e/test/install.test.mjs`.

## Upgrades (Lane 7)

Dormant until v1.0. From then, each release runs
`pill-e2e --fast --upgrade-from <v(N-1) bin dir>`.

## Built-in integrations connect matrix (release gate)

`scripts/release-connect-matrix-gate.sh` blocks a release on any new breach in
the built-in integrations' connect flow. It runs only when the release's
changes touch a trigger path (`lib/integration-matrix/gate-paths.mjs`: built-in
manifests, the hub's/node's integration code and what confines a run on the
node, the integrations wire model, a hosted server's sign-in, the plugin
installer, Pill's own helper programs, the record's integration rows, the way
in, Settings → Integrations and its styles, what each release track offers, the
gate's own harness); anything else prints
`skip: no integration/auth/setup-sheet/node-runner changes` and exits 0.

| Tier | Harness | What |
|---|---|---|
| 1 | `integration-connect-matrix.mjs --gate` | install → connect → profile → synthetic secret → test on a real `pill-hub` + `pill-node` |
| 2 | `integration-connect-ui-matrix.mjs --gate` | every Connect sheet in the real web client, Desktop/iPad/Phone × Dark/Light |

Both tiers run at once, each under a `HOME` of its own. Tier 2 runs
`--ui-workers N` browsers at a time over `--ui-shards M` parts of each cell; by
default what the CPUs and memory hold beside Tier 1 (6 workers on 16 CPUs), so
run it on an `xlarge` sandbox. More finish sooner, but what a crowded machine
draws late can read as a breach. Every built-in must be in the reports exactly
once: once in Tier 1, once in each cell and phase of Tier 2. A gap is a
`harness_crash`, never waived, whatever a tier's own exit says. Tier 2's report
says how long each challenge took to show; a `challenge-missing` names every
opening that missed, cell by cell, with a picture of it. A browser extension's
pairing that could not be begun is a `pairing-not-tried` instead. Sign-in
options that do not load are tried again from the sheet, as a person would, until they do: the
retries stop as soon as they load (an `options-retried` note). They are given up
on only once both 3 tries and 30 s are spent: an `options-not-loaded`, a P1, and
that built-in's remaining refusal checks are skipped in that cell (a
`refusals-skipped` note). Options still loading after 15 s, with no fault to try
again from, are neither: the sheet is read as it stands (`optionsLate` in the
JSON). A page that draws its Connect late, or first says no machine is
connected, is a `connect-late` note; one that never draws it is a `no-connect`,
a P1 (after a close, a `page-after-close`, a P2). A finding with several reasons
has a line for each, with the cells it holds in; a layout fault, whose reason is
a measurement that differs by cell, has one line for them all (a
`content-overflow`, one for each element first to stick out). A failed gate
prints why beside every new Tier 1 breach (a redirect's HTTP status and
`Location`), so the job's own log says it when `gate.json` is gone with its
sandbox. Tier 1 also times a small synced write as it starts and says it beside
its totals (`disk at start`): on a machine whose disk is `STALLED`, installs
that time out are not a plugin's fault to look for first.

When every change is inside built-ins' own folders (or is a document the
programs never read), only those are tried, with any that sign in with them or
that they sign in with (`requires_integrations`: Uber and Web Browser), or that
share their sheet (`UNIFIED_UNDER`: Dia and Your Browser). Anything else tries
them all: shared code beside a manifest, a built-in removed or held back, a
manifest that cannot be read, `--force`, `--force-full`.

Both use an ephemeral hub (throwaway data, `PILL_HUB_RELEASE_CHECK_MS=0`).
Before anything else, the build included, the gate drops
`PILL_HUB_*`/`PILL_DEMO_HUB_*` and refuses an environment that still names
a known live hub host; the tiers run under a throwaway `HOME`. In a remote
build sandbox whose upload carries no `.git` and only the files Git tracks
(so nothing under the git-ignored `pill/e2e/out/`), resolve the changed files
locally first and pass them with `--files` (or use `--force`); the waivers
are the tracked baseline `pill/e2e/lib/integration-matrix/known-waivers.txt`:

```sh
# locally: the changed files as one comma-separated list
files="$(git diff --name-only origin/main...HEAD | paste -sd, -)"
# in the sandbox, from the repository's root
bash pill/e2e/scripts/release-connect-matrix-gate.sh --build --files "$files" \
  --known-waivers pill/e2e/lib/integration-matrix/known-waivers.txt --out pill/e2e/out/gate
```

Programs a release already built need not be built again:

```sh
bash pill/e2e/scripts/release-connect-matrix-gate.sh --files "$files" \
  --bin-dir DIR --bin-manifest bins.json --expected-commit "$commit" --require-bin-dir
```

`bins.json` is `{ "commit", "binaries": { NAME: { "sha256", "relpath"? } },
"dist"?: { "sha256" } }`, naming `pill-hub`, `pill-node`,
`pill-dropbox-sign`, `pill-quickbooks`, `pill-zoho-cliq`, `pill-printenv` and
`stand_in_node`. `--expected-commit` (all 40 characters) is required with it:
hashes alone never say what the programs were built from. Any mismatch is exit
3, or with `--build` and without `--require-bin-dir` a fresh build. `dist` is
the web app's digest, which
`node pill/e2e/lib/integration-matrix/gate-verdict.mjs --dist-digest pill/client/app/dist`
prints; another app there is exit 3. `gate.json` lists the programs under
`bins`, and its `dist_verified` is true only when the app was checked against
that digest. With no manifest `--bin-dir` is used as it is and
`bins.verified` is false.

A release does this through `pill/scripts/release-connect-gate.sh`, on the
programs and web app its Linux x86_64 tarball ships: `pill-redpill-release` (a
`--build` on a VM of its own, a `--dist` with the `job_start` call it prints and
`--connect-gate gate.json`) and `release.yml`'s `connect-matrix` job. Neither
publishes without a `gate.json` that passed on those bytes, `dist_verified`
true, when the integrations changed since the live release.

`--known-waivers FILE` (none by default) lists breaches known before the
release, one `id:kind` (Tier 1) or `id:code` (Tier 2) a line with `#`
comments; they are subtracted from the verdict, and `gate.json` lists
`waived`, `new_breaches` and `unused_waivers`. An id is a manifest's, never
`*`: there is no glob, and the only breach recorded under `*`
(`rows-unreadable`) is never waived, so a line with `*` in its id is a bad
call (exit 2). The release baseline is
`lib/integration-matrix/known-waivers.txt`: only open product bugs, each
group commented with the item that fixes it; a change to it triggers the gate.
A crashed tier or a cell that could not run is never waived, and neither is a
breach that says a check did not run (`harness_crash`,
`profile_row_unreadable`, `harness`, `rows-unreadable`, `what-runs-missing`,
`browser-choice-missing`, `pairing-not-tried`): a waiver file naming one is a
bad call (exit 2). Tier 2's `phantom-row-end` is one breach per
integration left connected after a sweep. What blocks: every non-systemic P1 (a harness
crash on a manifest, an unreadable hub read and a synthetic secret echoed back
included), every install failure and phantom Connected, and Tier 2's
`harness` and `raw-error`. Tier 1's `error_copy_jargon` is a P2, report-only.
`pill/e2e/out/` is git-ignored.

Exit 0 skip/pass · 1 new breaches alone · 2 bad call/unsafe environment · 3 a
check did not run: a crashed tier or cell, a built-in not tried (new breaches
beside it or not), missing builds, programs or a web app that are not what the
manifest says, or a failed `--build` · 4 the Seatbelt smoke alone did not pass
(a Mac).

`scripts/integration-matrix-boat.sh` and `scripts/integration-matrix-macos.sh`
run the full Tier 1 sweep on Linux and macOS sandboxes.

On a Mac both routes, that macOS script and the release gate (`--os macos`, or
no `--os` on a Mac; not with `--tier2-only`), first run a live Seatbelt smoke
(`scripts/seatbelt-smoke.sh`): the node's test
`a_confined_imagemagick_run_reads_its_policy_and_nothing_beside_it`, held by the
real `/usr/bin/sandbox-exec`, built in release into the same target folder. It
passes only when its log says `confinable() = true`, `ran confined, exit Some(0)`
and one test passed, so a skipped test is a failure. Off a Mac it fails too:
`--os macos` on Linux never passes the gate. It is not a breach, so no waiver
reaches it, and the matrix runs whatever it says.

A gate run without the smoke (Linux) whose changes touch node confinement code
(`integration_egress*`, `integrations/imagemagick*`) prints `MAC RUN OWED` after
its verdict: it can pass, but the release still needs `--os macos` on a real Mac.

| Route | Result | Log |
|---|---|---|
| release gate | `gate.json` `checks.seatbelt_smoke.status` (`pass`, `fail`) | `<out>/seatbelt-smoke.log` |
| macOS script | `out/seatbelt-smoke-status` (`pass`, `fail`, `skipped`) | `out/seatbelt-smoke.log` |

Exit code 4 (the script's `out/matrix-exit-code`) says the smoke is all that
failed. With a matrix breach or crash as well, the macOS script's code is the
matrix's (1 or 2) and the release gate's is 1 for a breach or 3 for a crash (its
2 is a bad call or an unsafe environment), so read the smoke's result too: a
release's Mac leg passes only with code 0 **and** the smoke `pass`.
`PILL_MATRIX_SKIP_SEATBELT_SMOKE=1` leaves the smoke out of the macOS script run
by hand; with `--gate` it is ignored.

## Live "Hi" on every harness (release gate)

`release-os-harness-smoke.mjs` runs before a public release is published, once
on each operating system it ships for, on the packaged programs themselves:

```sh
node pill/e2e/release-os-harness-smoke.mjs --hub <pill-hub> --node <pill-node> \
  --pill <pill> --router <pill-router's address> --out report.json
```

It starts a throwaway hub with the node and gateway beside it, installs each
harness at its pinned build in the run's own folder (`pill-node
install-harness`), puts it on pill-router, and has each say HI in a live turn
on a small model pill-router serves it now and the hub lets it run (one the hub
refuses is in the turn's `refused`). A failed harness is tried once more on
another model, for the report alone.

It exits 0 only when all of this is so; `why` in the report lists what was not:

- each harness asked for passed its first turn. Tries of it that failed before
  the hub tried again are in `failed_tries`, and in the summary;
- no turn is known to have run another model than the one asked;
- neither the hub, its node nor its gateway crashed. The hub starts the other
  two again by itself, so its output is read for it (`crashes`), and the hub
  itself has to stop with code 0 (`hub_exit`). The gateway outlives the hub and
  is stopped after it: none there to stop fails the run (`gateway_stop`), and
  `why` says whether it ended early or never started (`supervised.gateway`);
- no process of the run was still there 10 s after the hub stopped
  (`leftovers`). Where processes cannot be listed the run fails;
- the real-home guard saw no write.

**What `model_verified` means.** The transcript's model (`models_noted`) is for
most harnesses the one Pill asked for, said back, so it proves nothing. The
evidence is the thread's usage (`usage.thread`, `models_used`): for a harness
on the gateway, the model named in the requests it really sent; for
Antigravity, which goes straight to its provider, the model in its own session
file. Usage keeps no full date stamp (`-20251001`, `-2025-10-01`), and for a
model in `providers/prices.json` no effort or `-fast` either, so those are not
told apart. A shorter stamp stays in the name, so `gemini-4-neon-0925` used
where `gemini-4-neon` was asked fails as another model. A model the hub does not
price is kept as written: the script leaves out its plain effort (`-high`) and
`-fast`, but `-max`, `-ultra` and `-thinking` may name another model, so
`acme-x-max` used where `acme-x` was asked fails as another model. Usage is read
once more when the rest of the turn's requests are in. With no usage
the turn is `not verified`: it does not fail for that, and is never said to have
been proved. What pill-router or a provider answered with, behind the
model it was asked for, is not checked.

**The real-home guard.** `--guard strict` fails on any change to a real harness
home, so nothing else may run there: the default, but on macOS. `--guard
attributed`, the default on macOS, where a person's own agents write to those
homes all the time, fails only on a change that names this run or one to a
sign-in or settings file. A home of more than 400,000 entries is listed in part:
the summary then says `PARTIAL (truncated: ...)`, and `--strict-isolation` fails
the run for it.

With `--harnesses` fewer than all, the report and the summary say `complete:
false`: such a run is no release gate.

- Name the programs where they were unpacked or installed: the gateway and the
  helpers are found beside them.
- Run it as an ordinary user: Claude Code takes no full access as root.
- It needs Node.js 22.4 or newer, and nothing else installed. Run it from a
  checkout of the release's own commit: it names models by that checkout's
  `providers/prices.json`, whose models and aliases have to be the ones the
  packaged hub was built with.
- `scripts/check-linux-packages.sh <bundle-dir> --install` checks the Linux
  packages themselves.

## Report

`report.json`: `runId`, `mode`, `startedAt`, `finishedAt`, `lanes[]` (each with
`checks[]`, `metrics`, `artifacts`), `harnesses[]` (the 6-harness matrix,
cell by cell), `scaleMetrics` (by tier), `uiMetrics`, `visualChecks` (lint
result, screenshot manifest), `mobileChecks` (sessions and their release),
`isolationProof`, `capabilities`, `overallPass`. It is checked against its
schema before it is written (`lib/report.mjs`).

`report.html`: the same as a scorecard that stands alone (no script, font or
stylesheet from elsewhere), readable at 390 px, light and dark. It is
`html_render`-ready.

Statuses: `pass`, `fail`, `warn` (advisory, never a failure), `planned`,
`dormant_pre_v1`, and `skipped_<why>`. A skip never fails a run unless
`--strict` is given, and then only an unexpected one (`summary.unexpectedSkips`):
expected are

- `dormant_pre_v1` and `planned`;
- `skipped_pending_slice_<x>` while its gate is absent from the hub;
- `skipped_live_only` in a run that is not `--live`;
- the skips that are off by configuration: `skipped_no_idle_override` (no
  `PILL_E2E_IDLE_REAP_S`), `skipped_no_second_model` (no
  `PILL_E2E_<ID>_MODEL_2`) and `skipped_not_selected` (left out of
  `PILL_E2E_CELLS`);
- `skipped_harness_not_installed` and `skipped_no_fixture_account` for an
  optional harness alone (`OPTIONAL_HARNESSES` in `lib/report.mjs`: Pi). For
  any other harness either one is unexpected.

  These excuse the harness's own row and its `harness:<id>` check, not the
  lane: a Lane 2 run in which no harness ran at all (`--live --strict
  --harness pi` with Pi missing or without a fixture account) still fails on
  the lane's own skipped status, while `--harness all` passes with Pi skipped.

Anything else (`skipped_no_runner`, `skipped_tool_not_installed`,
`skipped_no_thinking_pieces`, `skipped_budget`, `skipped_no_mobile_artifact`,
...) at lane, check or harness-cell level fails `--strict`.

Small screenshots (≤320 KB, 8 MB in all) are embedded in `report.html` as data
URIs, so it shows them standing alone; larger ones are linked.

## Layout

```
bin/pill-e2e.mjs         the command
lib/args.mjs             the command line → a plan
lib/runner.mjs           sandbox, guard, lanes, report; the self-test
lib/sandbox.mjs          the run's folder, ports, environment
lib/isolation.mjs        the real-home guard
lib/hub.mjs              pill-hub and nodes in the sandbox
lib/app.mjs              the web app (client/app/demo/run.mjs) in the sandbox
lib/chrome.mjs           headless Chrome over CDP
lib/scale-ui.mjs         UI metrics under load
lib/capabilities.mjs     what the build can do; slice gates
lib/workspace.mjs        the smallest working workspace
lib/secrets.mjs          fixture slots, redaction
lib/stats.mjs            percentiles, FPS, SLOs
lib/report.mjs           report.json schema and report.html
lib/release-smoke.mjs    the release "Hi" gate's arguments, models and verdicts
lib/processes.mjs        which processes a run started, and which are left
lib/stubs.mjs            stub pill-hub / node / rcsim / runcloud for tests
lib/install.mjs          Lane 8: a signed fake mirror and the install scripts' cases
lanes/lane1..8-*.mjs     the lanes
scripts/offbox-verify.sh build, unit, fast, ui, self, install on a build box
test/*.test.mjs          node --test
```
