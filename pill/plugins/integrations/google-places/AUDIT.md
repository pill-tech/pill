# Google Places: audit

Audited 2026-12-14. The upstream was checked in a clean cloud sandbox, with source review on the pinned tag.

| | |
|---|---|
| Upstream | https://github.com/openclaw/goplaces (Go module path `github.com/steipete/goplaces`) |
| License | `MIT` (GitHub license API and the repository's `LICENSE`) |
| Program | `goplaces` (open_source_cli, runtime `cli`) |
| Pin | `github_release` `v0.5.1` (published 2026-12-05, the latest release), `no_auto_update: true` |
| Auth | `api_key_guided`: one secret, `GOOGLE_PLACES_API_KEY` |
| Category | `everyday_personal` / `health_rides`, named "Google Places" |

## Provenance

Release `v0.5.1` ships one archive per platform plus `goplaces_checksums.txt`. Every SHA-256 below was computed in the sandbox from the downloaded file. Each matches `goplaces_checksums.txt` (`sha256sum -c`: all OK) and the digest GitHub records for that asset.

| Pill target | Asset | SHA-256 |
|---|---|---|
| `darwin_arm64` | `goplaces_0.5.1_darwin_arm64.tar.gz` | `3cf161c4649d4a75f4b6fed4b114b39b4d0e3c001435ad63706724b42ba9ab37` |
| `darwin_x86_64` | `goplaces_0.5.1_darwin_amd64.tar.gz` | `7af9d58f1a7f26d9910ed7471cc2b3752e390fe9f268be5ca9c3ea903aabb0fd` |
| `linux_x86_64` | `goplaces_0.5.1_linux_amd64.tar.gz` | `ad33f744eda3b4eb8e0711b3f2d512b49ac3d69e5fe4cc509fcd1e1b6398bbc3` |
| `linux_arm64` | `goplaces_0.5.1_linux_arm64.tar.gz` | `8785b7225291c6d040f127c1fe3e3823970fa71aa02260d61174d98d5126e484` |
| `windows_x86_64` | `goplaces_0.5.1_windows_amd64.zip` | `849df2a0d6b0a3223b370a391596f1ab5a57b38d1a30459707e0d8863aea39ad` |

Not pinned: `goplaces_0.5.1_windows_arm64.zip` (`cd7268ee58c6971be5d9aeca60841052a583b8d713e571be855c628ceb8c2f7d`). Pill's `PlatformTarget` has no `windows_arm64` (`crates/plugin/src/installer.rs`), so there is nothing to pin it under.

### Archive layout and `asset_pattern`

- Every `.tar.gz` holds one file at its root: `./goplaces`.
- Every `.zip` holds one file at its root: `goplaces.exe`.

`asset_pattern` is left out. One pattern names one path on every platform, and no placeholder adds `.exe`, so `goplaces` would be wrong on Windows; with no pattern pinned, the node takes the shallowest file named `goplaces` (`goplaces.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead.

## Command line, flags and what is blocked

The CLI is built on `alecthomas/kong` v1.17.0 (`internal/cli/root.go`, `internal/cli/run.go`). Kong matches long flags by their whole name only, with no prefix abbreviations. The sandbox checked this against the real `linux_amd64` binary (`goplaces --version`: `0.5.1`): `--api-ke=x` fails with `unknown flag --api-ke, did you mean one of "--api-key", "--api-key-file"?` and `--base-ur=...` with `unknown flag --base-ur`, both exit 80. No flag declares a `short:` letter, so `-h` is the only short flag. The only kong `aliases` are `--radius` for `--radius-m`, which is harmless.

Global flags (`GlobalOptions`) and what Pill does with each:

| Flag | Env | What it does | Pill |
|---|---|---|---|
| `--api-key` | `GOOGLE_PLACES_API_KEY` | The key | **blocked**. The key reaches the program only as the sealed secret's env. A key on argv would show in process lists. |
| `--api-key-file` | none | Reads the key from a file path | **blocked**. Agents never point it at a file. |
| `--base-url` | `GOOGLE_PLACES_BASE_URL` | Places API base (default `https://places.googleapis.com/v1`) | **blocked**. It would send the key to another host. |
| `--routes-base-url` | `GOOGLE_ROUTES_BASE_URL` | Routes base (default `https://routes.googleapis.com`) | **blocked**, same reason |
| `--directions-base-url` | `GOOGLE_DIRECTIONS_BASE_URL` | Directions base (default `https://routes.googleapis.com`) | **blocked**, same reason |
| `--timeout`, `--json`, `--no-color`, `--version` | none | Output and timeout | allowed |

The three `*_BASE_URL` variables can't be set through Pill either. Pill passes only the profile's own variables, its baseline and the short safe list from the node (docs/plugins/integration.md, "The environment a program gets"). The manifest sets none of them.

The client also refuses cross-origin redirects (`internal/places/redirect.go`), so the `X-Goog-Api-Key` header never follows a redirect to another host.

## Read-only

The subcommands are `autocomplete`, `nearby`, `search`, `route`, `directions`, `details`, `photo` and `resolve`. Every one is a read against Google:
- `places:autocomplete`, `places:searchNearby` and `places:searchText`: POST queries.
- `GET places/{id}`: place details.
- `GET .../media?skipHttpRedirect=true`: returns a photo URL, never downloads it.
- `computeRoutes`: routes and directions.

None writes anything to Google or to disk: no `os.Create`, `WriteFile`, `OpenFile` or `MkdirAll` anywhere in the non-test source. `capability_tiers` is `["read_only"]`. There is no `blocked_subcommands`, because there is nothing to block.

## Telemetry and updates

None. The source has no telemetry, analytics or update-check code, and no host beyond the two Google APIs. There is no self-update command. `env_overrides` is empty, and Pill's baseline applies.

## Network

`places.googleapis.com` and `routes.googleapis.com`. These are the only defaults in the source (`internal/places/client.go`, `internal/places/route.go`, `internal/cli/root.go`). Photo URLs that `photo` returns point at Google's image CDN, but goplaces never fetches them (`skipHttpRedirect=true`).

## Credentials and setup

- `create_url` `https://console.cloud.google.com/apis/credentials`: HTTP 302 to Google sign-in, continuing back to the same page (checked 2026-12-14). This is upstream's own documented step (`docs/api-key-setup.md`, "APIs & Services → Credentials").
- `setup_url` `https://developers.google.com/maps/documentation/places/web-service/get-api-key`: HTTP 200.
- The vendor's label is "API key". `permissions.read_only` names the two API restrictions upstream recommends: "Places API (New)" and "Routes API".
- `setup_note` says to turn those two APIs on, which the form says nowhere else. Restricting the key to them is said at its link.
- `pattern` `^AIza[0-9A-Za-z_-]{35}$` is the shape of a Google API key.

### `test_args`

`["autocomplete", "coffee", "--limit=1", "--json"]` makes one Autocomplete (New) request. That is billed under Google's "Autocomplete Requests" SKU, an Essentials SKU with 10,000 free events a month (Places API usage and billing page, checked 2026-12-14). So a setup test costs nothing in practice. No goplaces command asks for an IDs-only field mask, which would be the one fully free SKU. In the sandbox, with no key, the same call fails with goplaces' "missing api key" error and exit 2 before any network call. That is the failure setup shows for a missing key.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks or listeners: the program never opens a socket to listen on.
- No TLS downgrades: no insecure flag exists, and no TLS variable is set.
- Reachable from elsewhere by default: like every connected integration, a call from another machine, a sandbox or an Isolated VM goes through the hub once its project has an access grant, and the owner can turn that off for the connection with the "Other machines and sandboxes" switch in Settings. Proxied calls get only scrubbed output, reach only the hosts `permissions.network` names, and the key stays on the hosting node.
- No artificial fences: the safety notes only repeat Google's own billing.

## Known gaps

- `windows_arm64` isn't offered (no Pill target).
- Google bills each call above the free monthly allowance to the member's own Cloud project. Pill does not meter it.
