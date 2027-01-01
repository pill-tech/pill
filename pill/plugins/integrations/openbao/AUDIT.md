# OpenBao: audit

| | |
|---|---|
| Upstream | https://github.com/openbao/openbao (`bao`, Go; Linux Foundation fork of HashiCorp Vault) |
| License | `MPL-2.0` |
| Install | `github_release` v2.7.4 (published 2026-12-17; commit `d4c90227aed1b223f313500d5aaccef7c39fdc3f`) |
| Sign-in | `session_vault`: the member's token, checked with `bao token lookup`, kept as `BAO_TOKEN` for 300 s |
| Audited | 2026-12-13 on 2.7.3, again on 2.7.4 on 2026-12-30 (see Advisories); linux_amd64 build run in a sandbox (`--help`, `version`, `login`, `read`, `token lookup`; its `BAO_*`/`VAULT_*` variables read from the binary) |

## Pinned artifacts

Downloaded and hashed in a clean cloud sandbox. Every sum matches both GitHub's asset `digest` and OpenBao's own `checksums.txt` for v2.7.4 (upstream signs it, `checksums.txt.gpgsig`; the signature was not checked).

| Platform | File | SHA-256 | Program |
|---|---|---|---|
| darwin_arm64 | `openbao_2.7.4_darwin_arm64.tar.gz` | `b6eeaff4e61f884b497ce7eaf5324e9689747b93f5138dac9f53fdc915859791` | `bao` (archive root) |
| darwin_x86_64 | `openbao_2.7.4_darwin_amd64.tar.gz` | `e2a123f91a24b9c068ad5709c3fc5f81b716190a7129b7ec3497a55fc746115e` | `bao` (archive root) |
| linux_x86_64 | `openbao_2.7.4_linux_amd64.tar.gz` | `07da74902ea02b35acf06dd5e446e02fd8dd982f82ca06a0ae6c4e27a38d0cd4` | `bao` (archive root) |
| linux_arm64 | `openbao_2.7.4_linux_arm64.tar.gz` | `983ce6e4c9bc431d2f8767f72286bb4989859c3526ecc30c529d2c36a7c098b8` | `bao` (archive root) |

## Advisories: why 2.7.4 (2026-12-30)

2.7.4 fixes seven advisories that cover 2.7.3: two high (`GHSA-6746-jjxj-w8mv`, `GHSA-g232-fw5f-824v`), two medium (`GHSA-cqgp-rm3g-rc9g`, `GHSA-vpjc-grhc-rqh6`) and three low (`GHSA-p9wc-mwjq-cj66`, `GHSA-w9fh-5cq3-gq56`, `GHSA-xjrm-7q3h-qvj3`). They are in the server, which this integration never starts: moving the pin does not patch the member's own server, which its owner updates. None published covers 2.7.4.

The sections below were written from 2.7.3. What they rest on was checked again on 2.7.4:

- The help of all 123 commands is the same, and of the client's own code (`internal/command`, `internal/helper`) only `debug.go`, which is not on the Read-only list, changed between the tags.
- With the pinned linux_amd64 2.7.4 against a throwaway `bao server -dev`, an empty `HOME` and no token: `kv get` was refused (403), and printed the secret with each `-header` spelling below; `unwrap <wrapping token>` printed it too. `-mfa`, `?token=`, `token lookup <token>`, `write sys/wrapping/unwrap` and `read cubbyhole/response` were refused (403), and `-HEADER` and `-head` are no flags. A token file in `HOME` was used. `operator generate-root` and `operator rekey` with no token were refused.
- 16 of the 20 Read-only commands were run, and none printed a secret. `list` on a path with `../` or `?list=false` in it was still a list.
- `status -format=json` ends with 0 unsealed and 2 sealed, with `sealed` and `version` in both.

## Checks

- **TLS stays verified.** No `BAO_SKIP_VERIFY` / `VAULT_SKIP_VERIFY` (or
  any other TLS-weakening variable) in `env_overrides`; the audit script
  and Pill's manifest validator both refuse them. A private CA is the member's
  `BAO_CACERT`, not something the manifest sets.
- **Blocked:** `server`, `agent`, `proxy` (long-running listeners),
  `login` (plain `bao login` keeps the token in `~/.vault-token`, which
  every later run would use with no approval asked) and `unwrap` (reads a
  wrapped secret with no approval asked; see Blocked flags).
- **Token handling (host note for `unlock_args`).** Unlocking is
  non-interactive: setup asks the member for a token (pill's native secret
  prompt), the host passes it as `BAO_TOKEN` to
  `bao token lookup -format=json` for that one call, and if the lookup
  succeeds keeps the same token as the session's `BAO_TOKEN` for
  `unlock_ttl_secs`. Nothing prompts and nothing is written to
  `~/.vault-token`.
- **No token from the machine.** See "A home of its own", below.
- **Server address.** `BAO_ADDR` (and optional `BAO_NAMESPACE`) are
  per-profile setup input in `secrets`. `permissions.network` is left
  empty: the host is the member's own server, known only at setup.
- **Telemetry and updates.** The CLI has neither.

## Deviations and notes

- Only token auth for now. Other methods (`userpass`, `oidc`, `ldap`) go
  through `bao login -method=...`, which is blocked here because it writes
  `~/.vault-token`; they need per-profile unlock arguments with
  `-token-only -no-store`, which the contract cannot express yet.
- `bao ssh` starts the local `ssh` program; left available, named here.

## A home of its own (`profiles.isolate_home`, 2026-12-28)

Given no `BAO_TOKEN`, `bao` uses the token kept in `$HOME/.vault-token` (what `bao login` and `vault login` write), or what the `token_helper` named in `$HOME/.bao` prints (`internal/command/token/helper_internal.go`, `internal/command/config/config.go`; `~/.vault` is not read). An ordinary run is given no token: a secret is lent one at a time, by an approval. On macOS a run used to have the person's own `HOME`, so on a Mac where they had signed in that way, a Standard or Admin run on that Mac acted as them, unasked. Linux runs, and calls made from elsewhere, never did.

`HOME` is now the profile's own `0700` folder (`<pill data>/integrations/profiles/openbao/<profile>/home`) on macOS as it always was on Linux, for an agent's call, a trigger's poll, the owner's check and a lease's unlock and read alike. `bao` keeps nothing of its own in the login Keychain or `~/Library`. One case is untested on a real Mac: a server whose private CA is trusted only in the login Keychain, which macOS finds from `HOME`. If that trust is out of reach, the connection is refused (it fails closed); TLS checking is never turned off.

- **Checked** on 2026-12-28 with the pinned linux_amd64 2.7.3 against a throwaway `bao server`, no `BAO_*` token set. With a token file in `HOME`, and again with only a token helper named there, `kv get`, `kv put`, `list`, `policy list` and `token create` all succeeded. With an empty `HOME`, each was refused (403).
- **Not run on a Mac.** The macOS program was not run here. Its source takes `$HOME` first, before it asks macOS for the home folder (`internal/helper/homedir/homedir.go`), and which `HOME` a macOS run is given is held by `crates/node`'s tests.
- **What is left with no token.** `status`, and at Standard and Admin `operator init` (a server not yet set up) and `operator unseal` (with its keys), which the server asks no token for; both were run. `operator generate-root` and `operator rekey` were refused: OpenBao 2.7.3 turns their tokenless endpoints off by default. A HashiCorp Vault server serves both with no token (`http/handler.go`, read at 1.20.0 and 1.21.0, not run), so there a quorum of its unseal keys can also make a root token or new keys; without the keys neither does anything. An auth method's own login path (`write auth/userpass/login/...`) answers whoever has its password.
- **A machine whose Pill is from before this** (no `integration_isolate_home`) and gives runs the person's `HOME` is never sent a run; the hub says to update it.
- **For whoever relied on it:** a token kept in `~/.vault-token` is no longer used by any run. The file is never read, changed or removed.

## Sign-in sheet (2026-12-14)

`address` (a `url` field) and `namespace` (optional) moved to `auth.fields` with the same variables (`BAO_ADDR`, `BAO_NAMESPACE`) over `session_vault`. The token stays the vault's (`BAO_TOKEN`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `-address` (global)
- `--address` (global)
- `-agent-address` (global)
- `--agent-address` (global)
- `-tls-skip-verify` (global)
- `--tls-skip-verify` (global)
- `-autocomplete-install`, `--autocomplete-install`, `-autocomplete-uninstall`, `--autocomplete-uninstall` (global)
- `-header`, `--header` (global)
- `-wrap-ttl`, `--wrap-ttl` (Read-only alone; see Read-only)

Verified against the pinned OpenBao 2.7.3 binary: `-address` and `-tls-skip-verify` are global flags, and Go's flag package takes them with one dash or two, so both spellings are blocked. `-agent-address` is added with them: it, too, sends the token to another address. The autocomplete flags work after any command: `bao version -autocomplete-install` added a line to the real `~/.bashrc`, with `HOME` set elsewhere. The address comes from the profile's `BAO_ADDR`; TLS stays verified.

**`-header` is blocked at every level (2026-12-29).** It was blocked at Read-only alone. `bao` refuses only a header spelled `X-Vault-`, in that case, so any other spelling signs a call in with whatever token is typed, past the approval that lends one secret at a time; a Standard or Admin run could also go on using the root token `operator init` prints. Run with the pinned linux_amd64 2.7.3 against a throwaway `bao server -dev`, an empty `HOME` and no `BAO_TOKEN`: `kv get` was refused (403), and printed the secret with `-header=x-vault-token=<token>`, `--header x-vault-token=<token>` and `-header="Authorization=Bearer <token>"`. In the same run an ordinary token given in `-mfa`, as an argument to `token lookup` or `unwrap`, in a path's `?token=` or behind a line break in `-namespace` signed nothing in, and `bao` takes no shortened (`-head`) or upper-case (`-HEADER`) spelling. What is lost: a custom header for a gateway in front of the server.

**`unwrap` is blocked at every level (2026-12-29, `runtime.blocked_subcommands`).** Read-only never listed it; Standard and Admin ran it. A response-wrapping token (what `-wrap-ttl` makes the server mint) is itself the sign-in for the one answer it holds: `bao unwrap <wrapping token>` sends it as the call's token, so whoever holds one reads that secret, once, past the approval in Inbox. Run with the same pinned 2.7.3, dev server, empty `HOME` and no `BAO_TOKEN`: `kv get` was refused (403), and `unwrap <wrapping token>` printed the secret. No other command opened one with no token: `write`, `patch` and `read` on `sys/wrapping/unwrap`, `write sys/wrapping/rewrap`, `read cubbyhole/response` and `token lookup` were each refused (403); `write sys/wrapping/lookup` answers, with where and when it was made, never the secret. What is lost: an agent can't open a wrapping token someone hands it, so the member runs `bao unwrap` themselves.

## Triggers

One poll, on the Read-only list. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `vault.seal_changed` | `bao status -format=json` | 60 s | one server; watches `sealed` and `version` |

- **How it was checked.** Run on 2026-12-27 on the pinned 2.7.3 (Linux x86-64) in a network namespace whose only way out was a `CONNECT` proxy taking port 443 alone, as a trigger's network is, against a local stand-in for the API. No OpenBao account was used. Unsealed it ends with 0; sealed it ends with 2 and prints the same JSON (`accepted_exit_codes: [2]`). An error ends with 1, prints no JSON and is a failed poll.
- **Never a secret.** `status` reads `sys/seal-status` and `sys/leader`, which need no token. `kv`, `read` and `list` are never polled.
- **What Pill reads.** `field_allowlist` names every field; the rest goes as the answer is read, before anything is compared, kept or passed on. `leader_address`, `leader_cluster_address`, the unseal `nonce` and the key counts are left out.
- **No `standby` field.** `bao status` has none: it says `is_self`, left out when false or sealed. It isn't watched, since behind a load balancer each poll may reach another server.
- **Public servers on 443 alone.** A trigger runs confined to the server its profile names, at a public address, on port 443. `https://bao.example.com:8200`, OpenBao's own port, was refused in the same run, and a private address is refused too. The trigger's description says so. Reaching 8200 would take `runtime.egress_ports`, which changes what every call from elsewhere needs of its machine, so it isn't done here.

## Read-only (2026-12-24)

Before this, a profile kept at Read-only ran anything not blocked: with no `runtime.tier_subcommands.read_only`, Pill relied on the token itself being read-only, and nothing checks that it is. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

20 commands: `status`, `version`, `version-history`, `list`, `scan`, `secrets list`, `auth list`, `policy list`, `plugin list`, `plugin reload-status`, `namespace list`, `namespace scan`, `token capabilities`, `lease lookup`, `operator members`, `operator key-status`, `operator raft list-peers`, `operator raft autopilot state`, `operator raft autopilot get-config`, `path-help`.

Read from the source at tag `v2.7.3` (`internal/command`) and run against a throwaway `bao server -dev` with the pinned linux_amd64 binary. `list` and `scan` take any path, and always send `list=true` or `scan=true`: a path with `../` or `?list=false` in it was still a list. The server's own lists that say more than names (OIDC clients, MFA methods, ACME keys) leave the secret out. A third-party plugin's list is that plugin's to keep clean.

Left out:

- **What prints a secret or a token.** `read`, `kv get` and `unwrap`. `token lookup` and `print token` print the token in use (`id`).
- **`kv metadata get`.** Its path is joined, not checked: `kv metadata get -mount=secret -format=json ../../data/app` printed the secret itself.
- **`kv list` and `kv scan`.** Before the list, each reads `sys/internal/ui/mounts/<path>` with the typed path or `-mount` in it, and `../` takes that read anywhere: `kv list -mount=../../../../kv1/app` printed the `path` field of a KV v1 secret. `list` and `scan` make no such read.
- **`policy read`, `plugin info`, `namespace lookup`, `namespace seal-status` and the `pki` checks.** Each puts a typed name or mount into the address of a read, and a read can make something: `database/creds/<role>` creates a login.
- **What writes.** `write`, `patch`, `delete`, the other `kv`, `token`, `lease`, `secrets`, `auth`, `policy`, `plugin`, `namespace`, `pki` and `transit` commands, and the other `operator` commands (`diagnose` and `validate-config` read the server's own machine, not the server).
- `audit list` (`-detailed` prints each device's options), `debug` and `monitor` (server logs and captures, `debug` to a file), `policy fmt` (rewrites a file) and `ssh`.

**`-wrap-ttl` is blocked at Read-only.** `list -wrap-ttl=5m` makes the server mint a new token to hold the answer. `-header=x-vault-wrap-ttl=5m` did the same; `-header` is blocked at every level (see Blocked flags).

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `HOME` among them, on macOS too (`profiles.isolate_home`). A program named as `token_helper` in `$HOME/.bao` is run by the next `bao` that is given no token, and a `$HOME/.vault-token` is the token it acts with: left by such a call, either would have been used on the machine itself, where nothing confines it.

The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/openbao-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Nobody signs in again: what signs the profile in is in the node's secrets, not in the profile's folder. Removing the profile deletes its part of it too.
