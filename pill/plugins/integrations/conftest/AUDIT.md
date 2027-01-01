# Conftest: audit

Audited 2026-12-18, the pinned config file 2026-12-30, its `data` and `combine` settings and the `version` subcommand 2027-01-01. Sums computed and every check below run in a clean cloud sandbox.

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

No telemetry, no update check and no self-update command. Testing is offline unless something asks for policies to be fetched. Blocked at every level: `pull` (fetches policies over OCI, Git, HTTP, S3 or GCS through go-getter), `push` (publishes a bundle to an OCI registry), `plugin` (installs plugins from a path or URL), `test --update` / `-u` (downloads policies before the test), and `-c` / `--config-file` (loads another config file, which can name `update` URLs; pill passes its own, below). conftest does not read `--config_file` as that flag (`unknown flag`).

## A repository's own config file

conftest reads flag defaults from a `conftest` config file in the working folder. One with `update = ["http://127.0.0.1:8765/remote.rego"]` makes a plain `conftest test cm.yaml` fetch that file, write it to `policy/remote.rego` and run its rule (`WARN ... REMOTE_POLICY_RAN`), with no flag passed. `conftest.toml`, `conftest.yaml`, `conftest.json` and `conftest.env` all did.

So every run is given an empty config file of pill's own (`profiles.pinned_config_file`): `conftest --config-file <file>.toml test cm.yaml`. The file is made for that run alone, outside the working folder, and removed after it. conftest reads no other config file when given one.

Run with a local server logging each request, a `conftest.toml` naming it in the working folder and the empty file given:

| Command | Requests | Result |
|---|---|---|
| `test cm.yaml` (no file given) | 2 | the remote rule is written and run |
| `test cm.yaml`, `test -o json cm.yaml` | 0 | the repository's own rule alone |
| `verify` | 0 | `1 test, 1 passed` |
| `parse Dockerfile`, `fmt policy`, `--version` | 0 | as without it |
| `test cm.yaml`, with `conftest.yaml`, `.json` or `.env` instead | 0 | the repository's own rule alone |

- An empty file must be a real one with a known extension: `--config-file=/dev/null` and a missing path both stop conftest (`Unsupported Config Type ""`, `no such file or directory`).
- A later `--config-file` or `-c` overrides the one given (2 requests, the remote rule run), which is why callers' are refused.
- What a repository's `conftest.toml` sets (`policy`, `data`, `namespace`, `combine`, `fail-on-warn`, `output`) is not read either: pass it as flags.

**A setting not passed on can turn a failing check into a pass.** `test cm.yaml` against a policy that denies (`package k8s`) or warns (`package main`) on it, or, in `package main`, denies what `data.banned` in `d/` lists or what it finds across the combined files:

| The repository's `conftest.toml` | Read by conftest (no file given) | Empty file given | Empty file, setting passed as a flag |
|---|---|---|---|
| `namespace = "k8s"` | 1 failure, exit 1 | `0 tests`, **exit 0** | `--namespace k8s` or `--all-namespaces`: 1 failure, exit 1 |
| `data = ["d"]` | 1 failure, exit 1 | `1 passed`, **exit 0** | `-d d`: 1 failure, exit 1 |
| `combine = true` | 1 failure, exit 1 | `1 passed`, **exit 0** | `--combine`: 1 failure, exit 1 |
| `fail-on-warn = true` | 1 warning, exit 1 | 1 warning, **exit 0** | `--fail-on-warn`: 1 warning, exit 1 |

`data` and `combine` are the quiet ones: the count still says `1 passed`, so looking for `0 tests` does not catch them. So the safety notes tell callers to read the repository's config first and pass everything it sets but `update`, and never to report `0 tests`, or a pass with a setting left out, as a pass.

## Levels

- **Read-only** runs `test`, `verify` and `parse` (`runtime.tier_subcommands`).
- **Standard** also runs `fmt` (rewrites Rego files) and `doc` (writes documentation files).

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable, `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no variable is set.

## Known gaps and design notes

- A policy can call Rego's `http.send`. Policies in the repository are the team's own; `--capabilities` with a file that leaves `http.send` out stops it for policies from elsewhere.
- No level lists `version`: v0.71.1 has no such subcommand (`unknown command "version"`). `conftest --version` prints it, but a level's list takes no call that starts with a flag, so a caller cannot run it.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned v0.71.1: in an empty folder `conftest test x.json` fails with "stat policy: no such file or directory" (the policy folder defaults to `./policy`), and `conftest.toml` is read from the working folder alone, so a repository's own is never read there; the empty config file (above) holds whatever folder a run starts in, or is given. The quick examples pass `-p` by absolute path.
