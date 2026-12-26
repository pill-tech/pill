# Uber: audit

| | |
|---|---|
| Upstream | https://github.com/crafter-station/uber-cli (npm `@crafter/uber-cli`, TypeScript) |
| License | `MIT` (declared in `package.json` and the README; see Residual risks) |
| Install | `npm`: `@crafter/uber-cli@0.1.0` (the only release, 2026-09-29), install scripts off |
| npm integrity | `sha512-tZp9vAKRqwdsrTfFpSmQo1T2Mn4QNJREzny3UupFo1o9ArBaf5YixurqbkK6Xiv0Irk3IFr9hyUSpqvIOTAh8w==` (shasum `ceb3e53294a03b8d1ee3e6d78f8ff0c6b56f45f8`), 1 registry signature, no install scripts, 5 dependencies |
| Sign-in | `browser_session` through `dev.pill.agent-browser` (`uber login`) |
| Runs | macOS (the session key lives in the macOS Keychain) |
| Audited | 2026-12-13, package unpacked in a sandbox; `dist/main.js`, README and its skill read. Keychain handling re-read 2026-12-18 |

## Checks

- **Bare `status` is blocked** (`[["status"]]`): it probes Eats and opens a
  headed browser. `uber rides status --json` runs: there `rides` is the
  subcommand (runner matching, docs/plugins/integration.md).
- **No artificial fences.** pill adds nothing. The upstream's own money
  protocol stays as it is: `rides request` and `rides cancel` only preview
  until given the single-use `--confirm` token from that preview, which the
  agent passes once the member has asked for the ride. The upstream
  `killswitch` is left alone.
- **Sessions.** Sealed with AES-256-GCM per profile; the key is in the
  macOS Keychain. Profiles use the CLI's own `--profile`.
- **Output.** `UBER_MAP=off` and `NO_COLOR=1`: no map rendering (and no
  OpenFreeMap tile fetches); piped calls print one JSON envelope.
- **Telemetry and updates.** None found in `dist/main.js` (no analytics
  endpoints, no update check, no self-update command).
- **Network.** `uber.com`, `*.uber.com`, `*.ubereats.com`.

## Keychain guard

uber-cli 0.1.0 reads its session key with `security find-generic-password -s uber-cli -a <profile>/key -w` (`spawnSync`, no timeout) and treats any failure as "no key": it then makes a new key, overwrites the Keychain item (`add-generic-password -U`) and can no longer decrypt the `session.enc` it saved. A slow `securityd` or a locked Keychain is enough to lose the sign-in.

On macOS the hosting machine starts the CLI as `node --import <guard> <uber-cli>`, with a guard module of its own (`uber-guard.mjs`, written read-only to its private runtime folder; the manifest sets no `NODE_OPTIONS`, which manifests may not set). The guard wraps `child_process.spawnSync` (re-exported to ES modules with `syncBuiltinESMExports`) for the `security` calls on the `uber-cli` service alone:

- **Bounded.** Each Keychain call is given `UBER_KEYCHAIN_TIMEOUT_MS` (5000 by default) and then killed with `SIGKILL`.
- **Fails closed.** A read that times out, is ended by a signal, fails other than "not found" (exit 44), or returns an empty key throws `Keychain did not answer` or `Keychain read failed`, so nothing is rewritten.
- **First sign-in still works.** "Not found" passes through until a key has been read in the process, so `uber login` can make the first key. Once a key was read, "not found" throws, unless the CLI deleted the key itself (`logout`).
- **Cached per process.** A key read once is kept in memory for that process (`UBER_KEYCHAIN_GUARD_NO_CACHE=1` turns this off); a write (`security -i`) or a delete forgets it.
- **Bounded requests.** `fetch` is given `UBER_HTTP_TIMEOUT_MS` (15000 by default), so a hung Uber API call fails fast.

Other programs, other Keychain services and other `security` verbs are untouched. A CLI that is not a Node script (a future native build) does not start, rather than running unguarded: re-audit this section when the pinned version changes.

## Trigger: `rides.status_changed`

A `poll` of `uber rides status --json` every 15 s that passes on a change of
state (`diff_fields`), never a page of events. The first version (removed
2026-12-13) had no such rule and would have emitted every poll, `trip: null`
included.

- **What it prints.** `dist/main.js` 0.1.0: `{"ok": true, "result": {"state",
  "trip", "lastRequest"}}`, `trip` null with no ride in progress, else `uuid`,
  `status`, `headline`, `detail`, `fare`, `pickupEta`, `arrivalEta`,
  `cancelable`, `pin`, `driver`, `vehicle`, `stops` and `route`.
  `items_path` is `result`.
- **What sets it off.** `state`, `trip.uuid`, `trip.status`,
  `trip.driver.name` and `trip.vehicle.plate`. Arrival times, the car's
  position and the route change at every read and are left out on purpose.
- **What is kept.** The five watched fields of the last read, in the hosting
  machine's own trigger store (`0600`). The first read only takes note.
- **What whoever waits on it is given.** The whole of `rides status`, as an agent that
  runs it is: the pickup PIN and the driver's name and plate are in it.
- **Read-only.** `rides status` is Uber's own `read` risk and on the
  Read-only list. It passes no blocked subcommand or flag.

**Not proved live.** Its shape is read from the pinned package; no signed-in
account has been polled. The CLI needs the member's Mac, Keychain and session.

**Account risk: `subscription_only`.** This is Uber's private API with the
member's own session. A routine left on would read it around the clock (5,760
times a day), which risks the account; the first audit asked for polling only
while a ride is active. So the trigger is `subscription_only`: the hub refuses
it to every routine and View, and only a live subscription, which ends by
itself, may use it. Nothing offers one yet, so nothing polls Uber today.

**No trigger for Uber Eats.** `eats orders --json` prints `{active, past, nextCursor}`. `past` is shaped by the CLI (`uuid`, `store`, `total`, `currency`, `completedAt`, `cancelled`), but `active` is Uber's own answer handed on as it came (`dist/main.js` 0.1.0: `active: r.orders ?? []`), so neither an order's id nor its status has a name this audit can prove. It needs one signed-in read of an order under way.

## `agent-browser` binding

uber-cli finds `agent-browser` through `UBER_AGENT_BROWSER`, falling back
to the inherited `PATH`. Without it, sign-in could run an unpinned copy
rather than the pinned `dev.pill.agent-browser`. Pill should set
`UBER_AGENT_BROWSER` to the installed `dev.pill.agent-browser` binary for
every Uber profile. The manifest cannot do it: `env_overrides` only takes
opt-out values, not paths.

## Residual risks

- **No LICENSE file in the repository** (GitHub reports none; the root has
  no LICENSE). MIT is declared in `package.json` and the README only. Ask
  upstream to add one before a public stable release.
- **Young, single-maintainer project** using Uber's private web APIs with
  the member's own session; Uber can change them without notice, and
  automation may fall under Uber's terms. Pinned to 0.1.0.
- npm resolves its 5 dependencies by range at install time.

## Re-audit

Diff `dist/main.js` between versions for new top-level commands that open
a browser (block them like `status`), telemetry, or update checks.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--profile` (global)
- `--save` under `trips receipt`, at Read-only alone: it writes the receipt to a file.

The runner's injected `--profile <name>` (`profiles.profile_flag`) is the profile's own and never refused; a caller's is.

## Read-only (2026-12-23)

Before this, a profile kept at Read-only ran anything not blocked: with no `runtime.tier_subcommands.read_only`, Pill relied on the sign-in itself being read-only, and `uber login` keeps the member's own web session, which can book and cancel rides. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

16 commands: `me`, `balance`, `promos`, `auth status`, `trips list`, `trips get`, `trips receipt`, `eats me`, `eats orders`, `eats carts`, `places search`, `places saved`, `rides estimate`, `rides status`, `audit`, `schema`.

`uber schema --json` on 0.1.0 names each command's risk: these are its 14 `read` commands, with `audit` (the local money log) and `schema`, both `local` and read-only. Left out: `rides request` and `rides cancel` (`money`), `login`, `logout` and `auth refresh` (`auth`), `killswitch` (it can lift the freeze), `doctor`, and `mcp`, which serves the money tools.
