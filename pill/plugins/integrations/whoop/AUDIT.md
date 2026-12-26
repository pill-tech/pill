# WHOOP: audit

| | |
|---|---|
| Upstream | https://github.com/shashankswe2020-ux/whoop-mcp (npm `whoop-ai-mcp`, TypeScript, LICENSE file present) |
| License | `MIT` |
| Install | `npm`: `whoop-ai-mcp@1.1.0` (latest at audit, 2026-10-25), install scripts off |
| npm integrity | `sha512-PTQwDlqfKlHnouC3KozN/zLGEdETk7UwPtYRDFDzUijPfwi3cztC0nn1i+OOOM7EPzQ57/VzLj/Xr2k5fE7hmg==` (shasum `d7d333122e50c9e8dfa225ef58678619b24252f8`), 2 registry signatures, no install scripts, 2 dependencies |
| Runs | `stdio_mcp`, read-only (WHOOP API v2, scopes `offline read:recovery read:cycles read:workout read:sleep read:profile read:body_measurement`) |
| Sign-in | `api_key_guided`: the member's own WHOOP developer app (see Deviations) |
| Audited | 2026-12-13, package unpacked in a sandbox and `dist/` read |

## Checks

- **Read-only against WHOOP.** The OAuth scopes requested are all `read:*`
  plus `offline` (refresh), so WHOOP itself refuses any write. The package
  also has an `annotate-workout` tool behind its own `write-safety` module;
  with read scopes it cannot change WHOOP data. `capability_tiers` is
  `read_only` only.
- **Telemetry.** Opt-in upstream (off unless `WHOOP_MCP_TELEMETRY=1`);
  `WHOOP_MCP_TELEMETRY=0` and pill's `DO_NOT_TRACK=1` (which the code
  checks) keep it off.
- **Transport.** `MCP_TRANSPORT` is never passed (it is not in the
  inherited safe list), so the server runs stdio only and never starts its
  HTTP transport.
- **Sign-in listener.** The first start runs a PKCE authorization and
  listens on `localhost:3000` for WHOOP's redirect (a loopback redirect,
  RFC 8252), then stops. Nothing is reachable from outside the node.
- **Blocked.** `setup` (it rewrites other assistants' config files).
- **Tokens.** Stored by the server in `~/.whoop-mcp/tokens.json`
  (mode 0600; `doctor` checks this), outside pill's keystore. Planned
  per-profile `$HOME` isolation will give each profile its own copy; until
  then it is one account per node. The client secret reaches the server
  only as `WHOOP_CLIENT_SECRET`.
- **First run needs a browser.** The PKCE sign-in opens
  WHOOP's authorize page in a browser on the node and waits for the
  redirect on `localhost:3000`. A headless Linux or Windows node cannot
  finish it; set up WHOOP on a node with a desktop session (the setup note
  says so).
- **Network.** `api.prod.whoop.com`.

## Deviations from the standard setup

- **`api_key_guided`, not `oauth_pkce`.** WHOOP has no public OAuth
  client: each member registers a developer app and its client secret is
  required. pill has no client of its own to put in `auth.oauth.client_id`.
  The member pastes their app's client ID and secret; the server runs the
  PKCE authorization itself on first use. `test_args` is the server's own
  `doctor` (credentials, token file, permissions).
- **`multi_profile: false`.** The token folder is under `HOME`, which
  profiles share; one WHOOP account per node.

## Triggers

Read on 2026-12-26 in the pinned package (its npm integrity as above), `dist/server.js`, `dist/tools` and `dist/api/types.d.ts`:

| Trigger | Tool | Known by |
|---|---|---|
| `recovery.scored` | `get_recovery_collection` `limit` (25 at most) | `cycle_id` and `score_state` |
| `sleep.scored` | `get_sleep_collection` `limit` | `id` and `score_state` |
| `workouts.new` | `get_workout_collection` `limit` | `id` |

- **Answer** (`structuredContent`): `{"records": [...], "next_token"}`, WHOOP's own fields. WHOOP's API description (https://api.prod.whoop.com/developer/doc/openapi.json) sorts all three newest first.
- **Scored later.** A record can be there as `PENDING_SCORE` first. A recovery or a sleep is told again once it is `SCORED`; a routine that wants only that filters on `score_state`.
- **A deleted record** leaves the page of 10, and the one that takes its place at the end may be passed on though it is old. Only where more leave than come in, and new ones come daily.
- **Failures** come back as `isError: true`, and all three tools as `readOnlyHint: true`. `annotate_workout` and `log_race_result`, which aren't, are never polled.
- **Health data.** An event carries the record whole, scores and heart rates among it, to the routine or thread that asked and to nobody else. Point one only at a project or a thread the member alone reads. Between polls the machine keeps the records' ids and states, no score.
- **Pace.** Every 15 minutes: a few new records a day.

## Re-audit

Diff `dist/auth`, `dist/telemetry` and `dist/transport` between versions;
confirm the scopes stay read-only.

## Sign-in sheet (2026-12-14)

Now `oauth_pkce` with the member's own WHOOP app: `client_id` is a field (`WHOOP_CLIENT_ID`), `client_secret` a secret, and `oauth.client_id` is `{client_id}`. Endpoints and scopes are WHOOP's own, read on 2026-12-14 from https://developer.whoop.com/docs/developing/oauth and https://developer.whoop.com/api: `https://api.prod.whoop.com/oauth/oauth2/auth`, `https://api.prod.whoop.com/oauth/oauth2/token`, `read:recovery read:cycles read:sleep read:workout read:profile read:body_measurement offline`. Still open: `whoop-ai-mcp` runs its own browser sign-in with the redirect `http://localhost:3000/callback` (the second setup step gives it to copy), so the hub's PKCE sign-in has to hand its tokens to the server, or use that redirect.

**`redirect_uri`.** The manifest contract has no `oauth.redirect_uri`, so the redirect the member registers with their WHOOP app lives only in the second setup step (`http://localhost:3000/callback`, `whoop-ai-mcp`'s own). It is still open whether the hub's PKCE sign-in uses that redirect and hands its tokens to `whoop-ai-mcp`, or registers a redirect of its own and adds `oauth.redirect_uri` to the contract.
