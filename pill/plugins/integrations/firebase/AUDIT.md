# Firebase — integration audit

Pinned at `16.0.1` since 2026-12-31: see [Version 16.0.1](#version-1601-2026-12-31) for what changed. The sections below were read at `15.39.0`; where 16 differs they say so.

Base for source links: `https://github.com/firebase/firebase-tools/blob/v15.39.0/` (written `F/` below).

## Upstream

- Repository: https://github.com/firebase/firebase-tools
- License: MIT. GitHub's license API reports `MIT`, and npm `firebase-tools@16.0.1` declares `"license": "MIT"`. License file: https://github.com/firebase/firebase-tools/blob/v16.0.1/LICENSE
- Binary: `firebase`. npm `bin: {"firebase": "lib/bin/firebase.js"}`, a Node script with a `#!/usr/bin/env node` shebang (F/src/bin/firebase.ts#L1). It needs Node 22 or newer (npm `engines.node` `>=22.0.0 || >=24.0.0`, checked as it starts); 15.39.0 took Node 20.
- Maintainer: Google (Firebase team, `firebase` GitHub organization)

## Pinned release

- Version: `16.0.1`. npm `dist-tags.latest` was `16.0.1` on 2026-12-31; published 2026-12-17T20:37:46Z; Git tag `v16.0.1`. The registry's record has no `gitHead` and no provenance attestation.
- Package: https://registry.npmjs.org/firebase-tools/-/firebase-tools-16.0.1.tgz
- Integrity (npm registry `dist.integrity`): `sha512-fL4hFXEtCuaLYyn3gMDu3U1Rer9NW30O0DZEoEvJIzynOOjDalSPM2E4zUzIxhcQjunduF0mrS41pWBu2Uz9Fw==`, recomputed from the downloaded tarball. The npm strategy relies on the registry's integrity check, so no SHA-256 is pinned in the manifest.
- Before it, `15.39.0` was pinned (2026-12-13 to 2026-12-31).

## Install strategy

`npm`, with `package_spec` `firebase-tools` at exactly `16.0.1` and `allow_scripts: false`.

- The published `package.json` for 16.0.1 has no `scripts` and no `hasInstallScript` flag (https://registry.npmjs.org/firebase-tools/16.0.1). The package needs no install script.
- Google's standalone "firepit" binary is not used. That build bundles Node and self-updates (`FIREPIT_VERSION`, F/src/bin/cli.ts#L128-L129).

## Telemetry & self-update

| Override | Why | Citation |
|---|---|---|
| `NO_UPDATE_NOTIFIER=1` | The CLI runs `update-notifier-cjs` on every command (`updateNotifier.notify`), which checks the npm registry for a newer version. That library disables itself when `NO_UPDATE_NOTIFIER` is **present** in the environment, or when `NODE_ENV=test`, `--no-update-notifier` is given, or `is-ci` is true. This is a Pill baseline variable, included with `"1"`. | F/src/bin/cli.ts#L1, #L61, #L142; update-notifier-cjs v5.1.7 `index.js#L43-L46` (https://github.com/ryanblock/update-notifier-cjs/blob/v5.1.7/index.js#L43-L46), version range `^5.1.6` from npm `dependencies` |
| `CI=true` | `fetchMOTD()` runs at every start and fetches `https://firebase-public.firebaseio.com/cli.json`. The cached reply can carry a `minVersion` that makes the CLI **exit with an error** ("CLI is out of date") when the pinned version is older. That is a remote version gate, and `process.env.CI` being set is its only off switch. `CI` also makes `is-ci` true, a second update-notifier opt-out. Other `CI` readers are emulator code, blocked here, and an extensions warning (F/src/extensions/warnings.ts#L103-L108). `CI` does not change interactive detection (F/src/command.ts#L317-L323). | F/src/bin/cli.ts#L97, F/src/fetchMOTD.ts#L17-L36, #L48-L50 |
| `DO_NOT_TRACK=1` | The baseline. firebase-tools does not read it: a code search for `DO_NOT_TRACK` finds nothing. | — |

Usage analytics: GA4 Measurement Protocol (`https://www.google-analytics.com/mp/collect`) sends only when `usageEnabled()` holds: `IS_FIREBASE_CLI` (which the CLI always sets itself) **and** the configstore key `usage` is truthy (F/src/track.ts#L68-L70, #L224, #L336-L342; F/src/bin/cli.ts#L70). `usage` is set only by the interactive consent prompt in `firebase login`. The non-interactive login path that Pill uses returns before that prompt (F/src/commands/login.ts#L66-L95 vs #L104-L125). Each Pill profile starts with an empty configstore, so analytics stays off. No environment variable forces it off; see Known gaps.

No pager variable exists.

Blocked subcommands. firebase-tools command names are single colon-joined words (F/src/commands/index.ts).

| Entry | Why |
|---|---|
| `["emulators:start"]` | Starts the local emulator suite: HTTP and gRPC listeners and the Emulator UI (F/src/commands/emulators-start.ts#L19-L22). |
| `["emulators:exec"]` | Starts the emulators and runs a user script against them (F/src/commands/emulators-exec.ts#L5-L8). |
| `["serve"]` | "start a local server for your static assets" (F/src/commands/serve.ts#L25-L26). |
| `["functions:shell"]` | Starts the functions emulator with a Node REPL, a local listener (F/src/commands/functions-shell.ts#L7-L8). |
| `["login:ci"]` | Prints a long-lived refresh token to stdout. That token is not a declared secret, so Pill's scrubber would not redact it and it would reach agent transcripts (F/src/commands/login-ci.ts#L9-L10). |
| `["experiments:enable"]` | Turns on experimental features "on this machine", including gated commands such as `functions:kits:install`, which installs arbitrary npm packages as function kits (F/src/commands/experiments-enable.ts#L9-L10, F/src/commands/functions-kits-install.ts#L16-L25, F/src/commands/index.ts#L219). |
| `["setup:emulators:database"]`, `firestore`, `pubsub`, `storage`, `ui`, `dataconnect` | Download unpinned emulator JARs and binaries outside the pinned install (F/src/commands/setup-emulators-ui.ts#L7-L8; registered at F/src/commands/index.ts#L323-L331). |

The npm build has no self-update command. Aliases: none of the blocked commands has one. The only `.alias(` among the commands checked is `mcp` → `experimental:mcp` (F/src/commands/mcp.ts#L4-L6). It opens no network listener, but both names are blocked since 2026-12-22: its tools sign the account in and out (see [Blocked for agents](#blocked-for-agents)).

## Webhooks

None. The CLI has no webhook receiver. The local-server commands are blocked.

`firebase login` in a TTY opens a short-lived `http://localhost:<port>` OAuth redirect listener (F/src/auth.ts#L285-L290, #L665-L675). Pill runs without a TTY, so the CLI takes the non-interactive branch, which opens no listener (F/src/command.ts#L317-L323, F/src/commands/login.ts#L66-L95). `--no-localhost` is also passed.

## Network egress

| Host | Why |
|---|---|
| `*.googleapis.com` | Every Firebase and Google Cloud API the CLI calls: `firebase.googleapis.com`, `firestore.googleapis.com`, `firebasehosting.googleapis.com`, `cloudfunctions.googleapis.com`, `cloudresourcemanager.googleapis.com` and others. Also `www.googleapis.com/oauth2/v3/token` for token refresh, and `oauth2.googleapis.com` for google-auth-library (default origins in F/src/api.ts; refresh at F/src/auth.ts#L785-L800). |
| `accounts.google.com` | OAuth authorize and code exchange (`authOrigin`, F/src/api.ts#L59-L60; F/src/auth.ts#L302-L315, #L336-L345) |
| `auth.firebase.tools` | Firebase's auth proxy used by the non-interactive (remote) PKCE login (F/src/api.ts#L8-L9; F/src/auth.ts#L481-L520) |
| `*.firebaseio.com` | Realtime Database instances (`realtimeOrigin` `https://firebaseio.com`, F/src/api.ts#L121-L122) |
| `*.firebasedatabase.app` | Regional Realtime Database instance URLs (F/src/mcp/tools/realtime_database/get_data.ts) |
| `metadata-dot-firebase-prod.appspot.com` | RTDB rules/metadata origin (F/src/api.ts#L125-L126) |

Not listed:
- `firebase-public.firebaseio.com`: the MOTD, turned off by `CI`. Note that `*.firebaseio.com` would match it anyway.
- `registry.npmjs.org`: the update check, turned off.
- `www.google-analytics.com`: analytics, off by consent.

## Sign-in & secrets

> **Superseded (see [Google account sign-in](#google-account-sign-in-2026-12-23)):** the two-step login is back, finished by `login_complete_args`, and is the one way in; the service account key described here was removed on 2026-12-23. Then, sign-in was `api_key_guided` with a service account key, passed as `GOOGLE_APPLICATION_CREDENTIALS`. The `oauth_pkce` block and the two-step `login --no-localhost` below were removed: the second step (`firebase login <code>`) cannot be expressed in `login_args`, and the PKCE exchange needs a client secret that is not copied.

- Flow: `oauth_pkce`.
  - `authorize_url` `https://accounts.google.com/o/oauth2/auth`: `authOrigin()` (F/src/api.ts#L59-L60) plus `/o/oauth2/auth` (F/src/auth.ts#L302-L315).
  - `token_url` `https://accounts.google.com/o/oauth2/token`: the code exchange `POST /o/oauth2/token` on `authOrigin()` (F/src/auth.ts#L317-L345). `oauth2.googleapis.com/token` was considered, but the CLI's source uses `accounts.google.com/o/oauth2/token`.
  - `client_id` `563584335869-fgrhgmd47bqnekij5i8b5pr03ho849e6.apps.googleusercontent.com`, the hard-coded default of `clientId()` (F/src/api.ts#L12-L16).
  - Scopes `email`, `openid`, `.../auth/cloudplatformprojects.readonly`, `.../auth/firebase`, `.../auth/cloud-platform`: the CLI's login `SCOPES` (F/src/auth.ts#L271-L277; constants F/src/scopes.ts#L2-L10).
  - The CLI also hard-codes a `clientSecret()` (F/src/api.ts#L17-L18) and sends it on code exchange and refresh (F/src/auth.ts#L320-L326, #L785-L791). It is **not** copied here.
- `login_args`: `["login","--no-localhost"]`. `--no-localhost` exists (F/src/commands/login.ts#L26-L29). Without a TTY the command is non-interactive (F/src/command.ts#L317-L323). It then prints a session ID and a login URL on `auth.firebase.tools` (PKCE `code_challenge`), saves the verifier in configstore, and exits. The member finishes with `firebase login <authorizationCode>` (F/src/commands/login.ts#L31-L64, #L66-L95; F/src/auth.ts#L481-L520).
- `test_args`: `["projects:list","--json"]`. It is read-only and needs auth (F/src/commands/projects-list.ts). `-j, --json` is a global option (F/src/index.ts#L16).
- Where tokens live: in configstore, keys `user`, `tokens`, `additionalAccounts` and `activeAccounts` (F/src/auth.ts#L48-L49, #L471-L478), in `$XDG_CONFIG_HOME/configstore/firebase-tools.json` (see Profiles). `FIREBASE_TOKEN` and `--token` are deprecated alternatives (F/src/requireAuth.ts#L125-L137).

## Profiles

> **Updated (see Hardening fixes):** `profiles.config_dir_env` is now `CLOUDSDK_CONFIG`, so Application Default Credentials are looked up in the profile's own folder rather than the node owner's gcloud folder (`google-auth-library` reads `$CLOUDSDK_CONFIG/application_default_credentials.json`, `googleauth.js#L347`), and `METADATA_SERVER_DETECTION=none` stops the fallback to a GCE metadata server.

`xdg_env`, with no `config_dir_env`. The tokens and all CLI state (`usage`, `motd`, `activeAccounts`) are in a `configstore` instance named after the package (F/src/configstore.ts#L1-L6).

- configstore `^5.0.1` puts it at `path.join(xdgBasedir.config, 'configstore', '<id>.json')` (https://github.com/yeoman/configstore/blob/v5.0.1/index.js#L11-L22).
- `xdgBasedir.config` is `env.XDG_CONFIG_HOME || ~/.config` (https://github.com/sindresorhus/xdg-basedir/blob/v4.0.0/index.js#L11-L12).

So a per-profile `XDG_CONFIG_HOME` fully separates accounts. update-notifier-cjs keeps its own state in configstore too, so that is also per profile.

## Triggers

One poll every 300 s: `crashes.new`, `firebase crashlytics:events:list --app {param:app} --issue-id {param:issue} --limit 5 --json`. Never a webhook. Since 16 it is no longer on the read-only list, and turns the Crashlytics API on first where that is off (see [Version 16.0.1](#version-1601-2026-12-31)). Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

- **Needs Standard.** Since 16.0.0 the program checks that the Firebase Crashlytics API is on for the app's project before it reads, and turns it on where it is off and the account may. So the first `crashes.new` poll can change the member's project once. A trigger runs its manifest's own words and is not held to the Read-only list, so the list alone would not stop it: `--issue-id`, which the command cannot run without, is blocked on it at Read-only (see [Read-only](#read-only)), and neither a routine nor a live subscription polls it there, whatever the profile's own level (settled 2026-12-31: Read-only never turns a service on in a member's project). Up to package `0.3.0` it did, so a trigger made at Read-only stops until its place is given Standard. Where the account may not turn the API on, the program reads without it.
- **One issue at a time.** The command refuses to run without `--issue-id` (`lib/commands/crashlytics-events-list.js`), so nothing here says that a new issue appeared: `crashlytics:reports:get topIssues` ranks issues, and their coming and going there is no news. No project is asked for: its number is read from the App ID.
- **Output.** `--json` prints `{status, result}`, and the events are in `result.events`, newest first, from the last 7 days. An event is known by `name`. Fields are those of `src/crashlytics/types.ts` (`Event`).
- **Size.** An event holds every thread's stack, and `--max-frames` shortens only the text output. One past 64 KiB is passed on with its `filter_fields` alone, or with no payload, and a page past 4 MiB fails the whole poll; five failures in a row park the trigger. So it reads 5: made-up events of 120 threads with 12 frames each came to 11.2 MiB for 20 and 2.8 MiB for 5. No real event was measured. With more than 5 new ones between two polls the rest are not passed on, so this says that an issue is still crashing, not how often.
- **What an event holds.** `user`, `customKeys`, `logs` and `breadcrumbs` are what the app recorded, and can name a person.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), it started and the Crashlytics API answered 401. Not run on a Mac.

## Agent safety

Named in `safety_notes`:
- `deploy` and `hosting:channel:deploy`
- `firestore:delete`, `firestore:bulkdelete` and `firestore:databases:delete`
- `database:remove`, `database:set`, `database:update` and `database:push`
- `functions:delete`, `hosting:disable`, `hosting:sites:delete`, `apphosting:backends:delete` and `functions:secrets:destroy`
- `auth:export`, which writes password hashes to a file
- `remoteconfig:rollback`

Local-server commands are blocked.

## Known gaps

- (2026-12-14; superseded by [Google account sign-in](#google-account-sign-in-2026-12-23).) Sign-in is a service account key file (see Hardening fixes below). The three gaps listed here in the first audit (Pill-native
  `oauth_pkce` needing the client secret, the two-step `login --no-localhost`, and the ADC fallback across profiles) no longer
  apply: `oauth`/`login_args` are gone, and `CLOUDSDK_CONFIG` + `METADATA_SERVER_DETECTION=none` close the fallback.
- No env opt-out exists for GA4 usage analytics. It is off only because consent is never recorded in Pill's flow (see Telemetry).
- `CI=true` is a broad variable. Its effects were checked above, and none touches auth or interactive detection.
- (Closed 2026-12-22.) `firebase mcp` and `experimental:mcp` were not blocked. They are now; see [Blocked for agents](#blocked-for-agents).

## Hardening fixes

| Blocked | Why |
|---|---|
| `crashlytics:symbols:upload`, `crashlytics:mappingfile:upload`, `crashlytics:mappingfile:generateid` | Fetch a JAR from `dl.google.com` into `~/.cache` and run it with `java -jar` (firebase-tools 15.39.0 `lib/crashlytics/buildToolsJarHelper.js#L14-L39`). |
| `dataconnect:sdk:generate`, `dataconnect:compile` | Download the Data Connect toolkit (`downloadIfNecessary`, no CI gate) and run it. |
| `init` | Downloads emulators (`init/features/emulators.js#L87`), and `init aitools` writes `.mcp.json`, `CLAUDE.md`, `.cursor/` and `.gemini/extensions`. |
| `studio:export` | Writes `~/.gemini/antigravity/mcp_config.json` and looks for `agy` (`studio-export.js#L22`, `#L91`, `#L271`). |

- Sign-in: `api_key_guided` with one value, `GOOGLE_APPLICATION_CREDENTIALS`: the absolute path to a service
  account's JSON key file on the node. firebase-tools 15.39.0 tells users to do exactly this: its `--token` and
  `FIREBASE_TOKEN` paths warn "Instead, use a service account key with `GOOGLE_APPLICATION_CREDENTIALS`"
  (`src/requireAuth.ts#L128-L136`), and with no signed-in user `requireAuth` falls through to `autoAuth`, which uses
  `google-auth-library`'s `GoogleAuth` and so Application Default Credentials (`#L46-L63`). `FIREBASE_TOKEN` was not used:
  it is deprecated and needs `login:ci`, which stays blocked because it prints a long-lived token.
  - The value is a path, because the runner only passes variables; the key file itself lives outside the profile folder,
    with whatever permissions the member gives it. A `pattern` requires an absolute `.json` path.
  - An earlier draft named `firebase-tools@15.17.1`; the pin is 15.39.0, and the behaviour above was checked at 15.39.0.
- Profiles: `config_dir_env: CLOUDSDK_CONFIG` and `METADATA_SERVER_DETECTION=none` close the fallback to the node
  owner's gcloud ADC and to a GCE metadata server.
- `CI=true` inheritance: firebase-tools passes its environment to predeploy hooks and to child builds (functions and
  framework builds, `npm`/`next build` and the like), so those also run with `CI=true`. Most build tools then disable
  prompts, colours and their own telemetry, and some (Next.js, Create React App) treat warnings as errors. That is
  acceptable for agent runs and is noted here so a failing predeploy is not a surprise.
- Verification (commit `3c070a770`, against `main` at `39ef832b1`): in a clean cloud sandbox, the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). A second sandbox run passed `from_json` + `check(None, true)`, saw `check(None, false)` refuse it, refused every blocked entry bare, behind flags, with a flag between its words and upper-case, refused every attack command from the security review, and ran one normal call and `test_args` unblocked.
- Verification (clean cloud sandbox, against `main` at `39ef832b1`): Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Service account key caveats

> **History:** no service account key is taken since 2026-12-23 (see [Google account sign-in](#google-account-sign-in-2026-12-23)).

`GOOGLE_APPLICATION_CREDENTIALS` was accepted as a workable interim. Its snags are stated in `setup_note`,
in two member-facing `tips`, and here:
- **The real secret sits outside Pill.** The private key is a plaintext file at a path the member chooses. It is outside
  Pill's keystore and the profile's 0700 folder, and any process of the node user can read it. Pill holds only the path, so
  the integration works only on the node that has the file, which departs from the runner's "never on disk" model.
- **The path is treated as a secret.** It is scrubbed from output, and an argv containing it is refused (cosmetic).
- **Many members can't create a key.** Newer Google Cloud organizations enforce `iam.disableServiceAccountKeyCreation` by
  default; personal or no-organization projects can still create keys.
- **Any ADC JSON is accepted.** That includes `external_account` configs that fetch tokens from a URL or a file named inside
  the JSON, so whoever can write the file chooses the credential source. Executable-sourced credentials stay off, because
  `GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES` is never passed.
- Follow-up: a `file` secret kind (hub-held, written per run into the profile's 0700 folder,
  path exported, removed afterwards, contents scrubbed) and non-secret settings fields.

## Sign-in sheet (2026-12-14)

> **History:** removed with the key on 2026-12-23.

The key file is now a sealed `file` secret (`service_account_key`, `kind: "file"`, `GOOGLE_APPLICATION_CREDENTIALS`): kept with the other secrets and written to a private file only for a run, instead of a path typed by the member. The keystore key changed with it (`service_account_key_path` held a path, not a key), so a profile made before this signs in once more. Materializing the file is the node runner's job.

## Google account sign-in (2026-12-23)

One way in, `auth.flow` `oauth_pkce`, read again in the published `firebase-tools@15.39.0` package (`lib/commands/login.js`, `lib/auth.js`, `lib/command.js`).

The client is Google's own, the one built into firebase-tools: none of Pill's, and no secret of it copied here (the first audit's reason to drop it). No `oauth` block is declared: the program brings its own.

1. `login_args` `login --no-localhost`. With no TTY, `command.js` sets `nonInteractive`, and `login` takes the branch that returns before both consent questions (Gemini, usage analytics), so `usage` is never set and analytics stays off. `loginRemotelyStart` prints a session ID (the first five characters of a UUID) and an `https://auth.firebase.tools/login?code_challenge=...` page, keeps `{ sessionId, codeVerifier }` as `tempLoginState` in the profile's configstore, and exits 0. Nothing listens.
2. `login_complete_args` `login {code}`. `login [auth_code]` reads that state first, exchanges the code with the stored verifier, keeps `user` and `tokens` in the same file, deletes `tempLoginState`, and exits 0. A wrong code deletes the state too and exits 1: the sign-in starts again from the first step.

- The setup sheet shows the session ID beside the code field, as Google's page does, so the member sees both are the same sign-in.
- The code is an argument, the only way firebase-tools takes one. It is filled in on the profile's machine as the program starts, never sent back, logged or recorded, and scrubbed from what it prints. While that one command runs (a second or two), other processes of the machine can read it in the process list; it works once, and only with the verifier in the profile's own folder. One that starts with `-` is refused, so it is never read as a flag.
- The sign-in is kept in `$XDG_CONFIG_HOME/configstore/firebase-tools.json`, the profile's own: readable by the node's user, not sealed by Pill.
- `logout_args` `logout`: revokes the refresh token and removes the account.
- It acts as the member, with all of the member's own roles on every project. A Read-only profile is held by Pill alone (see [Read-only](#read-only)).

**No key of the member's own.** The service account key was removed on the owner's decision: a Google account alone. A profile that signed in with a key before then is read as a Google account's: its key is given to no run, stays sealed on its machine until the profile is removed, and its owner signs in once with an account.

### No Pill server in the sign-in or data path

Hard invariant (owner, 2026-12-22): Pill Technologies OÜ runs nothing that takes part in this sign-in or
in the calls made with it, and has no way to see the member's Firebase sign-in or data.

- **No Pill redirect, client, broker or proxy.** No `pill.dev` or `pill.link` address is a redirect URI,
  and there is no OAuth client of Pill's, no token broker and no server-side proxy. The client is Google's
  own public one, inside `firebase`; the page that shows the code is Google's (`auth.firebase.tools`).
- **Sign-in.** The member approves on Google's page in their own browser and pastes its code into Pill. The
  code goes over the member's own hub to their own machine, once. There `firebase` exchanges it with Google
  directly (`accounts.google.com`). The hub is the member's, self-hosted; it hands the code on and keeps it nowhere.
- **What is kept.** The sign-in stays on that machine, in the profile's own folder (`$XDG_CONFIG_HOME/configstore`). It is
  never sent to the hub, nor to Pill.
- **Data.** `firebase` calls Google's APIs from that machine. What a command prints goes to the member's own hub
  and to the thread that asked for it, so to the model provider the member chose for that thread; never to Pill.
- **The one Pill service that may carry traffic.** With the optional `pill.link` relay on (off by default), a
  remote screen reaches the member's hub through it, a pasted code and a thread's text included. That traffic
  is end-to-end encrypted between screen and hub with keys the relay never has: it passes ciphertext it
  cannot read (`SECURITY.md`, "Remote relay").

`google_cloud_and_firebase_sign_in_with_a_google_account_alone` (`crates/plugin/tests/integration_manifest.rs`)
fails if either manifest gains an OAuth client of its own or names a Pill host.

### Blocked for agents

| Blocked for agents | Why |
|---|---|
| `login`, `login:add`, `login:use`, `login:list`, `logout` | Sign another account in, change which one a profile uses, list them, or sign it out. The owner's own steps are held to no blocked list. |
| `mcp`, `experimental:mcp` | The program's own MCP server, on standard input and output. Its core tools are always loaded and include `firebase_logout` and `firebase_login` (`lib/mcp/tools/core/index.js`), so a call that piped it input could sign the owner out or start another sign-in past the entries above; its other tools deploy and write, past the Read-only list. `lib/bin/firebase.js` starts it for exactly these two words. |
| `--token`, `--account` | Run a call as another account than the profile's. |

## Read-only

A Google account carries all of the member's own roles, so nothing at Google holds a Read-only profile to reading: Pill does.
`runtime.tier_subcommands.read_only` holds a Read-only grant or profile to these commands, the command first
with no flag before it: `projects:list`, `apps:list`, `apps:sdkconfig`, `apps:android:sha:list`, `functions:list`, `functions:log`, `functions:kits:list`, `firestore:databases:list`, `firestore:databases:get`, `firestore:indexes`, `firestore:locations`, `firestore:operations:list`, `firestore:operations:describe`, `firestore:backups:list`, `firestore:backups:get`, `firestore:backups:schedules:list`, `database:instances:list`, `database:get`, `database:settings:get`, `remoteconfig:get`, `remoteconfig:versions:list`, `ailogic:config:get`, `ailogic:providers:list`, `ailogic:templates:list`, `ailogic:templates:get`, `ext:dev:list`, `ext:dev:usage`, `target`, `experiments:list`, `experiments:describe`, `help`.

Read in the published `firebase-tools@15.39.0` package (2026-12-22), and again wherever 16.0.1 differs (2026-12-31): the commands registered in `lib/commands/index.js` with its default
experiments, then each listed command's own file, its helpers and the API calls they make. Each one only reads, but for the project lookup
under [the limits](#what-the-list-cannot-hold).

At Read-only these flags are refused too (`blocked_flags` with `tier: "read_only"`):

- `-o`, `--output` (`database:get`, `remoteconfig:get`) and `--out` (`apps:sdkconfig`): write a file anywhere the node's
  user may write. The same commands print their answer without them. `-o` is also read inside a group of short flags, so a project is
  named with `--project <id>`, not `-P<id>`.
- `--open` (`functions:log`): opens a browser on the machine.
- `--issue-id` (`crashlytics:events:list`): refuses the `crashes.new` trigger, which is not held to the list above (`trigger_level_allows`
  in `crates/hub/src/integrations/routine_triggers.rs`) and may turn the Crashlytics API on.

Left to Standard on purpose, though each reads by name:

- **They can turn an API on for the project first** (`ensureApiEnabled.ensure`, a `services:enable` call where it is off):
  `hosting:sites:list`, `hosting:sites:get`, `hosting:channel:list`, `apphosting:backends:list`, `apphosting:backends:get`,
  `apphosting:secrets:describe`, `functions:secrets:get`, `functions:secrets:describe`, `ext:list`, `ext:info`, `dataconnect:services:list`,
  `dataconnect:sql:diff`, `developerknowledge:*`, and since 16.0.0 `crashlytics:issues:get`, `crashlytics:events:list`,
  `crashlytics:events:get`, `crashlytics:reports:list`, `crashlytics:reports:get` and `crashlytics:heapdumps:status`.
- **They look up the project's number first, which can turn on the Cloud Resource Manager API** (`needProjectNumber` in
  `lib/projectUtils.js`, then `getProject` in `lib/management/projects.js`, which calls `ensureApiEnabled.bestEffortEnsure`):
  `remoteconfig:rollouts:list`, `remoteconfig:rollouts:get`, `remoteconfig:experiments:list`, `remoteconfig:experiments:get`,
  `appdistribution:testers:list`, `appdistribution:groups:list`, and `appcheck:services:list|get`, `appcheck:providers:list|get` and
  `appcheck:apps:list`, on by default since 15.40.0.
- **They print or save secrets or accounts**: `functions:secrets:access`, `apphosting:secrets:access`, `functions:config:get`,
  `functions:config:export`, `auth:export` (password hashes), `appcheck:debugtokens:list` (`--local` prints the tokens kept on the machine).
- **They run or write project files**: `functions:lifecycle:list` (loads the codebase, so runs its code), `ext:export`,
  `appdistribution:testcases:export`, `emulators:export`, `use` (changes the active project), `database:profile` (asks for permission to
  change the database).
- `ext` alone prints each installed extension's parameters; `open` and `hosting:channel:open` open a browser.

### What the list cannot hold

- The same project lookup, and so the Cloud Resource Manager API turned on where it is off, is still reached two ways a list of commands
  cannot see: any listed command given a project by its number (`--project 123456789`, `lib/command.js#L262`), and `database:get` or
  `database:settings:get` with no `--instance` when Firebase answers 404 for the project (`getFirebaseProject` falls back to
  `getProject`). It turns on that one API, for an account allowed to, and changes nothing else. Name a project by its ID, and an instance.
- It is by command. A listed command reads whatever the account may read, in every project it reaches, live Realtime Database data
  (`database:get`) included.
- `database:get` runs only on the machine that keeps the profile. firebase-tools wants its path to start with `/`, and a call from another
  machine or a sandbox may name no such path, at any level.
- `functions:list --json` includes each function's plain environment variables, as `gcloud functions describe` does. A value kept in
  Secret Manager shows as its name alone; one written into a plain variable is shown.
- A Read-only profile made before this list ran any command its service account's roles allowed. It is now held to the list as well.
- A command Google adds later is refused at Read-only until it is read and listed. The list is re-checked with each new pin.

`a_read_only_firebase_account_runs_its_reads_alone` (`crates/hub/tests/integrations_proxy.rs`) and
`firebase_reads_alone_at_read_only` (`crates/plugin/tests/builtin_blocked_flags.rs`) hold it.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 15.39.0: `firebase deploy` in an empty folder fails with "Not in a Firebase app directory (could not locate firebase.json)". The global `-c, --config <path>` names `firebase.json`, so the deploy example passes it with `--project`.

## Version 16.0.1 (2026-12-31)

Package `0.4.0`. The published `15.39.0` and `16.0.1` packages were compared file by file.

**Unchanged:** `lib/api.js` (so the hosts), `lib/auth.js`, `lib/commands/login.js`, `lib/fetchMOTD.js`, `lib/track.js`, `lib/bin/firebase.js` and `lib/bin/cli.js`. The sign-in, the telemetry and update switches and `permissions.network` stand as audited. Every blocked command is still registered.

### Crashlytics reads now turn an API on

16.0.0 sends every Crashlytics request through `crashlyticsRequest` (`lib/crashlytics/utils.js`), which first calls `ensureApiEnabled.ensure`. Run in a cloud sandbox on the pinned package, with Service Usage and Crashlytics answered by a local stand-in that said the API was off, `crashlytics:reports:list` sent:

```
GET  /v1/projects/123456/services/<crashlytics>
POST /v1/projects/123456/services/<crashlytics>:enable
GET  /v1alpha/projects/123456/apps/1:123456:android:0a1b/reports
```

With the API on, there was no `POST`. No command on the Read-only list may turn an API on, so the six Crashlytics reads moved to Standard, where the others that do so already are (settled 2026-12-31: Read-only changes nothing in a member's project, with no exception for a caller). The setup sheet's list of what each level may do says the same. The `crashes.new` trigger needs Standard too (see [Triggers](#triggers)).

### Breaking changes and new commands

| Change | Here |
|---|---|
| Node 20 dropped. On Node 20.20.2 every call exits 1: "Firebase CLI v16.0.1 is incompatible with Node.js v20.20.2". | `setup_note` says Node.js 22 or newer. |
| Dart functions: only an allowlist of the host's variables reaches `dart run build_runner build`; Dart SDK 3.13.3 or newer. | A hardening, behind an experiment that is off. Pill's runs pass few host variables anyway. |
| `firebase.json`: the top-level `firebase` and `rules` keys, `functions.configDir` and `emulators.apphosting.startCommandOverride` are no longer read. Task queue names are checked before a deploy. | A project that uses them must change its own file. Name the project with `--project`, as the notes already say. |
| Emulators need Java 25. | Emulators are blocked. |
| Requests carry `x-goog-user-project` for the active project, and are sent again without it when Google refuses it for want of `serviceusage.services.use`. | Same hosts. API quota counts against the member's own project. |
| `appcheck:services:*`, `appcheck:providers:*` and `appcheck:apps:list` on by default (15.40.0). | Standard: each looks up the project's number, which can turn the Cloud Resource Manager API on. `appcheck:services:set ... enforced` can cut off live apps, so a safety note asks first. |
| `ailogic:*` and `developerknowledge:*` (on by default since 15.39.0). | As audited: four `ailogic` reads on the Read-only list, unchanged in 16; the rest at Standard. The commands that change live AI features are named in a safety note. |
| `crashlytics:issues:update` and `crashlytics:notes:*`, behind the `crashlyticswritecli` experiment. | Off: `experiments:enable` is blocked, and Pill passes no experiment variable. |
| `ext` and `ext:*` deprecated; Extensions shuts down on 2027-03-31. `database:instances:list` always prints a table without `--json`. | Noted. `ext:dev:list` and `ext:dev:usage` still only read. |
| 16.0.1 fixes Application Default Credentials in the standalone binary. | Not used: Pill installs the npm package. |

### Dependencies

`npm audit` on a clean install of the pinned package (2026-12-31) reports 3 moderate findings, all through `glob` and `minimatch` (denial of service and pattern matching), and none high or critical. Its only offered fix is a downgrade to 13.11.2.

### The pinned release, run by the node

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it (it answered `16.0.1`) and ran `projects:list --json` as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with the run's real proxy in place. Result: exit 1, `Failed to authenticate, have you run firebase login?`. Firebase signs in through the browser, so the run had no account and stopped at its own sign-in check. This shows that 16.0.1 installs, starts and answers in JSON under Pill's confinement. It does not show a signed-in call going through the proxy, so that was traced on its own.

**Proxy trace** (2026-12-31, the npm package on Linux with Node 24.23.0, outside Pill's confinement): with a made-up stored sign-in and `HTTPS_PROXY` pointed at a logging CONNECT proxy, `projects:list --json` asked the proxy for `www.googleapis.com` (the token refresh), `firebase.googleapis.com` (the API call) and `firebase-public.firebaseio.com` (its message of the day, which Pill's `CI` turns off). The command then failed, as a made-up sign-in must (exit 2, `Failed to list Firebase projects`). So 16.0.1 still sends its sign-in and API calls through a run's proxy, and `"proxy_allowed": true` stays. A call with a real account from elsewhere has not been run at this version.

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `firebase --version` ran on the machine itself and held in an AppContainer. A held call took about 20 seconds against 3: access to its whole install is given for that one call and taken back after it. No sign-in was made there. **Triggers** (`poll`) run held in an AppContainer on the PC that keeps the integration too, and need the network: on Windows that takes the one-time administrator setup (`pill-node setup-windows-confinement`), without which each poll is refused. No trigger was run there.
