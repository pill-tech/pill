# Conftest: audit

Audited 2026-12-18. Sums computed and every check below run in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/open-policy-agent/conftest |
| License | `Apache-2.0` (`LICENSE`: the Apache License 2.0 under a copyright header, which GitHub's detector reports as `NOASSERTION`) |
| Program | `conftest` (open_source_cli, runtime `cli`), built on Open Policy Agent `1.21.1` |
| Pin | `github_release` at exactly `v0.71.1` (published 2026-10-06), `no_auto_update: true` |
| Auth | `none` |
| Category | `security_privacy` / `compliance_audits`, beside Open Policy Agent |

## Provenance

GitHub release `v0.71.1`. Each sum was computed over the downloaded archive and is identical to the release's `checksums.txt`.

| File | SHA-256 |
|---|---|
| `conftest_0.71.1_Darwin_arm64.tar.gz` | `e1cc50d2590b6c5e3da6912666a71264bae82d60bdd62d7ae2b99971ccc8eedd` |
| `conftest_0.71.1_Darwin_x86_64.tar.gz` | `a309853b5763c18486768157442d440248ee683b20a2aa1f6b28214e818bd780` |
| `conftest_0.71.1_Linux_x86_64.tar.gz` | `c3f6b2a753bd56e377a1e51a95ae3e057f926f2e9139f7d5b5dfbbaf810f7985` |
| `conftest_0.71.1_Linux_arm64.tar.gz` | `218c682e110ae7e826dc14a746a6f9b43eb782643dbe730b771fd305634e3f47` |

Each archive holds the binary at its root (`asset_pattern: "conftest"`), beside `LICENSE` and `README.md`. `conftest --version` reports `Conftest: 0.71.1`, `OPA: 1.21.1`.

## What was run

With networking removed entirely (`unshare -rn`), with a `policy/` folder holding one deny rule and its unit test:

- `conftest test deploy.yaml -o json` exits 1 with `"web must set runAsNonRoot"` from `data.main.deny`.
- `conftest verify` passes `1 test, 1 passed`.
- `conftest parse Dockerfile` prints the Dockerfile as structured data.

## Telemetry, updates and network

No telemetry, no update check and no self-update command. Testing is offline unless something asks for policies to be fetched. Blocked at every level: `pull` (fetches policies over OCI, Git, HTTP, S3 or GCS through go-getter), `push` (publishes a bundle to an OCI registry), `plugin` (installs plugins from a path or URL), `test --update` / `-u` (downloads policies before the test), and `-c` / `--config-file` (loads another config file, which can name `update` URLs). conftest does not read `--config_file` as that flag (`unknown flag`).

## Levels

- **Read-only** runs `test`, `verify`, `parse` and `version` (`runtime.tier_subcommands`).
- **Standard** also runs `fmt` (rewrites Rego files) and `doc` (writes documentation files).

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable, `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no variable is set.

## Known gaps and design notes

- A policy can call Rego's `http.send`. Policies in the repository are the team's own; `--capabilities` with a file that leaves `http.send` out stops it for policies from elsewhere.
- **A repository's own `conftest.toml` can still fetch policies.** conftest reads flag defaults from a `conftest.toml` in the working folder. With `update = ["http://127.0.0.1:8765/remote.rego"]` there, a plain `conftest test cm.yaml` fetched the file (one request logged), wrote it to `policy/remote.rego` and ran its rule (`WARN ... REMOTE_POLICY_RAN`). This could not be pinned off: `--config-file=/dev/null` and a missing path both stop conftest before it tests anything (`Unsupported Config Type ""`, `no such file or directory`), and a later `--config-file` or `-c` overrides an earlier one, which is why callers' are refused. In Pill a run starts in an empty folder, so a repository's own is not read (see Per-run working folder); the safety notes say so.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned v0.71.1: in an empty folder `conftest test x.json` fails with "stat policy: no such file or directory" (the policy folder defaults to `./policy`), and `conftest.toml` is read from the working folder alone, so a repository's own is never read. The quick examples pass `-p` by absolute path.
