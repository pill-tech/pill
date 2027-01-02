# Place plugins

A place is where work runs or is kept: the hub, its nodes, a member's
devices, and the cloud sandbox providers threads and heavy jobs run in. The
hub, nodes and devices are part of pill. A **place plugin** adds a place
pill does not ship. Today that means a sandbox provider: a program pill
calls to make, run in, copy from and destroy cloud sandboxes. boat.dev is one,
built in, and it uses this same contract.

| Guide | For |
|---|---|
| [place.md](place.md) | Place plugins (this page) |
| [integration.md](integration.md) | CLI, local MCP and remote MCP integrations |
| [channel.md](channel.md) | Messaging channels |
| [pill-plugin.schema.json](pill-plugin.schema.json) | The JSON Schema every manifest is checked against |
| [pill-sandbox-plugin-spec.md](../pill-sandbox-plugin-spec.md) | The sandbox provider protocol, in full |

## Two forms of one manifest

- **`kind: "sandbox"`** is the form hubs load today from a plugin folder:
  `id`, `name`, `version`, `kind`, `run.command`, `secrets`, and optionally
  `setup_url` and `setup_note`. What the provider can do, it says in
  `describe`. It may also carry the shared catalog fields (`publisher`,
  `icon`, `summary`, `built_in`, `setup_steps`, `tips`, `permissions`),
  which hubs do not read yet. It takes no other field: no `run.args`, which
  hubs would drop, and no `auth` or `settings`, which they would ignore.
- **`kind: "place"`** is the same contract in the shared manifest shape. It
  has `spec`, `publisher`, `icon` and `permissions` like every other
  plugin, a `place_kind`, and `capabilities` that repeat what `describe`
  says, so a catalog can show the plugin before it runs. Hubs load
  `kind: "place"` once the place host reads it. Until then, ship
  `kind: "sandbox"`.

`place_kind` is one of `sandbox_provider`, `folder`, `repo_host` or
`cloud_storage`. Only `sandbox_provider` has a protocol today. The others are
named so manifests and the catalog can say what a place is; their protocols
come with their hosts.

A program may also be added on its own, with no folder, in Settings,
Places, Cloud sandboxes, Add cloud sandboxes, Attach a plugin. It then
says everything in `describe`. On a hub with no device paired yet, the
command line adds one too:
`pill-hub cmd sandbox_provider.add '{"kind":"custom","name":"<Name>","plugin":"/path/to/pill-sandbox-<name>"}'`.

## The package

```
pill-sandbox-example/
  pill-plugin.json     the manifest
  icon.svg             its icon, monochrome, at most 8 KiB
  bin/provider         its program (any language), named in run.command
```

## The manifest

What hubs load today:

```json
{
  "id": "dev.example.sandbox",
  "name": "Example Sandbox",
  "version": "0.1.0",
  "kind": "sandbox",
  "run": { "command": "./bin/provider" },
  "secrets": ["EXAMPLE_TOKEN"],
  "setup_url": "https://example.com/settings/api-keys",
  "setup_note": "Create an API key with sandbox access and paste it below."
}
```

The shared form, with what it declares before it runs:

```json
{
  "spec": 1,
  "id": "dev.example.sandbox",
  "name": "Example Sandbox",
  "version": "0.1.0",
  "kind": "place",
  "place_kind": "sandbox_provider",
  "publisher": "Your name",
  "icon": "icon.svg",
  "summary": "Cloud sandboxes on Example, for threads and heavy jobs.",
  "setup_url": "https://example.com/settings/api-keys",
  "setup_note": "Create an API key with sandbox access and paste it below.",
  "run": { "command": "./bin/provider" },
  "secrets": ["EXAMPLE_TOKEN"],
  "capabilities": {
    "fields": { "active_count": true, "live_sandboxes": true, "owning_thread": true, "stop_action": true },
    "create": ["project", "ttl", "inbound", "isolated"],
    "endpoint": true,
    "resume": false,
    "closed_inbound": "private-only"
  },
  "permissions": { "network": ["api.example.com"] }
}
```

- **id**: reverse-DNS. **version**: `MAJOR.MINOR.PATCH`, then optionally a
  pre-release (`-rc.1`) and a build (`+build.5`), each of dotted parts of
  letters, digits and `-`, none of them empty; at most 128 characters in all.
- **run.command**: its program, with no `..`, `\`, spaces or control
  characters. Never a shell (`sh`, `bash`, `cmd`, `powershell`, ...), a
  launcher (`env`, `npx`, `uvx`, `bunx`, `sudo`, `nohup`, `timeout`,
  `osascript`, ...), a TypeScript runner (`tsx`, `ts-node` and its
  variants, `ts-script`) or a script a shell runs (`.sh`, `.bat`, `.cmd`,
  `.ps1`, `.vbs`, `.command`, `.scpt`), in any case, with or without
  `.exe`.
  - The `sandbox` form: a path inside the plugin's folder, with or without
    `./` (`./bin/provider`, `bin/provider`), with no `.` or `..` segment; a
    name that starts with `-` is written `./-name`. Hubs resolve it strictly
    inside that folder, never on the PATH. It never names an interpreter
    (`node`, `python3`, ...).
  - The shared form: `./path` inside the folder, or a bare name found on the
    node's PATH. An interpreter only when `run.args` starts with its script
    in the folder (`./main.js`), or `-m <module>` for Python.

  The shared form may add `run.args`; the `sandbox` form may not.
- **secrets**: the variable names its one kept secret is also given under.
  The shared form takes upper-case names only and refuses every name that
  changes what runs or loads (`LD_*`, `DYLD_*`, `PATH`, `NODE_OPTIONS`, ...;
  the whole list is in
  [integration.md](integration.md#the-environment-a-program-gets)). The
  `sandbox` form takes letters (either case), digits and `_`, and refuses
  only `LD_*` and `DYLD_*`, in any case.
  It always arrives as `PILL_SANDBOX_CREDENTIAL` too. A plugin that names
  several gets it only as `PILL_SANDBOX_CREDENTIAL`, so pack what it needs
  into one secret.
- **setup_url**, **setup_note**: where the member makes its key, an
  `https://` page with a real host, and one line on what to fetch there.
  The manifest's wins over `describe`'s.
- **capabilities** (shared form): `fields` are `describe`'s fields
  (`active_count`, `live_sandboxes`, `owning_thread`, `image`, `age`,
  `resources`, `stop_action`, `warm_bases`). `create` lists the options
  `create` takes (`project`, `ttl`, `from`, `inbound`, `isolated`, `size`,
  `vcpu`, `ram_gb`, `gpu`, `os`, `job`, `ephemeral`, `endpoint_port`).
  `endpoint` and `resume` are the v1.1 thread-sandbox commands;
  `endpoint_port` in `create` needs `endpoint`.
  `closed_inbound` is its most closed inbound mode; naming one means
  `create` takes `inbound`. `bind_all_interfaces` (v1.2) says its edge
  reaches only a server that listens on every interface, and
  `endpoint_revoke` (v1.4) that it takes `endpoint-revoke`. `renew` (v1.5)
  says `resume` moves a running sandbox's end on, `screen` (v1.6) that its
  sandboxes have a screen, with `screen_stream` and `screen_vnc` for how it
  is watched (neither says anything without `screen`), and `daemon` and
  `upload_tar` (v1.7) that it takes those commands. `describe` stays the
  truth at run time.
- **auth** (shared form, optional): named fields of kind `secret`, `oauth`
  or `pairing`, as a channel's. Never a webhook secret, and never `verify`.
- **permissions**: `network` (the hosts it reaches) and `files` (outside
  its own folder). A place never takes webhooks: `public_webhook` must be
  absent or `false`, and no other key is taken.

Neither form takes a field it does not list, so a misspelt field, a
webhook address or a listener setting is refused rather than ignored.

## The protocol

A sandbox provider is a command-line program. pill runs it once per call
and reads one JSON object from its stdout. Exit 0 is success. Any other
exit is an error, with `{"error": {"code": "...", "message": "..."}}` on
stdout. The full protocol is
[pill-sandbox-plugin-spec.md](../pill-sandbox-plugin-spec.md). In short:

| Command | Answers |
|---|---|
| `describe` | `{api: 1, name, secrets?, fields, create?, capabilities?, setup_url?, tier?}`, within 2 seconds |
| `create --image <base> --thread <id>` | `{id, state: "starting", image?}` |
| `status -- <id>` | `{id, state: starting \| running \| stopped}` |
| `exec -- <id> <cmd...>` | stdin, stdout, stderr and the exit code passed through |
| `sync --to <path> -- <id>` | `{bytes}` once work is copied back |
| `destroy -- <id>` | `{id, state: "destroyed"}`, idempotent |
| `count`, `list`, `stop`, `kill`, `warm list`, `warm save`, `warm delete` | only for the `fields` it declares |
| `endpoint -- <id> --port <p> [--public]`, `resume -- <id>` | only for the `capabilities` it declares (v1.1) |
| `endpoint-revoke -- <id> --port <p> [--public]` | only when it declares `endpoint_revoke` (v1.4) |

A command for something it did not declare exits 3 with
`{"error": {"code": "unsupported"}}`.

## Isolation and safety

- **A clean environment.** pill clears the environment. The plugin gets
  `PATH`, `HOME`, `TMPDIR`, `LANG` and its secret (not `describe`). A
  call that may take longer than a read (`resume`, `warm save`,
  `create --from`) also gets `PILL_SANDBOX_TIMEOUT_S`, the seconds it is
  given. Nothing else. `describe` is run every minute (60 s), so it must
  stay cheap, offline and deterministic (the spec's
  "Capabilities handshake").
- **Secrets are never printed.** Never read them from disk and never write
  them to stdout or stderr. pill redacts any it sees and drops an answer
  that holds one, `describe`'s too, though it is given none. An
  `endpoint` URL is a secret too: it goes to stdout only, and any key in
  it is redacted from errors.
- **Ids after `--`.** A sandbox id always follows `--`, so it is never read
  as an option. pill refuses ids that start with `-` or hold a line break or
  NUL.
- **Limits.** At most 4 MiB of stdout and of stderr per call. A read or a
  stop has 30 seconds, `describe` 2. The plugin runs in its own process
  group, and the whole group is killed when the call ends.
- **Sandboxes for others.** For a thread that runs for someone who is not
  the owner, pill passes `--isolated` (none of the account's environment,
  files or credentials in the sandbox) and the plugin's `closed_inbound`
  mode. Only providers that keep a sandbox isolated are tried for them.
- **Private endpoints.** `endpoint` answers only once it knows the URL is
  private, unless `--public` was passed explicitly for a dev preview.

## Conformance

```
pill-hub plugin test ./bin/provider [--live [--yes]]
```

It checks that `describe` answers in time with `api: 1` and only known
fields (given no secret, as the hub runs it), that the `name` it gives is
one a provider may have (plain text on one line, with at least one
character that shows), that every declared read works in the documented
shape, that every undeclared command exits 3 with `unsupported`, that errors
are JSON on stdout, and that no secret is ever printed (including by
`describe`, even though it is given none). `--live`
also runs a full `create`, `status`, `exec`, `sync`, `destroy` cycle against
the real account, once every other check passes, and asks before anything
that costs money (`--yes` answers for a script: `--live --yes`). Declined,
or with no terminal and no `--yes`, the lifecycle is not run: it exits
non-zero and ends `conforms; live lifecycle not run`. Check the manifest against
[pill-plugin.schema.json](pill-plugin.schema.json) as well.
