# Foundry: audit

`dev.pill.foundry` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/foundry-rs/foundry |
| License | `(MIT OR Apache-2.0)` (workspace `Cargo.toml` says `MIT OR Apache-2.0`; the repository holds both `LICENSE-MIT` and `LICENSE-APACHE`) |
| Program | `forge` |
| Pinned | `1.11.0` via `github_release` |
| Catalog | `security_privacy` / `compliance_audits` · tier `open_source_cli` |
| Sign-in | `none`, with one optional secret: an Etherscan API key (`ETHERSCAN_API_KEY`) |
| Runs | `any_node` on macos, linux; reachable from other machines and sandboxes by default, though such calls fail (see Calls from other machines) |
| Levels | `read_only`, `standard`, `admin` |

## Provenance

GitHub Releases `foundry-rs/foundry` tag `v1.11.0` (published 2026-12-17, an immutable release built from commit `a85487150c92bfc121bd8e574288c60373253c0c`). Each `foundry_v1.11.0_<os>_<arch>.tar.gz` holds four programs at its root: `forge`, `cast`, `anvil` and `chisel`. This integration runs `forge` alone (`asset_pattern` `forge`); the other three are unpacked beside it and a call never names them. One path starts one, at `admin` only: `forge script --session --broadcast` hands the run to `cast wallet session` (`crates/script/src/wallet_session.rs`), which runs the `cast` beside `forge`, or one on `PATH` if none is there. Every `--session*` flag is refused below `admin` (see [Blocked subcommands and flags](#blocked-subcommands-and-flags)).

Every SHA-256 below was computed from the downloaded archive in a clean cloud sandbox and matches both the per-archive `foundry_v1.11.0_<os>_<arch>.sha256` file upstream publishes beside it and GitHub's release-asset digest. Upstream also publishes, per archive, a sigstore bundle (`.sigstore.json`), a GitHub build-provenance attestation (`.attestation.txt` points at `https://github.com/foundry-rs/foundry/attestations/<id>`) and an SPDX SBOM (`.spdx.json`); Pill does not verify those yet.

| Platform | File | SHA-256 | Upstream `.sha256` | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `foundry_v1.11.0_darwin_arm64.tar.gz` | `e87056580e00d4d1ba92b86e3f1b5020046fb8c88af9e5259e0f7b2594516b1a` | match | match |
| `darwin_x86_64` | `foundry_v1.11.0_darwin_amd64.tar.gz` | `1ab00315fddbf31718f5d26b21cc538a9cdcd3f42663a752d7476f0e094c93bb` | match | match |
| `linux_x86_64` | `foundry_v1.11.0_linux_amd64.tar.gz` | `efd0d8fedb6d8d07c33a66ce3743fe146b63d5f7f673f3e5b77538a0e9088b99` | match | match |
| `linux_arm64` | `foundry_v1.11.0_linux_arm64.tar.gz` | `cd35b56bfe3522b5cf2c60315ae687ae25a271abe0dcfbecd19712a3eb606c9c` | match | match |

Archives are 134 to 147 MB each, within a machine's default download and unpack caps. The Alpine (`alpine_*`) and Windows (`win32_amd64.zip`) builds are not pinned.

## Telemetry and updates

Foundry sends no usage telemetry, and the release's `Cargo.lock` holds no telemetry, error-reporting or self-update crate. Foundry updates through `foundryup`, a separate installer script that is not in the archive and that Pill never runs; `forge` has no subcommand that replaces itself. `no_auto_update` is `true`; Pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`.

What `forge` does fetch, as data: the Solidity compiler (`solc`) a project asks for, from `binaries.soliditylang.org` (and, for some older versions and platforms, GitHub release assets), installed by `svm-rs` into `~/.svm` or `$XDG_DATA_HOME/svm`; RPC endpoints and Etherscan (`api.etherscan.io`) only when a call or the project's tests name them; Git repositories for `install`, `update` and `init`. `permissions.network` lists the fixed hosts (`binaries.soliditylang.org`, `github.com`, `objects.githubusercontent.com`, `api.etherscan.io`); an RPC host is whatever URL the caller or the project gives, so none is listed, and the fork example takes `<rpc-url>`.

No `env_overrides` are set. Foundry has no variable that turns the `vm.ffi` cheatcode off: it ignores `FOUNDRY_FFI` and `DAPP_FFI` on purpose (`crates/config/src/lib.rs`, `FOUNDRY_ENV_IGNORED`), so only `foundry.toml` (or inline config) and the `--ffi` flag decide it. This was checked live: with `ffi = true` in `foundry.toml`, `FOUNDRY_FFI=false forge test` still ran `echo` through `vm.ffi`. See [Notes](#notes).

## Levels

- `read_only` may run only (aliases included): `build` / `b` / `compile`, `test` / `t`, `coverage`, `snapshot` / `s`, `inspect` / `in`, `config` / `co` (never `--fix`, which rewrites `foundry.toml`), `tree` / `tr`, `remappings` / `re`, `lint` / `l`, `geiger`, `flatten` / `f`, `equivalence` / `eq`, `selectors` / `se` `list` / `ls`, `collision` / `co` and `find` / `f`, `compiler resolve`, `cache ls`, `verify-check` / `vc` and `verify-bytecode` / `vb`. These read the project and may write build artifacts, caches and reports inside it (`out/`, `cache/`, `.gas-snapshot`, `lcov.info`), and none takes a key, signer or broadcast flag. `test`, `coverage` and `snapshot` still run the project's own Solidity, which can sign and send on its own through cheatcodes: see [Notes](#notes).
- `standard` adds `fmt`, `doc`, `init`, `install` / `i` / `add`, `update` / `u`, `remove` / `rm`, `reinit`, `clone`, `bind` / `bi`, `bind-json`, `eip712`, `clean` / `cl`, `cache`, `fuzz`, `script`, `create` / `c`, the rest of `selectors` / `se`, `soldeer`, `compiler` and `completions` / `com`. `script` and `create` only simulate here: every flag that sends or signs is refused (below).
- `admin` has no list: anything not blocked, including `verify-contract` / `v` (publishes source on Etherscan) and broadcasting.

A call with no subcommand (`forge --version`) is refused at `read_only` and `standard`, whose lists name subcommands; setup's own check runs no program (no `auth.test_args`: no flag may lead a call to a built-in whose levels list subcommands), so it proves the install alone.

## Blocked subcommands and flags

At every level:

- `lsp`: starts a language server, or opens VS Code (`--vscode`, `--code-path`).
- `exploit`: sends the contract's source to a hosted model gateway and is billed there.
- `properties`: runs whatever programs its `--agent-command` names.
- `soldeer login` and `soldeer push`: sign in to and publish packages on the Soldeer registry.

Below `admin` (refused at `read_only` and `standard`), on every subcommand: `--broadcast`, `--resume` (sends a script's pending transactions), `--unlocked`, `--ffi` (it turns the `vm.ffi` cheatcode on for the run, whatever `foundry.toml` says; checked live), and every key, wallet and signer flag the 1.11.0 parsers define (`crates/wallets/src/{opts.rs,wallet_raw/mod.rs,wallet_multi/mod.rs}`, `crates/cli/src/opts/tempo.rs`, `tempo/configurable_account.rs` and `crates/script/src/wallet_session.rs`), aliases included:

- raw keys and mnemonics: `--private-key`, `--private-keys`, `--mnemonic` and its alias `--mnemonic-path`, `--mnemonics` and its alias `--mnemonic-paths`, `--mnemonic-passphrase`, `--mnemonic-passphrases`, and the key prompts `--interactive`, `--interactives`;
- keystores: `--keystore`, `--keystores`, `--account`, `--accounts`, `--password`, `--password-file`;
- hardware, cloud and browser signers: `--ledger`, `--trezor`, `--aws`, `--gcp`, `--azure`, `--turnkey`, `--browser`;
- Tempo signers: `--tempo.access-key` (a raw access key), `--tempo.root-account`, `--tempo.sponsor-signer` and `--tempo.owner` (each takes `private-key://`, `keystore://`, `env://` and other signer forms);
- Tempo sessions: `--tempo.session` (signs with a live session's access key from `$TEMPO_HOME/wallet/store.json`), and every `--session*` flag (only `script` defines them): `--session` (it hands the run to `cast wallet session`, which creates a temporary access key, runs the script with it and revokes it after), its root signer `--session-private-key`, `--session-mnemonic`, `--session-mnemonic-passphrase`, `--session-hd-path`, `--session-mnemonic-index`, `--session-keystore`, `--session-account`, `--session-password`, `--session-password-file`, `--session-ledger`, `--session-trezor`, `--session-interactive`, and its policy `--session-root`, `--session-expires`, `--session-scope`, `--session-target`, `--session-selector`, `--session-spend-limit` (none parses without `--session`, which itself refuses to run without `--broadcast` or `--resume`);
- the short forms `-i` (`--interactive`), `-l` (`--ledger`) and `-t` (`--trezor`), only on `script`, `create` and `c`: elsewhere those letters mean other things (`doc -i` includes libraries, `init -t` names a template).

Flags that only shape a signer already chosen (`--mnemonic-index`, `--mnemonic-derivation-path` / `--hd-path`, `--from`, `--sender`, `--tempo.configurable-account`, `--tempo.configurable-access-key`, `--tempo.config`, `--tempo.eoa` / `--eoa`) are left alone: without one of the above, or `--broadcast`, nothing is signed with a key the caller names. A private key given as a flag would also sit in the process list; at `admin` prefer a keystore account. `--tempo.session` also reads `TEMPO_SESSION_ID`: Pill never passes it (a run inherits only a fixed list of variables such as `PATH` and `HOME`), but a project's `.env` can set it, as it can any variable (see [Notes](#notes)). With it set, every `forge script` run that is not `--resume` looks the live session up before it simulates, with or without any session flag (`preprocess` in `crates/script/src/lib.rs`, then `resolve_live_session_signer` in `crates/common/src/tempo/session.rs`): it opens the node user's Tempo Accounts store and retires the expired access keys in it, a write to that file. The session's key still signs only when broadcasting, and `create` refuses one.

At every level: `--evm-profile` (on `test`, `coverage` and `snapshot` it starts a local viewer server on `127.0.0.1` that answers any origin, opens speedscope.app in the browser and waits until stopped), `--flamegraph` and `--flamechart` (they open the drawing with the desktop's default app); `crates/forge/src/cmd/test/mod.rs` and `evm_profile_server.rs`.

## Webhooks and listeners

None. The manifest declares no triggers. The one `forge` listener in reach, the `--evm-profile` viewer server, is blocked at every level, as are `--flamegraph` and `--flamechart`, which open the desktop's default app. `doc` only writes a documentation site to `docs/` (1.11.0 has no `--serve`), and `lsp` (blocked) speaks over stdio. `test --watch` and `test --debug` (a terminal debugger) open nothing but run until stopped; the safety notes tell agents to avoid them. `anvil`, Foundry's local node, listens on a port, but it is not this integration's program and no allowed `forge` subcommand starts it.

## Profiles

Single profile, `xdg_env`. Two folders are not under the profile's XDG folders, said plainly:

- `~/.foundry` (keystores, RPC cache, a global `foundry.toml`) is read from the node user's home on every platform, shared with their own Foundry. A global `foundry.toml` there applies to Pill's runs too.
- `svm-rs` keeps compilers in `~/.svm` when that folder exists, else in `$XDG_DATA_HOME/svm` on Linux (the profile's own folder) or `~/Library/Application Support/svm` on macOS.

Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run. A `solc` such a call put in place of a kept one (`svm/<version>/solc-<version>`) was run by the next `forge build` on the machine itself, where nothing confines it: checked on 2027-01-01 with the pinned version on Linux. The call itself may start no `solc`, kept or not, so it loses nothing by an empty folder. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/foundry-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. On Linux, where the compilers are kept in the profile, `forge` downloads those it needs again, at the next build on the machine itself; on macOS they are in the member's own `~/Library`, and stay (Foundry is not offered on Windows). Removing the profile deletes its part of it too.

## Calls from other machines

Like every connected integration, Foundry is reachable from the owner's other machines and sandboxes by default (a project still needs an access grant), and the owner can turn that off with the "Other machines and sandboxes" switch in Settings. A call from elsewhere may only run the integration's own program and its install folder, and `forge` runs the `solc` compilers it downloads (and `git` for `install`, `update` and `init`), so such calls fail. Use it from threads on the machine the integration is set up on.

## Advisories

OSV queries on 2026-12-18 for `https://github.com/foundry-rs/foundry` at `v1.11.0`, and for commit `a85487150c92bfc121bd8e574288c60373253c0c`: no known vulnerabilities. The repository publishes no GitHub security advisories.

## Notes

- `forge test`, `coverage` and `snapshot` run the project's own Solidity with Foundry's cheatcodes, at every level, and nothing outside the project can turn them off:
  - a project whose `foundry.toml` sets `ffi = true` lets its tests run any program as the node user through `vm.ffi`;
  - `forge` loads the project's `.env` (and the working folder's) into its environment on start (`load_dotenv`, `crates/cli/src/utils/mod.rs`), so a test can read a key from there or from the environment with `vm.envUint` / `vm.envString`, sign a transaction with `vm.sign` and send it with `vm.rpc(url, "eth_sendRawTransaction", ...)`; it can read `ETHERSCAN_API_KEY` the same way and send it anywhere;
  - tests may read and write the files its `fs_permissions` grants and reach any RPC URL they name.

  Read-only means no key, signer or broadcast flag, not that unknown code never runs or never signs: before testing a repository you do not trust, check `forge config --json` for `"ffi": true` and look at its `.env` and test code.
- `cast`, `anvil` and `chisel` from the same archive are not exposed: a call cannot name them, and only `forge script --session` at `admin` starts `cast` itself (see [Provenance](#provenance)). Reading chain state with `cast` or running a local `anvil` node would be separate integrations, each with its own allowlist.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 1.11.0: `forge build`, `test`, `coverage`, `inspect` and `lint` all take `--root <PATH>`, so every quick example passes the project's root by absolute path.
