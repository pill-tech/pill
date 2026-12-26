# Hugging Face: audit

| | |
|---|---|
| Upstream | https://github.com/huggingface/huggingface_hub (`hf`, Python) |
| License | `Apache-2.0` |
| Install | `uv`: `huggingface_hub==2.7.0` (latest stable at audit, released 2026-12-10) |
| PyPI sums | wheel `huggingface_hub-2.7.0-py3-none-any.whl` sha256 `25ba03433b07d6283d9e2e44dec70dc81995018c2800d72653dcb2ec2a2f8ad6`; sdist `huggingface_hub-2.7.0.tar.gz` sha256 `b26eb4d291078cb7dfa29f7673e58c9656e2f6cdefb6af7ea409b2e372e52e4c` |
| Sign-in | `api_key_guided`: `HF_TOKEN`, tested with `hf auth whoami --format json` |
| Audited | 2026-12-13, `hf` 2.7.0 installed in a sandbox and its help read |

## Checks

- **Pinned.** `uv` installs exactly `huggingface_hub==2.7.0`; the PyPI
  sums above were read from PyPI's JSON API for the record (uv checks the
  index's hashes itself; pill keeps no SHA-256 for `uv`).
- **Telemetry and updates.** `HF_HUB_DISABLE_TELEMETRY=1`,
  `HF_HUB_DISABLE_UPDATE_CHECK=1` and `HF_HUB_DISABLE_EXPERIMENTAL_WARNING=1`
  (all read in `huggingface_hub/constants.py` 2.7.0). `hf update`
  (self-update) is blocked.
- **Code loading.** `hf extensions install|update` and `hf ext
  install|update` (install or re-fetch third-party CLI extensions at their
  latest commit) and `hf skills add|update` (write skill files into agent
  folders, `-g` globally) are blocked.
- **Profiles.** `xdg_env` plus `HF_HOME` per profile, so each profile has
  its own stored token and cache. The token reaches `hf` only as `HF_TOKEN`.
- **Paid actions.** `hf jobs`, `hf endpoints` and `hf sandbox` spend money
  on the member's account; they stay available (no artificial fences) and
  the safety notes ask for confirmation of cost.
- **Network.** `huggingface.co`, `*.huggingface.co` and `*.hf.co` (Xet and
  CDN storage).
- **No triggers yet.** See [below](#triggers).

## Triggers

None yet. One was tried and is held back: `jobs.status_changed`, `hf jobs ps --all --namespace <name> --limit 100 --format json` every 30 s, knowing a job by `id` and watching `status`.

- **Why it is held.** That output has each job's `environment` as it was set, and an event carries the whole item: it is kept with the routine's run and given to an agent. A value put there and not in the job's `secrets` would go with it. In 2.7.0 `--format json` prints every field of every job (`cli/_output.py`, `table`), and no option drops one. It waits until a trigger can name the fields it passes on.
- **What is known for then.** `ps` is an alias of `list`, and an empty list prints `[]`. `--all` is needed: without it a job that ends goes off the list and never says how. Run in the sandbox a trigger runs in, on Linux with a made-up token, it started and Hugging Face answered 401 (2026-12-26).

## Re-audit

Bump `install.version` after reading the release notes; re-check the
`HF_HUB_*` opt-outs in `constants.py` and the command list for new
self-update or extension commands.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sign-in sheet's own wording where the vendor provides it: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).
