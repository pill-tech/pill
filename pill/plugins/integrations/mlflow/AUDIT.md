# Audit: MLflow (`dev.pill.mlflow`)

Audited 2026-12-18. Every check ran in a clean cloud sandbox (Linux x86_64, Python 3.12, uv 0.12.0).

## Upstream

| | |
|---|---|
| Repository | https://github.com/mlflow/mlflow |
| License (SPDX) | `Apache-2.0` |
| Program | `mlflow` (the package's one console script) |
| Pinned version | `3.18.2` (latest on PyPI at audit) |
| Install | `uv`, wheels only: `uv tool install --no-cache --no-build mlflow==3.18.2` |

## Why `mlflow`, not `mlflow-skinny`

`mlflow-skinny==3.18.2` installs the same `mlflow` program without the database and server extras, but its default local store is `sqlite:///mlflow.db`, which it then refuses: `UnsupportedModelRegistryStoreURIException: ... got unsupported URI 'sqlite:///.../mlflow.db'` on `mlflow experiments search` in an empty folder. The full `mlflow` package (89 distributions, about 640 MB installed) reads and creates the local store, so it is pinned. Every one of the 89 installed distributions reports a permissive license; none is GPL or AGPL.

## Live run on generated fixtures

In a fresh folder with `MLFLOW_DISABLE_TELEMETRY=true` and `DO_NOT_TRACK=1` (Pill's baseline):

1. A fixture script logged an experiment `fixture-sweep` with three runs (`lr` 0.1, 0.03, 0.01; metric `rmse` 0.91, 0.74, 0.79; a `report.txt` artifact each) to `sqlite:///mlflow.db`.
2. `mlflow experiments search --view all` listed `Default` and `fixture-sweep`.
3. `mlflow runs list --experiment-id 1` listed the three runs by name and id.
4. `mlflow runs describe --run-id <best>` printed the best run as JSON: `lr-0.03`, `{'rmse': 0.74}`, `{'lr': '0.03', 'epochs': '10'}`.
5. `mlflow artifacts list` and `mlflow artifacts download --artifact-path report.txt` returned `lr=0.03 rmse=0.74`.
6. `mlflow experiments csv --experiment-id 1 -o runs.csv` wrote a CSV with `metrics.rmse`, `params.lr` and `params.epochs` columns.
7. `mlflow traces search --experiment-id 1 --max-results 5` returned an empty table (no traces logged).

## Telemetry

MLflow 3.18.2 sends usage telemetry to `config.mlflow-telemetry.io` unless `mlflow/telemetry/utils.py` `is_telemetry_disabled()` says otherwise. It reads `MLFLOW_DISABLE_TELEMETRY` (a boolean variable) or `DO_NOT_TRACK` compared with the string `"true"` only. Pill's baseline sets `DO_NOT_TRACK=1`, which MLflow does **not** read as a no:

| Environment | `is_telemetry_disabled()` | `get_telemetry_client()` |
|---|---|---|
| `DO_NOT_TRACK=1` alone | `False` | (a client would start) |
| `MLFLOW_DISABLE_TELEMETRY=true` | `True` | `None` |

So `runtime.env_overrides` sets `MLFLOW_DISABLE_TELEMETRY=true`.

## Probe: an artifact URI of the caller's

In a clean cloud sandbox (2026-12-19), with no Pill guard in the way, `MLFLOW_TRACKING_TOKEN=probe-token-123 mlflow artifacts download -u http://127.0.0.1:18999/mlflow-artifacts/artifacts/x` against a local listener: the listener logged `GET /mlflow-artifacts/artifacts?path=x | Authorization: Bearer probe-token-123`. `-u <a local folder> -d <dest>` copied the folder. Pill refuses `-u`/`--artifact-uri` on `artifacts download` at every level (`crates/plugin/tests/int8b_integrations.rs` covers `-u x`, `-ux`, `--artifact-uri=x`, any case).

## Runtime

- argv: `mlflow <caller arguments>`, no shell, `any_node`, macOS and Linux.
- **Store.** The optional `Tracking server` field fills `MLFLOW_TRACKING_URI` (`https://`, `http://` or `sqlite:///`; not `file:///`, which 3.18.2 refuses as in maintenance mode unless `MLFLOW_ALLOW_FILE_STORE=true`, never set here). Empty, MLflow uses its default store `sqlite:///mlflow.db` in the working folder (`tracking/_tracking_service/utils.py` 53-58), so the first call in an empty folder creates `mlflow.db` there, Read-only included; the field's hint says so. The optional `MLFLOW_TRACKING_TOKEN` secret is for a server that takes a bearer token. There is no `test_args` (no flag may lead a call to a built-in whose levels list subcommands), so setup runs no program and never creates a store.
- **Blocked subcommands.** `server`, `ui`, `demo` and `gateway` (web servers; `gateway start` is registered whenever its imports resolve, `cli/__init__.py` 1462-1465), `mcp` (an MCP server), `run` (runs MLflow projects, which install environments and run their code), `models` and `deployments` and `sagemaker` (serving, Docker builds, prediction environments), `db` and `migrate-filestore` (schema changes), `gc` (permanent deletion), `agent` and `autolog` (write coding-agent setup), `assistant`, `crypto`, `doctor` (prints MLflow variables unmasked by default), `skills` (registers or pulls skills from the tracking server or a Git source), `ai-commands run`, `scorers register-llm-judge` and `traces evaluate` (call paid language models).
- **Blocked flags.**
  - Every level: `--env-file` (loads a dotenv file into the process before any command) and `--backend-store-uri`.
  - Every level, on `artifacts download`: `-u`/`--artifact-uri`. With an `http(s)` URI MLflow picks `HttpArtifactRepository`, which builds credentials for the URI's own host from `MLFLOW_TRACKING_TOKEN` (`store/artifact/cli.py` 103, 119-137; `http_artifact_repo.py` 85-86, 206; `utils/credentials.py` 28-29), so one call would send the token to any address; a local path would copy any folder. Downloads go by `--run-id` and `--artifact-path` from the configured server only. See the probe above.
  - Below Admin, on `experiments create`: `-l`/`--artifact-location`, which would point a new experiment's artifact uploads (and the token) at any host.
  - Read-only, on `experiments csv`: `-o`/`--filename`, so Read-only prints the csv instead of writing a file.
- **Levels** (`runtime.tier_subcommands`):
  - Read-only: `experiments search|get|csv` (printed), `runs list|describe`, `artifacts list`, `traces search|get|get-assessment`, `datasets list`, `scorers list`, `ai-commands list|get`.
  - Standard adds `artifacts download` (writes to disk), `experiments csv -o`, `experiments create|rename`, `runs create|link-traces`, `artifacts log-artifact|log-artifacts`, `traces set-tag|log-feedback|log-expectation|update-assessment`.
  - Admin (unlisted) also runs deletes, restores, `experiments update` and `experiments create -l`. Agents are told to ask the member first; that is an instruction to them, not a gate.
- `permissions.network`: none of MLflow's own; the member's tracking server is theirs to name.

## Triggers

None yet. It cannot run as a trigger does: Pill runs a trigger confined to the hosts its manifest names and those its profile's fields add, behind a proxy that dials public addresses alone, on ports 80 and 443 unless the manifest declares another (MLflow's declares none). Neither gives it MLflow's store:

- **A local store** (`mlflow.db`) is a file, behind no host at all.
- **A tracking server** is at whatever host and port the member gives, so no manifest can name it ahead of time. Nor does the profile add it: `profile_hosts` (`pill/crates/hub/src/integrations/planning.rs`) adds the public host of a `url` or `host` field to a confined run, as it does for Argo CD's `Server address`, but `Tracking server` is a plain `text` field, because it also takes `sqlite:///`.
- **A private address, or a port other than 80 and 443,** would stay out of the proxy's reach even then (`mlflow server` listens on 5000 unless told otherwise).

## Working folder (`runtime.run_folder`: `thread_or_profile`)

With no tracking server set, MLflow keeps its store (`mlflow.db`, `mlruns/`) where it starts. That was an empty folder deleted with each run: `experiments create` exited 0 and the experiment was gone. It now starts in the thread's folder on the thread's own machine, as the field's hint has always said. A call from elsewhere starts in `work/` in the profile's folder, which its sandbox may write already, so its store is kept too. The two are never one: a run on this machine, which is not confined, does not open a store a confined one wrote (its `artifact_location` could name any folder).

Since 2027-01-02 `work/` is all a call from elsewhere keeps: every other folder it is given is the run's own, empty and gone with it. On Linux MLflow reads the user name and password it signs in to a tracking server with from `~/.mlflow/credentials`, in the profile's own `home`, and a file put there was sent to the server by the next run (tested). The node's first start that does this moves what it finds in the profile, all but `work/`, to `integrations/set-aside/mlflow-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead. A sign-in you kept in that file is moved too: write it again if you need it.

Traced on 2026-12-26, 3.18.2: `experiments create` and `experiments search` opened `mlflow.db` and its journal there, and looked for `mlruns`. Python never imports from that folder (`PYTHONSAFEPATH=1`), and `--env-file` stays refused.
