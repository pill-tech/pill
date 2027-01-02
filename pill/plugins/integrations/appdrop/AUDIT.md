# AppDrop: audit

`dev.pill.appdrop` · package `0.1.0` · audited 2026-12-19.

| | |
|---|---|
| Upstream | https://github.com/expo/appdrop (folder `packages/appdrop`), as npm names it; not public, so the link answers 404 (see [Provenance](#provenance)) |
| Source read | https://www.npmjs.com/package/appdrop/v/0.14.1 (the published package) |
| License | `MIT` |
| Program | `appdrop` (a Node script, `cli.mjs`) |
| Pinned | `0.14.1` via `npm` (`appdrop`) |
| Catalog | `software_cloud` / `app_hosting` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux; reachable from other machines and sandboxes (`proxy_allowed`) |

## What it does

AppDrop turns an app build (`.ipa`, `.apk`, `.aab`, `.apks`, a zipped Mac `.app`, `.dmg` or `.pkg`) into one link, `https://appdrop.app/d/<id>`, that anyone can open on their device to install it. Android and Mac recipients download the file. iPhone recipients pair once in AppDrop's companion app; AppDrop's server then relays their own Apple sign-in and signs the app for their device on a virtual Mac, without keeping their Apple ID password. A new version is published to the same link with that link's private update key (`manageKey`), and people who installed it are offered the update.

It fits personal builds and sharing with friends and family without TestFlight, App Store Connect or Play Console. It is not a store release channel, and not for automated simulator or emulator testing (Run Cloud does that).

## Provenance

npm `appdrop@0.14.1`, whose `package.json` names https://github.com/expo/appdrop (`packages/appdrop`) as its source, binary `appdrop` → `cli.mjs`, install scripts off (`allow_scripts: false`; the package declares none for install, only `test` and `prepack`).

Tarball SHA-256 `d11984dda2479f9b6e52d48ded450df25b0e52cacb0da0f1b653289d8bde23bb`, re-computed from the registry download and matched.

That repository is not public: GitHub answers 404 for it (checked 2026-12-31), and npm carries no provenance attestation for this version. What was read is the published package itself, which is plain, unminified JavaScript under the MIT license.

The tier stays `open_source_cli`: the program that runs is MIT licensed and its whole source is in the package, where anyone can read it. What is missing is the repository's history and any proof that the package was built from it. `upstream_repo` stays as npm names it: it credits the publisher, and the daily audit asks that repository every time. Revisit both if Expo opens the repository, names another one or changes the license.

The package has **zero npm dependencies**: nine files (`cli.mjs`, `lib.mjs`, `chat.mjs`, `chat-image.mjs`, `android.mjs`, `artifact-types.mjs`, `macos.mjs`, `agent-chat.md`, `README.md`), all read in full. It needs Node 18 or later (`engines.node`).

## Subprocesses

- `/usr/bin/ditto -c -k --sequesterRsrc --keepParent <App.app> <tmp>/App.zip`: only on macOS, only to zip a Mac `.app` folder before upload (a ten-minute limit, then the zip is deleted). Elsewhere a `.app` folder is refused with "zip it first".
- `git symbolic-ref --short -q HEAD` and `git rev-parse --short HEAD`: to label a build with the current branch when no `--label` is given (five-second limit; a failure just means no label).
- `/usr/sbin/scutil --get ComputerName`: only inside `login` (blocked, below).

Nothing else is spawned. No shell is used (`execFile` with an argument list).

## Network

Everything goes to one host, `appdrop.app` (`permissions.network`), over HTTPS:

- `POST /api/drops` with the app's name, bundle id, version, icon and label: creates a link and answers its id, a one-time upload token and the link's update key.
- `POST /api/drops/{id}/versions` with `Authorization: Bearer <update key>`: starts a new version of an existing link.
- `PUT /api/drops/{id}/ipa` (iPhone) or `PUT /api/drops/{id}/file` (Android, Mac) with `Authorization: Bearer <upload token>`: the build itself, in one request up to 90 MiB, else in 50 MiB parts sent in order (`?part=<n>&parts=<count>&size=<bytes>`). The server's limit is 500 MB.
- `GET /api/drops/{id}/crashes` and `GET /api/drops/{id}/crashes/{crashId}` with the update key: crash reports testers chose to share (kept 30 days).
- `/api/account/cli/*`, `/api/account/claim` (account linking) and `/api/drops/{id}/chat*` (chat): reached only by `login`, `logout`, the account offer after an upload, and `chat`. `login`, `logout` and `chat` are blocked (below).

## Settings it reads

- `APPDROP_HOME`: where it keeps `drops.json` (each link it created, with its update key, written `0600`) and `account.json`. Pill points it at the profile's own folder (`profiles.config_dir_env`), so it never reads or writes `~/.appdrop`.
- `APPDROP_ORIGIN`: another server instead of `https://appdrop.app`. Pill never sets it; runs start from a cleared environment, and Pill's own publish path refuses it.
- `APPDROP_MANAGE_KEY`: an update key. Never set by Pill; the hub keeps each key sealed and uses it only in its own requests.
- `APPDROP_CONVERSATION`: binds a chat to a conversation. Never set by Pill; `chat` is blocked.

## Telemetry and updates

No telemetry, analytics or update check in the package. `no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands (`runtime.blocked_subcommands`)

- `chat`: connects a link to an agent conversation that the server wakes from outside (`chat connect`, `chat watch`), and reads the update key from the environment or the saved links. An inbound wake path and a conversation binding are not allowed.
- `login`, `logout`: link this machine to an AppDrop account (a device approval link, then a saved session) and hand every saved update key to that account. Account linking is the owner's, outside Pill.
- `links`: prints every saved link with its update link (`…/manage#<key>`), which publishes to it.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a longer flag by its exact name before `=` in any ASCII case, at every level unless a level is named, also behind leading flags and after `--`. Dotted forms (`--origin.x`) are refused whole by `runtime.block_dotted_flags: true`. `safety_notes` names them all.

- `--origin` (global): another server, which would receive the build and the update key.
- `--chat` (global): connects the upload to a chat (see `chat` above).
- `--key` (global): an update key in the command line, and so in the transcript.
- `--token` (global): an account grant from AppDrop's own MCP server, in the command line.
- `--out` (read-only level): `crashes --out <dir>` writes each crash report as a file. A Read-only grant only reads.

Verified against `lib.mjs` 0.14.1: its argument parser reads `--origin`, `--key`, `--token`, `--label`, `--update` and `--out` both as `--flag value` and `--flag=value`; `--chat` takes no value. It rejects unknown flags, so no other spelling (camelCase, abbreviation) reaches it.

## Levels (`runtime.capability_tiers`, `runtime.tier_subcommands`)

- Read-only runs `crashes` alone (listing crash reports of a link whose key is saved in the profile).
- Standard runs everything not blocked: uploading a new link or a new version (`--update <link>`), `crashes`.

## Output redaction (`runtime.output_redaction`)

With `--json` a new link's output includes `manageKey`, `manageUrl` (`…/manage#<key>`) and `claimUrl` (`…/claim#id=…&key=…`), each of which publishes to the link or claims it into an account. Every run's output is scrubbed of the `"manageKey": "…"`, `"manageUrl": "…"` and `"claimUrl": "…"` pairs, and of any `/manage#…` or `/claim#…` fragment wherever it appears, before it leaves the machine. Any line suggesting `npx appdrop … chat`, with or without `-y` (the package's prompts to connect a link to an agent conversation, and its usage text), is scrubbed too, and agents are told never to run `npx appdrop` or `appdrop chat` in a shell.

## Pill's own publish path

Agents are pointed at three tools rather than running the program directly:

- `integration_appdrop_publish`: reads the build's name, bundle id, platform and version offline on the machine or cloud sandbox where the build is (the pinned package's own readers, no network), asks `https://appdrop.app` for a link or a new version from the hub, then uploads the file from where it is. The one-time upload token reaches that machine only on the helper's standard input, never in its arguments or environment, and is scrubbed from any error. The address is fixed to `https://appdrop.app`, with no override and no redirects followed. A build is read only from inside the folders the calling thread may read, with links resolved and none leading outside, up to 500 MiB.
- `integration_appdrop_drops`: lists the links published from the calling project (name, bundle id, platform, version, share link), never a key.
- `integration_appdrop_crashes`: reads a link's crash reports from the hub.

The update key is kept only on the hub, sealed with XChaCha20-Poly1305 under the hub's master key and bound to its project, link, bundle id and platform, so a key copied to another row does not open. It is saved only after an upload succeeds, is never sent to a machine or sandbox, never printed, and each project sees only its own links.

- **The file that was checked is the file that is read.** The node passes the build's device and inode numbers as it checked them; the helper opens a file once without following a link, holds it to those numbers and reads only through that handle, and checks a Mac `.app` bundle's folder again right before zipping it. A build swapped for another file or a link in between is refused.
- **Nothing left running.** The helper runs in its own process group, killed whole (a Mac bundle's `ditto` included) when it runs out of time; each upload request is given time by its size (10 to 30 minutes) within an hour for the whole upload.
- **A replaced link keeps working.** Publishing with `new_drop: true` keeps the earlier link and its update key, marked as replaced: people who installed from it keep it, and its crash reports stay readable by its id. Each project has one current link per app and platform, and two publishes of one app at once are taken one after the other.
- **Share links are always `https://appdrop.app/d/<id>`**, made from the link's id whatever the server answers. A crash report read in full is said up to 64 KiB by default (`max_kb`, at most 256), saying whether it was cut.

## Webhooks and listeners

None. The manifest declares no triggers (see [Why no trigger](#why-no-trigger)); crash reports are pulled on request. `chat`, the only part of the package that waits on the server for messages, is blocked.

## Why no trigger

`triggers_policy: "none"` (`no_upstream_read_api`, the nearest of the reasons there are). The program could be polled: `appdrop crashes <link> --json` prints an array of reports and changes nothing. What is missing is the key. AppDrop gives a link's reports only to its update key, which also publishes to the link (`lib.mjs`, `keyFor`). Pill keeps that key sealed on the hub and never sends it to a machine, so for every link published through `integration_appdrop_publish` the command ends in `No key for <link>`. Passing the key as a parameter would put it in a routine's text and on a command line. A poll of new reports belongs on the hub, where `integration_appdrop_crashes` already reads them.

## Profiles

Single profile. `APPDROP_HOME` is the profile's own folder; nothing is read from or written to `~/.appdrop`.

Since 2027-01-02 a call from another machine or a sandbox has one of its own, in the profile's `elsewhere` folder with its other folders, kept from one such call to the next. `account.json` names the server AppDrop sends its requests to, and `drops.json` the key of each link, so a run on this machine never reads what such a call wrote (by reading the source, not run). A link made on this machine is so updated or removed from this machine alone, and one made from elsewhere from elsewhere. The node's first start that does this moves what it finds in the profile, `drops.json` and `account.json` among it, to `integrations/set-aside/appdrop-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead. To go on updating a link made before, copy `drops.json` back once you have looked at it: nothing says which call wrote it.
## Advisories

OSV query for `npm:appdrop@0.14.1` on 2026-12-19: no known vulnerabilities. OSV is the only advisory source: the upstream repository is not public, so it has no GitHub security advisories to read. The daily audit still asks for them, and counts them if the repository opens.

## Notes

- No install scripts and no dependencies, so nothing floats at install.
- A `.app` folder is zipped only on macOS; on Linux, zip it first.
- An `.apks` archive needs a split-APK installer on the recipient's phone; AppDrop refuses it unless `--force` is passed with `--update`.
