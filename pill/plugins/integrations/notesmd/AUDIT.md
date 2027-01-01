# NotesMD: audit

`dev.pill.notesmd` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/Yakitrak/notesmd-cli |
| License | `MIT` |
| Program | `notesmd-cli` |
| Pinned | `0.3.9` via `github_release` |
| Catalog | `docs_files` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `Yakitrak/notesmd-cli` tag `v0.3.9`; macOS uses the universal `darwin_all` archive for both architectures.

Every SHA-256 computed from the downloaded file matches upstream `checksums.txt` and GitHub's release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `notesmd-cli_0.3.9_darwin_all.tar.gz` | `ff52f51085896b039acccaa6e659cf71d0953240c1a66f0ca585dd18b1542b13` | match | match |
| `darwin_x86_64` | `notesmd-cli_0.3.9_darwin_all.tar.gz` | `ff52f51085896b039acccaa6e659cf71d0953240c1a66f0ca585dd18b1542b13` | match | match |
| `linux_x86_64` | `notesmd-cli_0.3.9_linux_amd64.tar.gz` | `e0096bee0d21b3cf5e49d969632d7d4dff73f15764545b43db5ab0785205f053` | match | match |
| `linux_arm64` | `notesmd-cli_0.3.9_linux_arm64.tar.gz` | `e108f5bb4d3225ac8b42df3b15449b16a5728d48bfceace9bdfc1e7b8fd80e3f` | match | match |

## Telemetry and updates

No network calls, telemetry or update check (local file tool).

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

`open` (alias `o`) and `daily` (alias `d`, which `delete` also claims, so `d` is blocked outright). Both launch the Obsidian app through an `obsidian://` URI (`pkg/actions/daily.go`, via `open.Run`), and `daily` does so even with `--content`.

## Webhooks and listeners

None. The manifest declares no triggers, and no subcommand it allows opens an inbound listener or tunnel.

## Profiles

Single profile. NotesMD finds vaults through `os.UserConfigDir()` (`pkg/config/cli_path.go`, `obsidian_path.go`). On Linux that follows the profile's `XDG_CONFIG_HOME`. On **macOS**, Go ignores XDG and uses `~/Library/Application Support`, so NotesMD reads and writes the **Obsidian app's own vault registry**, `~/Library/Application Support/obsidian/obsidian.json` (`vault_registry.go`). There, `add-vault` and `remove-vault` change the member's real Obsidian setup, and `safety_notes` asks agents to confirm them. `set-default-vault` writes only NotesMD's own CLI config (`pkg/obsidian/vault_default_name.go`, `CliConfigPath()`), which on macOS is also under `~/Library/Application Support` and shared with the node user.

Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run: a vault path or a default vault it left would send a later run's notes, on the machine itself, to another folder. Such a call reads no vault on the machine either way, so the ones registered in the profile are no use to it. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/notesmd-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted: on Linux and Windows, add your vaults and set the default one again, on the machine itself. On macOS they are in the Obsidian app's own folder, and stay. Removing the profile deletes its part of it too.

## Advisories

OSV query for `Go:github.com/Yakitrak/notesmd-cli@0.3.9` on 2026-12-13: no known vulnerabilities.

## Read-only (2026-12-27)

Before this, a profile kept at Read-only ran anything not blocked: there is no sign-in here for a vendor to hold to reading. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

12 commands: `list`, `ls`, `list-vaults`, `lv`, `print`, `p`, `print-default`, `pd`, `search-content`, `sc`, `frontmatter`, `fm`.

Read from the source at tag `v0.3.9` and run on 2026-12-27 with the pinned linux_amd64 binary. After every listed command the vault and NotesMD's own settings were the same, and nothing was opened.

Left out:

- **What writes.** `create` (`c`), `move` (`m`), `delete`, `add-vault` (`av`), `remove-vault` (`rv`), `set-default-vault` (`sd`) and `set-default`.
- **`search` (`s`).** It opens the note it finds in Obsidian or `$EDITOR`, and has no way not to.

Blocked at Read-only, on commands that are listed:

- `-e`, `--edit`, `-d` and `--delete` on `frontmatter` and `fm`: they rewrite the note. `--print` still runs. `-e` and `-d` are refused inside any one-dash word, so a vault is given as `--vault Notes`, not `-vNotes`.
- `-e` and `--editor` on `search-content` and `sc`. On a terminal, `search-content` opens a lone match, in `$EDITOR` with these. An agent's run has no terminal, so it prints the matches, with or without `--no-interactive`.

Still open: `--vault` takes any folder's full path, so Read-only lists files and reads `.md` files wherever the machine's user can.
