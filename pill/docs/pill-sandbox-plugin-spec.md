# Pill Sandbox Plugin API, v1 (with the v1.1, v1.2, v1.3, v1.4, v1.5, v1.6 and v1.7 additions)

A sandbox provider is a CLI plugin. pill runs it as a child process, one
command per call, and reads one JSON object from its stdout (a plugin may
also stay running: "v1.7: a daemon, archives and inline endpoints"). Exit 0 means
success. Any other exit code is an error, with
`{"error": {"code": "...", "message": "..."}}` on stdout.

Name the binary `pill-sandbox-<name>`. Add it in Settings, Places, Cloud
sandboxes, Add cloud sandboxes, Attach a plugin. On a hub with no device
paired yet, the command line adds one too:
`pill-hub cmd sandbox_provider.add '{"kind":"custom","name":"<Name>","plugin":"/path/to/pill-sandbox-<name>"}'`.

## How pill runs it

- **Environment.** pill clears the environment. The plugin gets `PATH`,
  `HOME`, `TMPDIR` and `LANG` from the hub, and its secret (not `describe`),
  nothing else. The exceptions are `exec`, and a v1.1 call that may take
  longer than a read (`resume`, `warm save`, `create --from`): pill also
  passes `PILL_SANDBOX_TIMEOUT_S`, the seconds it gives that call (see
  "v1.1: thread sandboxes", Time). A plugin answers 3 seconds before that
  time runs out, so its answer reaches pill before pill gives up on it.
  `resume` may also get `PILL_SANDBOX_TTL_S`, a keep-alive time (see
  `resume`).
- **Secrets.** A provider has one kept secret. It always arrives as
  `PILL_SANDBOX_CREDENTIAL`. A plugin that declares one name in `secrets`
  also gets it under that name, whole. A provider set up with more than
  its key (v1.2, below) keeps one JSON object of its fields
  (`{"token_id": "...", "token_secret": "..."}`); a plugin that declares
  several names gets each one's value from it too, by the field read from
  that variable, or by the variable's own name as a key. Otherwise a
  plugin that declares several gets `PILL_SANDBOX_CREDENTIAL` only.
  Never read secrets from disk, and never print them: pill redacts any it
  sees in stdout, stderr and errors, and drops an answer that holds one.
  `describe`, given none, is watched for the kept secret all the same.
- **Sandbox ids.** A sandbox's id always comes after `--`, so it is never
  read as an option. pill refuses an id that starts with `-` or holds a line
  break, a tab, any other control character, or one that does not show (a
  bidi or zero-width mark, a joiner, a blank other than a plain space). The
  `create` answer's `id` follows the same rule. `destroy` alone may still be
  given an id kept from before this rule, with a tab or such a mark in it, so
  that the sandbox is let go of.
- **Limits.** pill reads at most 4 MiB of stdout and of stderr per call. A
  longer answer is refused; stderr past it is dropped. A read or a stop has 30 seconds
  (`describe` 2). The plugin runs in its own process group, and pill kills
  the whole group when the call ends, so nothing it starts outlives it.

## Capabilities handshake

`pill-sandbox-<name> describe` runs first and must answer within 2 seconds:

```json
{
  "api": 1,
  "name": "Modal",
  "secrets": ["MODAL_TOKEN"],
  "fields": {
    "active_count": true,
    "live_sandboxes": true,
    "owning_thread": true,
    "image": true,
    "age": true,
    "resources": false,
    "stop_action": true,
    "warm_bases": false
  }
}
```

`name` (here and in `pill-plugin.json`) is plain text on one line: no
control character, line or paragraph separator, or invisible format character,
and at least one character that shows (joiners and variation selectors are
fine inside a name, never the whole of it).

Declare only what the provider really reports. pill shows nothing for a
field set to false: no empty columns and no placeholders.

`describe` is not run only once. `pill-hub` runs it again, given no
secret, at every start, every minute (60 s) while it runs, and after a
provider is changed (or an integrated one added), and records
`hub.sandbox_described` only when `fields` or `capabilities` changed; a
custom provider's is run before it is added or attached. A plugin
upgraded in place is followed without the provider being added again:
places, threads' sandboxes and warm bases take its new answer from the
next run, heavy jobs from the hub's next start. `describe` must therefore
stay cheap, offline and deterministic: no network call, no account
lookup, no clock or random value in its answer, the same answer every
time for the same plugin version and environment. A `describe` that
fails or times out is skipped quietly and the provider keeps what it had.

`fields` holds exactly the keys in the table below: a hub refuses
`describe` when `fields` has any other key. What v1.1 adds for threads
that run in a sandbox is declared under `capabilities` instead (see
"v1.1: thread sandboxes"), so a plugin that declares it still works with
a hub that predates it.

`describe` may also say where the provider is set up and the plan the
account is on, as every pill plugin does:

```jsonc
{
  "api": 1,
  "name": "Modal",
  "fields": { "live_sandboxes": true },
  "setup_url": "https://modal.com/settings/tokens",   // an https:// page where its key is made
  "tier": {                                             // the account's plan, PluginTier
    "id": "free", "label": "Starter", "source": "config",
    "available": ["live_sandboxes"],
    "unavailable": [{ "feature": "warm_bases", "label": "Warm bases", "reason": "Requires the Team plan" }]
  }
}
```

- `setup_url` is linked from setup. A plugin attached as a folder may give
  it (and `setup_note`, one line beside the link) in its
  `pill-plugin.json` instead; the manifest's wins. `plugins.available`
  shows both for a plugin found on disk, and its `resources` (v1.2, v1.3
  and v1.6, as `describe` says them: `sizes`, `gpus`, `macos`, `windows`,
  `android`) when its
  `pill-plugin.json` declares them, so Attach a plugin badges it `GPUs`,
  `macOS`, `Windows` and `Android` before it is attached; `"capabilities":
  { "screen": true }` there badges it `Screens`. The hub reads them from the manifest
  alone (the plugin is never run to list it), keeps only sane values (as
  a described catalog), and leaves them out when none are said; once
  attached, its own `describe` is what counts. Only an `https://` address with a
  real host is kept: no spaces or control characters, no user name, a
  numeric port if any, `localhost` or a dotted host name. Built-in providers have their own:
  boat.dev's is `https://boat.dev/dashboard` (in `places.list` as
  `integrated_sandbox_providers[].setup_url`).
- `tier` is the same contract a channel plugin's `health` gives
  (`docs/plugins/channel.md`, "Plans"): `id`, `label`, `source` (`api`,
  `webhook`, `config`, `unknown`), `available` feature keys and
  `unavailable` entries `{feature, label, reason}`. Detect it best effort
  and never fail `describe` for it. `describe` runs offline with no
  secret (above): `source` is `config` when its own config gives the
  plan, else `unknown`.
  A command that needs a feature the plan lacks fails with an error naming
  the plan and what it needs (`1005` where the channel protocol applies,
  including a provider's own 403 for the plan). The provider row keeps it
  as `tier`, for a custom provider only (an integrated provider's is never
  taken from a client), and drops it when the provider's key changes.
- Any other value for either is refused by `describe`'s check.

| Field | pill shows |
| --- | --- |
| `active_count` | how many sandboxes are active |
| `live_sandboxes` | the list of sandboxes, searchable and paged (otherwise a count alone) |
| `owning_thread` | the thread and project each sandbox runs for |
| `image` | the base each sandbox started from |
| `age` | time up |
| `resources` | CPU and RAM |
| `stop_action` | Stop and Kill |
| `warm_bases` | the Warm bases list |

## Required commands

| Command | Output |
| --- | --- |
| `describe` | the handshake above |
| `create --image <base> --thread <id>` | `{"id": "...", "state": "starting"}`; optional `"image"`: the base it actually started from, so a job can say when it is not the one asked for. For a thread's sandbox, `"state": "running"` and an optional `"endpoint"` spare further calls: see [Creating a thread's sandbox](#creating-a-threads-sandbox) |
| `status -- <id>` | `{"id": "...", "state": "starting" \| "running" \| "stopped"}`: never `stopped` for one still booting, see [Still booting is `starting`](#still-booting-is-starting) |
| `exec -- <id> <cmd...>` | stdin, stdout and stderr streamed, the exit code passed through |
| `sync --to <path> -- <id>` | `{"bytes": 0}` once work is copied back |
| `destroy -- <id>` | `{"id": "...", "state": "destroyed"}`, idempotent |

### Still booting is `starting`

`status` must never answer `stopped` for a new sandbox that is still booting:
being made, pulling its image, or repairing its disk. That is `starting`.
`stopped` says that it will not run unless it is resumed or made again, and
pill acts on it: a job's new sandbox said `stopped` is given up at once, a
thread's after 6 looks in a row (about 3 s), where one said `starting` is waited
for, up to 300 s for a thread's.

One being woken by `resume` should be `starting` too, where the provider tells
it from one still asleep. Where it does not, `stopped` is allowed: pill waits
for a sandbox it woke until its time to run is up, whichever of the two
`status` says.

If the provider's own API has no state for booting, tell it by what else it
says. Sprites' reads `cold` for a stopped Sprite and names no other state for
one on its first boot, so `pill-sandbox-sprites` says `starting` for a `cold`
one made in the last 10 minutes that was never seen running and gives no reason
it stopped and no error.

## Optional commands, by field

| Field | Command | Output |
| --- | --- | --- |
| `active_count` | `count` | `{"active": 0}` |
| `live_sandboxes` | `list [--cursor <c>]` | `{"sandboxes": [{"id", "name", "thread", "project", "image", "up_s", "cpu", "vcpu", "ram_gb", "mem_gb", "kind", "job"}], "next": "<cursor>" \| null}`, declared fields only |
| `stop_action` | `stop -- <id>` | syncs work back, then stops: `{"id": "...", "state": "stopped"}` |
| `stop_action` | `kill -- <id>` | stops now, unsynced work is lost: `{"id": "...", "state": "stopped"}` |
| `warm_bases` | `warm list [--cursor <c>]` | `{"bases": [{"name", "id", "gb", "saved_at", "state"}], "next": "<cursor>" \| null}` |
| `warm_bases` | `warm save --name <base> -- <id>` | waits until the base is ready: `{"name", "id", "gb", "saved_at"}` |
| `warm_bases` | `warm delete --name <base>` or `warm delete --id <id>` | `{"name": "...", "deleted": true}` |

`list` and `warm list` page with `next`: pill asks again with `--cursor`
until `next` is null. It reads at most 5,000 items and 500 pages, all
within 60 seconds.

A provider with `live_sandboxes` and no `active_count` is counted by its
list.

In a `warm list` item, `name` is required and is what `warm save --name`,
`warm delete --name` and `create --from` take. The rest are optional:
`id` is the provider's own id for the base (`warm delete --id` and
`create --from` take it too); `gb` is its size in GB; `saved_at` is when
it was saved, in milliseconds since 1970; `state` is `ready`, `saving`
or `failed`, and only a `ready` base can be booted from. `warm save`
answers once the base is ready, or fails with `save_failed` (the
provider's reason in `message`) or `timeout` (still saving: it shows in
`warm list` once ready). `warm delete` of a base that is not there fails
with `not_found`. Sandboxes made from a base keep running after it is
deleted.

In a `list` item, `name` (optional) is the sandbox's own name, shown when it
runs for no thread. Under `resources`, `cpu` is live use in percent and
`ram_gb` live RAM used; `vcpu` and `mem_gb` are what the sandbox was given.
Send whichever the provider knows.
`kind` (optional) is `"job"` for a sandbox made for a heavy job, and left
out for any other. `job` (optional, under `owning_thread`) is the id
`create --job` gave, exactly as given: pill keeps it only when it is a
job's id, and shows it only to whoever may see the sandbox's thread.
Send neither for a thread's own sandbox.

A command for a field you did not declare exits 3 with
`{"error": {"code": "unsupported"}}`.

## Creating a thread's sandbox

A thread's sandbox (`capabilities.endpoint: true`) is made with the same
`create`, and what it answers is taken at its word:

- `"state": "running"` means `exec` works in it already. pill does not call
  `status`, and runs its first commands at once. Answer `"starting"` until
  then: pill calls `status` until it says `running`.
- `"endpoint"` (optional) is the private address of the sandbox server's
  port, so pill need not call `endpoint` before it first connects. It is an
  object, as `endpoint` answers it, with its `port`:
  `{"url": "https://...", "port": 41932, "public": false, "headers": {}}`.
  It is held to the same checks: `https://`, `"public": false`, and headers
  `endpoint` may give. A plugin that takes `endpoint_port` (v1.7) is told
  the port; another answers for the one it knows. One that fails a check, names another port, or is not
  an object (a string cannot say that it is private) is passed over, and
  `endpoint` is called as before. Give one only if it answers once a server
  listens on that port: pill waits on it, and calls `endpoint` for any later
  connection.

## Jobs in a sandbox

A job a thread starts with `job_start` and `sandbox` runs in a sandbox your
plugin makes, never on the thread's machine. A provider marked for heavy
jobs (`use_for_heavy_jobs`) takes every such job that names none. How many
run at once is the member's to set: a number for the provider and for the
hub (8 and 16 by default; others wait, queued), or unlimited. Under
unlimited, your plugin's own answer is the only throttle: when it cannot
make another sandbox now, fail `create` with `capacity_exhausted` (the hub
passes over it for a short while and sends jobs elsewhere, or asks again).
pill uses only the required commands:

1. `create`, then `status` until the sandbox is `running`.
2. (A plugin that says `upload_tar`, v1.7, is given the folder whole
   instead of what follows, unpacked before the command starts.)
   The thread's folder, packed on the thread's machine (what Git keeps, or
   all but `.git`, `target` and `node_modules`; never folders that hold
   keys or logins), read by the hub a piece at a time and checked by its
   size and SHA-256. It is sent as base64 on `exec`'s stdin, in pieces of
   about 1.33 MiB (1023 KiB of the archive each), every piece in a file of
   its own (`<file>.p000000`, `<file>.p000001`, ...). Each is written whole
   beside its file first (`<file>.p000000.tmp.$$`) and then moved over it
   (`mv -f`), so a piece sent again after a lost answer replaces itself
   and never adds to what is there. The first piece goes alone; once it
   arrives, up to 8 go at once, each an `exec` of its own.
3. The command, started on its own with `setsid` (or `nohup`), its output
   written to files under `/tmp`. It unpacks the folder first, reading the
   pieces in order into `base64 -d | tar -xozf -`, so unpacking is not
   held to one `exec`.
4. Short `exec` calls, every one to five seconds, that read what it printed
   since the last one, until it wrote its exit code. One whose process is
   gone without writing it (killed, out of memory) fails at once. A look
   whose answer comes back cut reads smaller pieces.
5. `destroy`, however the job ended, unless the job keeps the sandbox or
   named one already running. A sandbox made for a job that keeps it
   (`keep: true`) is destroyed too when it breaks (or the job is stopped,
   runs out of time, or its folder cannot be sent) before the command
   starts, and the job records it as destroyed. A kept sandbox whose
   command started, and a running sandbox the job named, are left alive.

So that this works, `exec` must:

- run its command in the sandbox's work folder (the folder `sync` copies
  back), the same one each time;
- pass stdin through to the command;
- take up to 8 calls at once in one sandbox, each with its own stdin
  (about 1.33 MiB), output and exit code, in any order: anything your
  plugin stages for a call (stdin in a file, say) needs a name no other
  call uses. A call it cannot take now fails with `rate_limited`, and is
  sent again a moment later, a few times at most;
- let a process the command started with `setsid` outlive the call;
- have a POSIX `sh` with `base64`, `tar`, `head`, `tail` and `setsid`.

`create` may take optional options, given only to a plugin whose
`describe` names them in `create` (`"create": ["project", "ttl", "from", "inbound"]`).
A hub leaves out any option it does not know:

- `--project <id>`: the thread's project, for `owning_thread` lists.
- `--ttl <seconds>`: how long the sandbox may live: the job's time limit and
  a margin, so a provider that stops sandboxes by itself never stops one
  mid-job. A heavy job always passes `--ttl`. A thread's sandbox (on a
  plugin that declares `capabilities.endpoint: true`) is made without it,
  because the hub sleeps an idle one itself (`sandbox_idle_ms`). A plugin
  that takes `--ttl` must default an omitted one to a long time (24 hours,
  `86400`, on boat.dev, E2B and Modal, moved on by each `resume` where the
  provider can extend a sandbox; a week on Morph, which makes no thread's
  sandbox) or ask no fixed stop at all, never a short default such as an
  hour that would stop a thread's sandbox while it is in use. Where a
  provider's plan caps the time (boat.dev's free trial: 2 hours), a
  thread's sandbox asks the cap instead; a job's `--ttl` past it is
  refused, never cut short.
- `--from <base>` (v1.1): boot from a warm base, by its `name` or `id` as
  `warm list` gives them, instead of from `--image`. `--image` is still
  given; the plugin may use it for the machine's size. A base that is not
  there fails with `not_found`. One that is there, and that no sandbox can be
  made from any more (its image was replaced or removed under it, a `409` at
  the provider), fails with `conflict`, though `warm list` may still say it is
  `ready`. pill then boots from no such base again: it makes the sandbox from
  another base or from `--image`, deletes that one (`warm delete`) and saves it
  anew. Give `conflict` for nothing else, and only when no sandbox was made: a
  provider that is busy, or out of room, has its own codes.
- `--inbound <mode>` (v1.1): who may connect to the sandbox from outside,
  in the provider's own modes. For a sandbox that runs for someone who is
  not the owner, pill passes the mode the plugin names as its most closed
  (`capabilities.closed_inbound`, below), and only that one. A plugin that
  names none is given no `--inbound` at all, so its own default holds:
  pill never passes another provider's mode (boat.dev's `boat-only`) or a
  made-up one (`closed`). A mode the plugin does not know exits 2 with
  `invalid_input`.
- `--isolated` (v1.1, a flag with no value): the sandbox gets none of the
  provider account's environment: no variables, secret files or
  credentials, and nothing that lets it act on the account or on other
  sandboxes. With `--from`, credential files saved in the base are
  removed too. pill passes it for every sandbox that runs for someone who
  is not the owner, together with the plugin's most closed `--inbound`
  when it names one.
- `--job <id>`: the heavy job the sandbox is made for, never given for a
  thread's own sandbox. Keep it with the sandbox (a label, a tag) from the
  request that makes it, and say it back in `list` as `job`, with `kind`
  `"job"`. A hub that restarts while `create` still runs never learns the
  new sandbox's id: it finds the sandbox by its `job`, and destroys it. A
  plugin that does not take it leaves such a sandbox running until its time
  to live ends it, or someone destroys it. These codes say that nothing was
  made, and the hub then looks for nothing: `invalid_input`, `unsupported`,
  `size_refused`, `unauthorized`, `forbidden`, `api_key_action_forbidden`,
  `quota_exceeded` and `rate_limited`. Give one from `create` only when that
  is sure. Once an answer to the request that makes the sandbox was lost, or
  its id is known, a later refusal (a `429`, a key taken back) is about that
  call alone: delete the sandbox if you know its id, then fail with
  `create_failed`, naming the id. One that cannot be deleted is still there:
  succeed with its `id` and `"state": "starting"` instead (why, on stderr),
  so pill knows of it. pill asks its `status`, destroys it as it never runs,
  and tries again elsewhere.
- `--ephemeral` (a flag with no value): the sandbox is never stopped to be
  resumed, forked or saved as a warm base, so the provider turns off
  background snapshots of it (boat.dev: `"snapshots": false`), and stopping
  it may erase it. It may be given with `--from`. pill passes it for a heavy
  job's sandbox destroyed when the job ends (the default), and for one the
  job keeps (`sandbox.keep`) only with `sandbox.snapshots: false`; never for
  a thread's own sandbox or one a warm base is saved from. A kept one lives
  on after its job, until its time to live ends it or it is destroyed: never
  take the flag as leave to delete it sooner. A plugin that takes no
  background snapshots leaves `ephemeral` out of its `create`: pill then
  never passes it, and refuses no job for it.

A heavy job's sandbox is made hardened wherever the plugin takes it:
`--isolated`, and the plugin's most closed `--inbound`
(`capabilities.closed_inbound`; boat.dev's `boat-only`) when it names one,
so no job's sandbox holds its creator's logins or is open to all. A job
may also name a warm base (`sandbox.from`, passed as `--from`) and a time
to live (`sandbox.ttl_s`, 600 to 28800 seconds, passed as `--ttl`; without
it, `--ttl` is the job's timeout and a margin wherever the plugin takes
one). A base or a time to live asked of a plugin that cannot keep it is
refused, never left out: the sandbox would not be the one asked for.

`--isolated` strips the provider account's environment from the sandbox
(boat.dev: `noEnv`), but not what a base's own file system holds: a
sandbox booted `--from` a base keeps every file baked into that base when
it was saved. A base is only as clean as the sandbox it was saved from:
save bases from isolated sandboxes, and never bake a credential into one.

pill notes each sandbox a job made until it is destroyed. A destroy that
fails is tried again every few minutes, and one left by a hub restart is
destroyed when the hub starts again. Before each `create` it notes the job
and the provider too, so one still being made as the hub stopped, or whose
`create` never answered, is looked for by its job (`list`, with `--job`
taken) and destroyed; the thread it was made for, or that project's Hive,
may destroy such a sandbox by its id as well (`sandbox_destroy`). A
thread's own sandbox (v1.1, below) is noted the same way, by its thread and
provider: one whose `create` never answered is looked for by the `thread`
its `list` item gives, and destroyed, but never one the hub knows to be a
job's. So a plugin that lists its sandboxes should give each its `thread`,
and its `job` where it takes `--job`. A sandbox a job keeps
(`sandbox.keep`) is noted too, as kept, until its job's end is recorded:
a hub that restarts before then destroys it, and says so. From then it is
the member's: the member, the thread whose job kept it, or that
project's Hive (never a contact's conversation) may open a port of it
(`sandbox_preview`), revoke the links to one (`sandbox_preview_revoke`,
v1.4), run in it again (`job_start` with `sandbox.sandbox`) or destroy it
(`sandbox_destroy`); its time to live ends it otherwise.

## v1.1: thread sandboxes

A thread can run in a sandbox: `pill-node sandbox-server` runs inside it,
and the hub connects to it. For that, a plugin declares two more
commands under `capabilities` in `describe` (not under `fields`, which a
hub checks against the keys it knows). `api` stays `1`; a hub that does
not know `capabilities` ignores it.

```jsonc
{
  "api": 1,
  "name": "boat.dev",
  "create": ["project", "ttl", "from", "inbound", "isolated"],
  "fields": { "live_sandboxes": true, "stop_action": true, "warm_bases": true },
  "capabilities": { "endpoint": true, "resume": true }
}
```

`capabilities` may also hold `"closed_inbound": "<mode>"`: the plugin's
most closed inbound mode, in its own words, given as `create --inbound
<mode>` for a sandbox that runs for someone who is not the owner. It is
1 to 64 ASCII letters, digits, `-`, `_`, `.` or `:`, never starting with
`-`, and `create` must name `inbound`; `describe` is refused otherwise.
Left out, nothing is passed and the plugin's default holds: a plugin whose
default is already closed (say, `private-only`) names none.
boat.dev's is `boat-only`.

```jsonc
{
  "api": 1,
  "name": "Lab Sandbox",
  "create": ["project", "ttl", "from", "inbound", "isolated"],
  "fields": { "live_sandboxes": true, "stop_action": true },
  "capabilities": { "endpoint": true, "resume": true }   // no closed_inbound: `private-only`, its default, holds
}
```

| Capability | Command | Output |
| --- | --- | --- |
| `endpoint` | `endpoint -- <id> --port <p> [--public]` | `{"url": "https://...", "port": <p>, "public": false}` |
| `resume` | `resume -- <id>` | `{"id": "...", "state": "running" \| "starting"}` |

The options of `endpoint` may come before `--` or after the id.

- **`endpoint`** gives an HTTPS URL that reaches port `<p>` in the
  sandbox (`1` to `65535`; anything else exits 2 with `invalid_input`).
  By default the URL is private: it only works with a key in the URL
  (boat.dev's `?_token=`), and it reaches a service that listens only on
  the sandbox's `127.0.0.1` (every interface, for a provider that says
  `bind_all_interfaces`, v1.2). The hub uses that URL for the sandbox
  server's WebSocket (`/ws`) and `/healthz`. `--public` gives a URL with
  no key, for dev previews only, and only when it is passed explicitly.
  Without `--public`, the plugin answers only once it knows the URL is
  private. When the provider does not say so, it fails with
  `not_private` and prints no URL. `"public"` in the answer says what the
  URL is, not what was asked. Calling it again for the same port gives
  the same URL. Other errors: `inbound_closed` (the sandbox takes no
  connection from outside, and the caller cannot open one), `bad_answer`
  (no `https://` URL), `not_found`.
- **The URL is a secret.** It is written to stdout, in the answer's JSON,
  and nowhere else: never to stderr. Any error message has the key removed
  (`_token=[redacted]`), in any letter case and percent-encoded too.
- **`resume`** wakes a stopped sandbox from its snapshot and waits until it
  runs.
  - A sandbox that is running already answers `running`.
  - One that is still being stopped is waited for, then woken. It is never
    reported `running` until the provider has accepted the wake.
  - One that is still waking when the call runs out of time answers
    `starting`, and pill then asks `status`.
  - **Keep-alive (optional).** pill may pass `PILL_SANDBOX_TTL_S`, a
    positive number of seconds: the time to live of a job about to run in
    a kept sandbox (as `create --ttl` would give it). pill passes it only to
    a plugin that takes `--ttl`, when it wakes such a sandbox or finds it
    running already, so the provider's own auto-stop never stops the
    sandbox under the job. A keep-alive `resume` on a running sandbox
    that answers `starting` is asked once more when `status` reads it
    running: twice at most, and a failed one never again. A plugin that
    sets auto-stops moves the
    sandbox's to at least that many seconds from now once it runs, held
    within its `--ttl` bounds, and never earlier (a thread's sandbox keeps
    its longer time). Where a plan caps the time (boat.dev's free trial),
    it asks the cap instead. Moving it is best-effort: a refusal never fails
    `resume`. A missing, blank or invalid value is no time asked. A plugin
    with no auto-stop ignores it. pill reads `resume`'s answer as before.
  - Errors:
    - `snapshot_expired`: the provider deleted the snapshot (boat.dev does
      after 14 days stopped). pill then makes a fresh sandbox.
    - `resume_failed`: it failed, or went back to stopped while it was
      waking. The provider's reason is in `message`.
    - `sandbox_stopping`: a stop outlasted the call.
    - `not_found`.
    - The provider's own code otherwise, for example `rate_limited`,
      `payment_required` or `no_ready_machine`.
- **Time.** Without `PILL_SANDBOX_TIMEOUT_S`, a v1.1 call keeps to the 30
  seconds a hub gives a read: `resume` and `warm save` answer within 25
  seconds, and `create` keeps its own 180 seconds. With it, each answers
  3 seconds before the time runs out, and waits at most:

  | Call | Most it waits |
  | --- | --- |
  | `resume` | 120 seconds |
  | `warm save` | 600 seconds |
  | `create`, `--from` included | 180 seconds |

  Every `exec` gets `PILL_SANDBOX_TIMEOUT_S` too (a job's, from v1, and a
  thread sandbox's): the seconds pill gives that call, longer for a piece
  of a folder sent than for a look at a running command. An `exec` answers
  3 seconds before that time runs out as well.

  On time out, `resume` answers `starting`, `create` answers `starting`,
  and `warm save` fails with `timeout`. In every case the work goes on at
  the provider.

A command for a capability not declared exits 3 with `unsupported`, as
for an undeclared field.

### Several providers, tried in order

A thread, a project or the workspace may name several providers for its
threads' sandboxes: `sandbox:auto` (every provider that runs threads, in
the order the workspace lists them) or `sandbox:<p1>,<p2>,...` (those, in
that order). A new thread's sandbox is made at the first that can. When
`create` fails, the next is tried, unless the failure is the ask's own:

- these error codes, matched trimmed and in any letter case, end the
  tries: `invalid_input`, `bad_args`, `unsupported`, `not_found`;
- so does an answer dropped for printing its secret back.

Every other failure passes the thread on: any other code (`capacity_exhausted`,
`provider_paused`, `unavailable`, `network`, `http_502`, `create_failed`,
`bad_answer`, `unauthorized`, `no_credential`, a code pill does not know),
a plugin that cannot be run on the hub's machine, has no key kept, cannot
say what `create` takes, does not answer in time, crashes with no code or
answers with no JSON or no sandbox id, and a sandbox made that never
reaches `running`, which is destroyed first. Heavy jobs keep the same rule.
For someone who is not the owner, only providers that keep a sandbox
isolated are tried.

A thread whose sandbox is made stays at that provider: it is woken and
reached there, never moved while the provider has it, so its files are
never split across two. Only once that sandbox is gone (`snapshot_expired`,
`not_found`) is a fresh one made, at that provider first, then the next.
With every provider refusing, the thread runs nowhere and says why each
could not: never on a machine of the workspace instead. `sandbox:<p>`
alone names one provider, and is never passed over.

### boat.dev

`pill-sandbox-boat` maps v1.1 onto boat.dev's API (`https://boat.dev/openapi.yaml`):

| Command | boat.dev |
| --- | --- |
| `endpoint` | `POST /sandboxes/{id}/host` `{"port", "localhost": true, "public": false}` (`public: true` with `--public`); answers `url` (`?_token=` unless public), `access`, `isProtected`. All within the call's 25 s. `409 localhost_relay_failed` naming `EADDRINUSE` (the sandbox's address and port are taken: by a service on `0.0.0.0`, or by a relay hosted before) looks the port up in `GET /sandboxes/{id}/ports`: listed with `localhost: true`, its URL is handed on as it is, through the same `https://` and privacy checks (a private relay asked `--public`, or one with no URL yet, gives the `409` back; it is never re-hosted without `localhost`); not listed so (or `404`/`405`/`410`/`501`), `POST /sandboxes/{id}/host` is asked once more with `"localhost": false`. Any other failure of the look, a look answering no `ports` list, a port boat.dev never lists (`6080` VNC, `8190` browser stream: no look at all), a call's time spent before the look or the second ask, and a `localhost_relay_failed` without `EADDRINUSE`, give the `409` back, scrubbed. `500 host_failed` naming `Route registration error: 409` (boat.dev's proxy holds a stale route for the port, which asking again never clears), on either ask, unhosts the port with `DELETE /sandboxes/{id}/ports/{port}` (`404`, not hosted, is as good) and asks that `POST` once more, one such repair a call; a second one, a `DELETE` that fails otherwise, a call's time spent before the `DELETE` or the `POST` after it, and `6080`/`8190` (never unhosted) give the `500` back, scrubbed. The hub asks one sandbox for one address at a time, so its asks never race for a route |
| `resume` | `GET /sandboxes/{id}` first: `ready`/`running`/`idle` is `running`; a waking state is polled. Then `POST /sandboxes/{id}/resume` `{}` (`202`, `status: resuming`), and `GET` until `ready`, `running` or `idle`, 250 ms after the `202`, then 500 ms, 1 s and 2 s apart; whatever is asked again (a `POST`, a look that failed) waits 2 s. `archiving` is asked to resume too, never waited out: boat.dev ends the stop and gives the same machine back, where saving the disk may take minutes. A `409` or a `5xx` on that `POST` while a look reads `archiving` is asked again, a look before each ask, until a `POST` sent once a look reads it stopped is refused too, and given back then, or when the call's time is up: a `409` is then coded `sandbox_stopping`, whatever boat.dev's own code, its message kept, so pill tries it again. After a `409 sandbox_stopping` a `5xx` is given back at once, and so is another `409` once a look reads it stopped. Back to `archived`/`archiving` after the `202`, or `error`/`cancelled`, is `resume_failed` with `Sandbox.error`; but a look sent sooner than 2 s after the `202` that reads it stopped (however late it answers), and one that still reads `archiving` after a `202` that ended a stop, is looked at again. `409 sandbox_stopping` is asked again until the call's time is up, then given back; a `POST` with no answer (`network`: it may have been taken) is followed by a look, a poll later, before it is asked again, or after a `sandbox_stopping` is only asked again, since no look is believed until a `202`. When the call's time is up the newest of these errors is given back: a `network` replaces an older `sandbox_stopping`, and a look that answered in between does not clear it (never a bare `timeout`), but for one that reads `updating`, which clears a refusal (it was the update's), except after a `POST` lost to a network error: that `network`, or the `409` after it, is kept, unless the look is the one right after a `409`, which settles both; `409 snapshot_data_expired` is `snapshot_expired`; `404`/`410` is `not_found`. `updating` (boat.dev's own work on a live sandbox: a host or image update) is waited out, never taken for waking: running after is `running`, stopped after is resumed. Any other `409` on `POST /sandboxes/{id}/resume` reads the sandbox: `updating` goes back to waiting, running is `running`, a waking state is waited for, anything else gives the `409` back (bar a stop, above); a look that fails for a moment (no answer, `5xx`) gives nothing back at once: it looks again a poll later, or after a `sandbox_stopping` asks again; and after a `POST` with no answer, and no `202` since, a sandbox still stopped (not failed or deleted) is asked past the same way, and that `409` given back only when the call's time is up. A `503` on it that says only that boat.dev is busy (`service_unavailable`, or no code: `http_503`) is `overloaded`, its message kept, so pill asks again later; one with another code keeps it. Still waking or `updating` when the call's time is up: `starting`, and pill asks `status` after |
| `status` | `GET /sandboxes/{id}`: `ready`/`running`/`idle` is `running`; every waking state, `updating` among them, is `starting`; `deleted`, `404` and `410` are `not_found`; anything else is `stopped`. `updating` counts as active in `count` and `list` (`state=` filter included) |
| `stop`, `kill` | `POST /sandboxes/{id}/stop` `{}`. A `400 stop_failed` whose message names `updating`, and a `409` while a look reads `updating`, are asked again a poll apart until the call's time is up, then the last refusal is given back (never a bare `timeout`; a stop asked and not answered in its time is `network`); never said stopped while it is active. Any other `409`: stopped if a look finds it no longer active; asked again if the look reads it active and not `updating` (the update may have just ended), twice in a row at most, at once and then a poll later; given back if it lasts, the look fails or the time is up. `kill` takes `404`/`410` (on the stop or the look) as stopped; `stop` passes the stop's on as `not_found` |
| `destroy` | `DELETE /sandboxes/{id}` with `X-Ascii-Confirm-Delete: {id}`; a transient failure (network, `502`-`504`) is asked again once, a poll later. An active sandbox (`409`, or a `400 stop_failed` naming `updating`) is stopped first, then the delete asked again 500 ms apart; a stop refused while boat.dev updates it is asked again once the update is done. A stop `409` after which a look reads it active and not `updating` is asked again as `stop` asks it, with no delete between, and given back if it lasts or the look fails: it counts as stopped only once a stop is accepted or a look finds it no longer active. `404`/`410` (on the delete, the stop or the look) is destroyed. A refusal met with too little of the call's time left to stop and ask again is given back; when the call's time runs out before the next ask (spent by a pause, or by a stop slow to answer), the newest refusal of the delete or its stop is given back, recorded on every delete refusal and every stop refusal asked again (a stop `409` counted as stopped, as a look finds it no longer active, is not recorded; never a bare `timeout`, nor an older refusal such as a `503` asked again before a `409`). A stop asked and not answered in its time is `network` |
| `resume` keep-alive | Once running: `PATCH /sandboxes/{id}` `{"ttlSeconds", "extendOnly": true}`. A thread's sandbox (`pill.lifetime=thread`) always `86400`; any other `PILL_SANDBOX_TTL_S`, held to 600-28800, and nothing when it is not given. `400 trial_auto_stop_required` is asked once more at `7200`; any other refusal leaves the auto-stop as it was |
| `exec` | `POST /sandboxes/{id}/commands`. `409` while the sandbox is made, woken or updated is asked again; `409 sandbox_running_stop_first`, a `409 sandbox_not_ready` naming a stopped, archived or failed state, and a `409 machine_not_running` that says it is stopped (``Sandbox bx_... is stopped. Run `boat resume bx_...`, then retry.``) or failed are given back at once |
| `upload-tar` (v1.7) | `gzip` or `none` (`zstd` is `unsupported`). The archive goes in parts of 4 MiB, four at once: each is a `PUT /sandboxes/{id}/files` `{"path": "/home/user/.pill-upload-<random>.<part>.<try>", "content", "encoding": "base64"}`, which boat.dev writes there itself, so a `boat-only` sandbox takes them too. The archive is looked through on the hub's machine meanwhile, and one `POST /sandboxes/{id}/commands` unpacks it with the sandbox's `tar` only once that found nothing unsafe and all of it arrived; what was put is removed, best effort, also where the upload fails, the parts still on their way given 5 s to land first (none once the call is cancelled or out of its time). A folder that holds links already is asked for them first: an archive that would go through one is `unsafe_archive`. So is one that unpacks to more than 8 GiB, holds more than 2,000,000 entries, or has more names than are looked through in memory: pill sends a job's folder in pieces then. An archive of 1 MiB or less goes as that command's stdin instead, in base64. A part is sent again under a new name: while the sandbox is made, woken or updated, as `exec` is, and three times in all where boat.dev does not answer, is busy (`502`-`504`) or says `429`, as long as its failed tries took less than 75 s together: one that takes that long is not sent again, so that the pieces have the rest of the time. Once one part is given up, or the archive is found unsafe, none is sent or sent again. Parts that are refused (a key without `file.write`), fail on a server error or get no answer, or that are then not there whole to be read, are `unsupported`, with why on stderr: pill then sends the same in pieces over `exec`. A `401`, `402`, `429` or a sandbox that is gone is said by its own code. An upload in parts ends with one line on stderr, `upload_tar sandbox=... outcome=... bytes= parts= lanes= retries= retry_409= retry_423= retry_425= retry_429= retry_transient= retry_ms= part_p50_ms= part_max_ms= put_ms= unpack_ms= total_ms=` (`-`: not come to), and the first 6 parts sent again are said there as they are (`part= retry= status= code= tried_ms= backoff_ms=`): numbers and codes alone |
| `warm list` | `GET /saved-snapshots` (one page, no cursor): `name`, `snapshotId` as `id`, `sizeBytes` as `gb`, `createdAt` as `saved_at`, `status` as `state` |
| `warm save` | `POST /saved-snapshots` `{"sandboxId", "name"}` (`202`, `saving`), then `GET /saved-snapshots/{name}` until `ready` or `failed`. A name saved before is replaced once the new save is ready, so the plugin reads its `snapshotId` first, and takes `ready` only once it has seen `saving` or a new `snapshotId`. `409 save_in_progress` (a save under the name is running) and `402 credit_required` (the wallet pays $0.0448 a day for each saved snapshot past the plan's and is empty) are passed on by their codes; `failed` is `save_failed` |
| `warm delete` | `DELETE /saved-snapshots/{name}`; an `--id` is matched to its name with `GET /saved-snapshots` first |
| `create` | `POST /sandboxes` `{"type": "<size>"}`: `--image` `small`, `default`, `large` or `xlarge` as given, any other image (`pill-rust`, `ubuntu:24.04`) `default`. The answer's optional `image` is that size, `running` or `starting` alike, so a job can say when it fell back to `default`. A `403 machine_class_plan_required` (the plan does not have that size) or a `type_too_small` (its disk does not hold what the warm base does) is `size_refused` where a size was asked for |
| `create` retries | Each `POST /sandboxes` carries an `Idempotency-Key`; a transient failure (network, `502`-`504`) is asked again under the same key twice at most (E2B's bound), after a poll's pause and then two (2 s, then 4 s), a `409 idempotency_in_progress` between them or not, and `409 idempotency_in_progress` (boat.dev still making the sandbox for that key) a poll apart under it, so boat.dev makes one sandbox for it (`503`, `409`, `502`, `201` is one sandbox, none deleted), and only while the wait leaves that ask's pause and 5 s for its `POST`. A last `503` that says only that boat.dev is busy (`service_unavailable`, or no code: `http_503`) is `overloaded`, its message kept, so pill asks again later; one that names its capacity (`capacity_exhausted`) keeps its code. After a lost answer (or a `409 idempotency_in_progress`) a sandbox may have been made, so a last refusal in a code that says nothing was (`invalid_input`, `unsupported`, `size_refused`, `unauthorized`, `forbidden`, `api_key_action_forbidden`, `quota_exceeded`, `rate_limited`) is given as `create_failed`; any other code (`capacity_exhausted`, `overloaded`, `http_500`) is passed on as it is, so pill can still wait for room, and looks for the sandbox all the same. Only `create`'s first `POST` takes 60 s outright; every other (a same-key re-ask, a fresh one) ends within what is left of the wait, 60 s at most and 5 s at least. Any other refusal (`4xx`, `500`, `501`: the key, the account, the ask, capacity) is never asked again: passed on at once by its own code (after a lost answer, as above), save a thread's `400 trial_auto_stop_required`, asked once more at `ttlSeconds: 7200`. A sandbox that lands in `failed`, `error`, `cancelled`, `deleted`, `stopped` or `archived` while starting, or cannot make `/home/user/work`, is deleted as `destroy` deletes it (a transient failure of its `DELETE` asked again once; a running one stopped first) and a fresh one asked under a new key: 3 sandboxes at most, within `create`'s one wait. So is one still starting 60 s after its `POST` answered (`PILL_SANDBOX_BOAT_BOOT_WAIT_MS`, in milliseconds; `0` for no such limit), unless it starts from a warm base (`--from`), reads `updating`, the latest look at it was not answered, or no attempt or no time for a fresh one's `POST` is left: that one is kept, and said `starting` if the whole wait runs out. One whose delete fails, whether it failed, could not make `/home/user/work`, was given up so or could not be looked at (the key taken back), is still there and may yet start: `create` asks no fresh one and says it `starting` at once, with why on stderr, so the hub records it (a job's in its destroy ledger), asks `status`, and if it never runs deletes it and tries a fresh one or the next provider: at once for a job's said `stopped`, after 6 looks in a row that say so (about 3 s) for a thread's. `create`'s one wait is 177 s under the hub's 180 s call (the call's time less the 3 s answer margin; 180 s when pill gives none). Once a sandbox is made, each look, its work folder's `mkdir` and a failed one's delete end within what is left of the wait (1 s at least); one running with less than 5 s left is said `running` without the `mkdir`, which `exec` makes before each command, and so is one whose `mkdir` the wait alone cuts short (never refused or failed: a sandbox still being made past the wait's end, too little of it left to ask, a request let go at its end, or a command timeout the wait shortened), never deleted. A `mkdir` that exits non-zero, is refused for good, or fails with time left still fails the sandbox. A fresh one is asked only once the failed one is deleted (`DELETE` answered, or `404`/`410`) and while the wait leaves a poll's pause and 5 s for its `POST`. Otherwise, for one deleted, `create` fails at once with `create_failed`, naming the sandbox, and `(after N attempts)` past the first |
| `create --from` | `POST /sandboxes` `{"from": "<name>"}`: a name, or a share code (`bsh_...`) as given; an id is matched to its name first. `type` is sent for any `--size`, `default` too, and for an `--image` of `small`, `large` or `xlarge`; with no `--size` and any other `--image` (`default` too), the size the base was saved from. The answer leaves `image` out: it started from the base, not a size |
| `create --inbound` | `POST /sandboxes` `{"network": {"inbound": "open" \| "boat-only"}}`. boat.dev lets only a key with `network.write` (its `admin` preset) set a network policy, a tighter one included; any other key gets `403 api_key_action_forbidden`, passed on by that code (not `unauthorized`) |
| `create --isolated` | `POST /sandboxes` `{"noEnv": true}`, `keepFiles` never sent: none of the account's environment, secret files or credentials, the sandbox confined to itself; with `from`, the base's per-sandbox env is dropped and its third-party credential files removed |
| `create --ephemeral` | `POST /sandboxes` `{"snapshots": false}`: no background disk and Docker snapshots, which pause every running container while they are taken (`docker exec` and `docker compose up` fail meanwhile). A stop then erases the sandbox, so `destroy` takes a `404` or `410` after its stop as destroyed. Without the flag `snapshots` is not sent, and boat.dev's default (on) holds |

Base names are boat.dev's: 1 to 63 lowercase letters, digits or dashes,
starting with a letter or digit, and none of `latest`, `tree`, `pull`,
`rm`, `save`, `current`, `self`, `new`. With `inbound: boat-only` boat.dev
drops every connection to the sandbox except its own. SSH and raw ports
stop working, while commands, files and a private `endpoint` from the hub
still work. `boat-only` keeps connections out; it does not keep the
account's secrets out of the sandbox, which only `--isolated` does.

## v1.2: sizes, GPUs, endpoint headers

Every v1.2 key is optional and left out when empty, so a plugin that says
them stays readable by an older hub, and an older plugin by a newer hub.
`api` stays `1`. `crates/sandbox-sdk` has them as types.

```jsonc
{
  "api": 1,
  "name": "Modal",
  "secrets": ["MODAL_TOKEN_ID", "MODAL_TOKEN_SECRET"],
  "create": ["project", "ttl", "size", "vcpu", "ram_gb", "gpu"],
  "fields": { "live_sandboxes": true, "stop_action": true },
  "capabilities": { "endpoint": true, "bind_all_interfaces": true },
  "resources": {
    "sizes": [{ "name": "small", "vcpu": 1, "ram_gb": 2 }, { "name": "default", "vcpu": 2, "ram_gb": 4 }],
    "max_vcpu": 16, "max_ram_gb": 32,
    "default_vcpu": 2, "default_ram_gb": 4,
    "gpus": ["T4", "L4", "A10"]
  }
}
```

- **`describe.resources`**: the named sizes its sandboxes come in,
  smallest first; the most `--vcpu` and `--ram-gb` it takes; what a
  sandbox asked no size gets; and the GPU types `--gpu` takes, in the
  order a member's GPU ceiling is read in. A size or GPU name is 1 to 64
  letters, digits, `-`, `_`, `.` or `:`, never starting with `-`; a hub
  drops any other. A size's `ram_gb` and `default_ram_gb` may be a positive
  fraction of a GiB, to the MiB (`0.5` is 512 MiB); say whole ones as
  integers (`4`), all that a hub from before fractions reads. `max_ram_gb`
  and `--ram-gb` are whole GiB.
- **`describe.resources.templates`** (optional, left out when empty): the
  templates its Linux sandboxes start from by name, in the order pill
  shows them: `["t3os", "agent-browser"]`. Each is 1 to 64 letters,
  digits, `-`, `_` or `.`, starting with a letter or digit, at most 32,
  each once (case aside), and never `macos`, `windows`, `gpu` or `gpu-*`,
  nor a size's name (`small`, `medium`, `default`, `large`, `xlarge`,
  `max`, or one of its own `sizes`): a hub drops any other. `create --image <template>` starts a sandbox from
  one, or from a version of it (`t3os@v1`). A plugin that lists templates
  refuses a base it does not have (`unsupported`, or `invalid_input` for
  what is no base's name, naming the base or `--image` in its message)
  rather than start another in its place. One that lists none may start
  its own default instead, as boat.dev (whose `--image` is a size) and
  Modal (for what is no registry image) do. Either says in `image` what it
  started from: a job whose `image` differs is warned of it, and a thread
  that named its base is never left on another: that sandbox is destroyed
  and the next provider tried.
  - A heavy job (`sandbox: { image }`) or a thread (`sandbox_image`) that
    names a listed template goes only to providers that list it. A base no
    provider lists (a Docker image) goes to each in order, and one a
    plugin refuses passes the job or thread to the next (`size_refused`),
    never counted against it. An `invalid_input` that names neither the
    base nor `--image` is another fault, and is not passed on.
  - An `invalid_input` names the base when its message holds it as it was
    passed to `--image` (`t3os@v1` with its version), case aside, as a word
    of its own. An ASCII letter or digit, `-` or `_` right before or after
    it makes it part of a longer name, and so does a `.` with one of those
    on its far side: `t3os`, `my-t3` and `t3.medium` do not name `t3`.
    Anything else ends the word: a space, a quote, a full stop, `@`, `/`,
    `:`, or a letter of another script (`没有t3模板` names `t3`). Quote the
    base (`` no `t3` here ``), or say `--image`, which always counts.
  - The member may set a provider's **Default template** (Settings,
    Places): what its Linux sandboxes start from when none is asked for,
    passed as `--image`. It is cleared when the plugin stops listing it. It
    is never a size's name, nor is a thread's `sandbox_image` (a plugin may
    read `--image xlarge` as a size). A job that fails over from a provider
    with a default template to one that starts from another base is warned
    of it. A thread's sandbox started from a template never boots from a
    warm base.
  - Never for a macOS or GPU sandbox, each of which has a base of its own:
    `--image` stays `default` with `--os macos`, no default template is
    passed with `--gpu`, and pill refuses a job naming a listed template
    with either. An `image` of `macos`, `windows`, `gpu` or `gpu-*` is
    refused before any plugin is asked, with `gpu` or without, so none is
    had past Allow macOS or Allow GPUs.
  - A plugin run by pill is given none of the hub's environment, so one
    that reads a default of its own from a variable (instabox.sh's
    `INSTABOX_TEMPLATE`) does so only when it is run by hand.
- **`create`** takes `--size <name>`, `--vcpu <n>`, `--ram-gb <n>` and
  `--gpu <type>` when `create` names `size`, `vcpu`, `ram_gb` or `gpu`.
  They are passed only for a heavy job that asks for them (`job_start`'s
  `sandbox: { size, vcpu, ram_gb, gpu }`): a thread's sandbox is always
  made at the provider's base size. A plugin that takes numbers also says
  the most it takes, `max_vcpu` and `max_ram_gb` in `describe.resources`:
  each is passed only where its own most is said. Otherwise a job that asks
  numbers is given as `--size`, the smallest of `sizes` that holds them
  (never one past the ceiling below), or refused where no `sizes` are
  said. `--size` is always one of the plugin's own names: where it names no
  `medium`, a job's `size: "medium"` is its `default`, and where it names
  no `default`, `size: "default"` is the size that `default_vcpu` and
  `default_ram_gb` both match. With neither, the job is refused there. A
  plugin refuses a size or GPU it does not have with `invalid_input` (exit
  2), and one its provider refuses for this account or template with
  `size_refused` (exit 1), only when a size was asked for and nothing was
  made: E2B's `400` where resizable templates are not enabled. The next
  provider is then tried.
- **Max job size.** pill holds every heavy job to a ceiling per provider
  before `create`: the member's (Settings, Places, a provider's Max job
  size; Max vCPU and Max RAM where the provider says numbers), else its
  standard size (the one named `default`, else the one an unsized sandbox
  gets). An `--image` that names one of its sizes counts as that size. A
  job past it is refused at that provider and goes to the next in order;
  a job with no size is made at the ceiling when the provider's default is
  past it, as is one when the member's Max vCPU or Max RAM is under the
  provider's default. A provider that says no default is held to its
  smallest size, or, saying numbers alone, refuses numbers until the
  member sets them. A Max vCPU or Max RAM set there holds a job with no
  size too: its default is not known, so the job is made at the ceiling,
  or at the largest size within it where numbers are not taken, or refused
  where none fits. Say
  `default_vcpu` and `default_ram_gb` (or a size named `default`) to have
  such a job left at the default. A GPU is asked only of a provider that lists GPUs and
  whose member turned on Allow GPUs (up to its Max GPU, in the order the
  provider lists them, cheapest first): a heavy-job provider so set takes
  GPU heavy jobs. A Max GPU the provider no longer lists closes GPU jobs
  there until it is set again. Where a GPU type sets its sandbox's size
  (instabox.sh), `--gpu` goes alone: a job that asks a size or numbers with
  it is refused there, and the Max job size does not hold one that asks
  none. A size or GPU a plugin refuses passes the job
  to the next provider (`size_refused`), never counted against the one
  that refused it.
- **`endpoint.headers`**: a private address may be guarded by headers
  rather than (or with) a key in the URL:
  `{"url": "https://...", "port": 8080, "public": false, "headers": {"X-Preview-Token": "..."}}`.
  pill sends them on every request to the address, its own
  `X-Pill-Sandbox-Secret` set after them. At most 16, each name letters,
  digits and `-`, each value at most 4 KiB a header can carry, and never
  `X-Pill-Sandbox-Secret`, `Host`, `Upgrade`, `Connection`,
  `Content-Length`, `Transfer-Encoding` or a `Sec-WebSocket-*`: an answer
  with one is refused. They are secrets, as the URL is: never in an error,
  never in a log. A value is the address's own token, never the
  provider's key: an answer that echoes `PILL_SANDBOX_CREDENTIAL` is
  refused. A plugin with no token of the address's own fails closed
  (`not_private`, or exit 3 `unsupported`).
- **`capabilities.bind_all_interfaces`**: the provider's edge reaches a
  sandbox's server only on every interface (`0.0.0.0`), never on loopback
  alone (Blaxel, Modal). pill then starts `pill-node sandbox-server
  --listen 0.0.0.0:<port>` (`127.0.0.1:<port>` otherwise); the server asks
  its secret on `/ws` either way. A gateway may keep `/healthz` for itself
  (Blaxel's answers it without its token). `pill-node sandbox-server`
  serves `/healthz` and `/ws`; `/_pill/healthz` is the path the e2e
  sandbox-provider suite's own probe server answers, so its checks through
  an endpoint never read a gateway's answer as the sandbox's.
- **Codes.** `create` and `resume` may fail with `payment_required` (the
  account is out of credit) or `rate_limited` (asked too often; try
  later): pill tries the next provider in order.

## v1.3: macOS sandboxes

A provider with macOS sandboxes says so in `describe.resources.macos`
and takes `create --os <linux|macos>`. Both are optional and left out by
a Linux-only plugin, so v1.3 is read by a v1.2 hub (which ignores
`macos` and never passes `--os`) and a v1.2 plugin by a v1.3 hub (which
never asks it for macOS). `api` stays `1`.

```jsonc
{
  "create": ["project", "ttl", "isolated", "size", "vcpu", "ram_gb", "gpu", "os"],
  "resources": {
    "sizes": [/* its Linux sizes, as v1.2 */],
    "macos": { "min_lease_hours": 24, "vcpu": 12, "ram_gb": 24, "xcode_preinstalled": false }
  }
}
```

- **`describe.resources.macos`**: what a macOS sandbox is. Every key is
  optional; `{}` still says it has them. `min_lease_hours` is the least
  it bills (Apple licenses a Mac to one tenant for 24 hours at least),
  1 to 720; `vcpu` and `ram_gb` its size where every one is the same,
  1 to 4096; `xcode_preinstalled` true when full Xcode and the iOS
  Simulator come with it (else the Command Line Tools alone; left out
  when false). A hub keeps only values in range.
- **`create --os macos`** makes a macOS sandbox; `--os linux` (or no
  `--os`) the plugin's Linux one, exactly as before. An `--os` it does
  not know is `invalid_input` (exit 2). A macOS sandbox is dedicated
  Apple Silicon: `--size` and `--gpu` with it are `invalid_input`, and so
  are `--vcpu` and `--ram-gb` where every Mac is one size (instabox.sh);
  where a sandbox takes a share of a Mac (Daytona v2), `--vcpu` and
  `--ram-gb` ask that share (raised to its least, 4 cores and 4 GiB). A
  plugin accepts the provider's lease itself (the
  member allowed macOS knowing it bills a whole lease). A plugin whose
  `resources` say `macos` alone (no Linux sizes, numbers or GPUs) has
  macOS sandboxes only: it refuses a `create` without `--os macos`
  (`unsupported`), and pill never sends it a Linux job, fresh or kept.
- **Heavy jobs only.** pill passes `--os macos` only for a heavy job that
  asks it (`job_start`'s `sandbox: { os: "macos" }`), and only to a
  provider whose plugin names `os` in `create`, says `resources.macos`,
  and whose member turned on Allow macOS (Settings, Places): off by
  default, turned off by the hub when the plugin stops saying `macos`. A
  provider that cannot give one is passed over for the job (at placement,
  or `size_refused` at `create`), never counted against it. A macOS job
  is never held to the provider's Linux Max job size and never given a
  GPU. A thread's sandbox is never macOS: `--os` is never passed to it.
- **Leases.** Inside a lease's minimum a plugin's `stop` and `destroy`
  act at once (instabox.sh's `now`), so a Mac freed by `destroy` is the
  next macOS `create`'s under the same lease rather than a new lease;
  Daytona's reservations outlive their sandboxes, and its plugin makes a
  Mac under an active reservation with room before it leases a new one
  (never renewed: `auto_renew: false`). pill tells threads to keep one
  macOS sandbox (`keep: true`) and run in it again rather than make one
  per command, and to destroy it when done: with one provider allowing
  macOS, `sandbox: "<id>"` with `os: "macos"` (or its `provider`) finds
  it again; with several, `sandbox: "<id>"` with `os: "macos"` and the
  `provider` it was made on. A job that names its kept Mac and `os:
  "macos"` but no `provider` goes to the one heavy-job provider allowing
  macOS; with several, it is refused naming each (name and `sbx_` id),
  never guessed.
- **Lines run in it.** Every line pill and its plugins run in a sandbox
  is POSIX and runs on a Mac's BSD tools as on GNU's: `base64`'s decode
  flag is tried on a known value (`-d`, else a Mac's older `-D`), sizes
  read with `wc -c | tr -d ' '`, pieces with `tail -c +N | head -c`,
  checksums with `sha256sum` or `shasum -a 256`, a job's session made
  with `setsid`, else Perl's `POSIX::setsid` (every Mac has it), else its
  own process group (`set -m`), and a Mac's `tar` packs with
  `COPYFILE_DISABLE=1` (no `._` files).
- **Codes.** A plan without macOS is `payment_required`; no Mac free is
  `capacity_exhausted` (the next provider is tried); a lease the provider
  says was not accepted is `unsupported`.

## v1.4: preview revocation and lifetime

A link `endpoint` gives is a secret that may leak: into a job's command,
a log, a chat. A provider that can end the links to one port, and leave
the sandbox running, says so in `capabilities.endpoint_revoke` and takes
`endpoint-revoke`. Any plugin may say when a link stops working. Every
key is optional and left out when there is nothing to say, so v1.4 is
read by a v1.3 hub (which ignores the new keys and never runs
`endpoint-revoke`) and a v1.3 plugin by a v1.4 hub (which refuses a revoke
there without running it). `api` stays `1`.

```jsonc
{
  "capabilities": { "endpoint": true, "resume": true, "endpoint_revoke": true }
}
```

| Capability | Command | Output |
| --- | --- | --- |
| `endpoint_revoke` | `endpoint-revoke -- <id> --port <p> [--public]` | `{"port": <p>, "public": false, "revoked": true, "was_open": true}` |

The options of `endpoint-revoke` may come before `--` or after the id.

- **`endpoint-revoke`** ends every private link to port `<p>` that
  `endpoint` gave before: its keys, its headers and the address itself
  where that is what the provider can take away. When it answers, a
  request with any of them is refused by the provider's edge. Links to
  other ports, and the sandbox, stay as they were. `--public` ends the
  port's public link instead; pill never passes it.
  - `"revoked": true` is said only once it holds. A plugin that could not
    delete one of the keys, whose provider is still deleting one when the
    call's time is up (`timeout`), or that cannot tell, fails (exit 1) and
    is asked again; it never answers `"revoked": false`. All four keys are
    always given: pill takes an answer without one, with another `port`, or
    with a `public` that is not `false`, as a failure.
  - `was_open` says whether there was a link to end. Revoking is
    idempotent: on a sandbox the provider has, a port never opened or one
    revoked already answers `"revoked": true, "was_open": false`.
  - A sandbox the provider does not have is `not_found`, never a revoke
    that worked: its id may belong to another account or workspace, where
    its links still open.
  - A private link revoked is refused for good: its key, and any cookie a
    browser was given for it, open nothing again (`403`, or `404` where the
    provider took the address away), whatever is opened on the port later.
    `endpoint` for the port gives a new link with a new key, which may be
    at another URL.
  - A public link has no key to refuse: revoking it (`--public`) closes the
    port's address, and a public endpoint opened on the port later may be
    at the same URL, where an old copy of the link works again.
  - Errors: `invalid_input` (the port), `not_found`, `timeout`, or the
    provider's own code. No message holds a key, as for `endpoint`.
- **`endpoint.expires_at`**: when the link stops working, in milliseconds
  since 1970 (a whole number above 0). The earliest time the plugin knows:
  its key's end, or its sandbox's. Left out when there is none, when the
  provider does not say, or when using the sandbox moves it (a time that a
  later `endpoint` extends would call a leaked link dead while it works).
  It is the latest the link works, not a promise that it lasts: a later
  `endpoint` on the port may replace its key and end it sooner, as
  Blaxel's does. A sandbox a job kept may end later than was said, when
  another job runs in it or the member wakes it ("In pill", below).
- **`endpoint.lifetime`**: what ends it, as one word of 1 to 32 of
  `[a-z0-9_-]`: `ttl` (its time runs out, `expires_at`), `until_stopped`
  (the sandbox stops or is destroyed), `until_revoked` (nothing but
  `endpoint-revoke`). A hub shows a word it does not know as it is, and
  leaves out an `expires_at` or a `lifetime` not said so; neither ever makes
  it refuse the address.
- **In pill.** `sandbox_preview` answers with `expires_at` and `lifetime`
  where they are known, and `revocable`: whether `sandbox_preview_revoke`
  works there. For a sandbox a job kept with a time to live, `expires_at` is
  the earlier of the link's time and the sandbox's own; where that is the
  sandbox's, `until_stopped`, `until_revoked` or no lifetime reads as
  `ttl`. **A kept sandbox's end can move past an `expires_at` said
  before**, though pill counts one kept with `ttl_s` as ended then:
  - **A later job run in it.** `resume`'s keep-alive (`PILL_SANDBOX_TTL_S`)
    asks for that job's time and a margin, counted from when it starts.
    Kept with `ttl_s`, by about 15 minutes at most (a job that would not fit
    in the time left is refused; the margin is what goes past it). Kept
    without `ttl_s`, by as long as the later job asks: hours, on E2B.
  - **A wake in Settings**, once the member stopped it. `resume` is asked no
    time then. E2B's plugin gives a job's sandbox its own `--ttl` again,
    counted from the wake, never a thread's day (one that runs already, no
    more than it has left; one made before the plugin kept its `--ttl`, a
    day). boat.dev's moves nothing when no time is asked.

  So never wait out a link that leaked from a kept sandbox. Which remedy
  works depends on whether the time to live its job kept it for (`ttl_s`)
  is up:
  - **Before it is up, or kept without one:** revoke the link where it is
    `revocable`. `sandbox_destroy` works too, but not while a job is queued,
    running or stopping in the sandbox, nor for another thread while the one
    that keeps it works.
  - **Once it is up:** destroy the sandbox. `sandbox_preview_revoke` is
    refused from then on, even while the sandbox still runs, and nothing
    above holds `sandbox_destroy` back.

  A thread revokes the links of its own sandbox and of one its job kept; its
  project's Hive those of a thread of the project too (`thread`), so one a
  worker leaked is ended without waiting for the sandbox to sleep; the
  member any. Never a contact's conversation, nor a thread that only reads.
  pill never asks to revoke the port of its own `pill-node sandbox-server`:
  the thread runs over it.

`pill-hub plugin test` runs neither `endpoint` nor `endpoint-revoke` (it
makes no sandbox), so a plugin of v1.1 to v1.3 passes as it did.

Of the integrated providers, Blaxel revokes: its plugin deletes pill's
tokens of the port's preview and then the preview, and waits until Blaxel
answers `404` for it; a link lasts 30 days (`ttl`), or until the next
`endpoint` on its port. E2B's traffic token is the whole sandbox's, so one
port's links cannot be revoked: a job's sandbox's say its time to live
(`ttl`), and a thread's `until_stopped` alone, since every reconnect
extends it. The others say neither yet, and
their links end as the sandbox is stopped or destroyed.

## v1.5: renewal of a sandbox in use

A provider may stop a sandbox at a time of its own (a day after it was
made or last woken, or once idle by its own count) while a terminal is
open in it or a turn runs. One whose time can be moved says so in
`capabilities.renew`; no command is new. `api` stays `1`, a v1.4 hub
ignores the key, and a v1.5 hub never renews at a plugin that leaves it
out.

```jsonc
{
  "capabilities": { "endpoint": true, "resume": true, "renew": true }
}
```

- **What it promises.** A `resume` of a sandbox that runs already answers
  `running` and moves the time its provider would stop it at on, counted
  from now and never earlier, as far as a thread's sandbox is given when
  it is made (or the plan's most). Nothing in the sandbox is touched. Moving
  it is best-effort, as the keep-alive is: a refusal never fails `resume`.
  Say it on stderr, in a line with no secret: pill logs it.
- **When pill asks.** About every 20 minutes, for each thread's sandbox
  that runs, is connected and is in use: used lately, or with a turn, a
  job, a transfer, or a terminal that runs a program or that someone
  watched within the last 24 hours. Never for an idle one, which pill
  stops itself, nor for one that only a forgotten terminal or a turn
  waiting for a usage limit keeps awake: its provider's own time ends that
  one. The call is given 12 seconds (`PILL_SANDBOX_TIMEOUT_S`) and no
  `PILL_SANDBOX_TTL_S`.
- **Do not say it** where no call moves the time (a most a sandbox may
  run), nor where the provider stops none in use.

Of the integrated providers, boat.dev renews (`PATCH /sandboxes/{id}`
`{"ttlSeconds": 86400, "extendOnly": true}`; `7200` on its trial), and so
does Daytona (v0 `POST /sandbox/{id}/last-activity`, v2
`POST /sandboxes/{id}/reset-idle-timer`: what runs inside is no activity to
its idle stop). E2B does not: the most a sandbox may run without a pause is
its plan's (24 hours on Pro, 1 hour on Hobby), it is made with that, and
`connect` never moves it past that; it is paused then with its memory. An
Enterprise plan's most is agreed with E2B and may be longer: pill does not
read it, and does not renew there either. Modal's day is its most too.

## v1.6: Windows, Android and screens

A provider with Windows or Android sandboxes says so in
`describe.resources`, and one whose sandboxes have a screen pill may show
and drive says so in `describe.capabilities`. Everything is optional and
left out when none, so a v1.5 hub reads a v1.6 plugin as it did, and a
v1.6 hub asks a v1.5 plugin for none of it. `api` stays `1`.

```jsonc
{
  "create": ["project", "ttl", "size", "vcpu", "ram_gb", "os"],
  "capabilities": { "endpoint": true, "resume": true, "screen": true, "screen_stream": true, "screen_vnc": true },
  "resources": {
    "sizes": [/* its Linux sizes, as v1.2 */],
    "windows": {
      "sizes": [{ "name": "default", "vcpu": 4, "ram_gb": 8 }, { "name": "large", "vcpu": 8, "ram_gb": 16 }],
      "default_vcpu": 4, "default_ram_gb": 8, "license_surcharge": true
    },
    "android": { "default_vcpu": 4, "default_ram_gb": 8, "template": "android" }
  }
}
```

### Windows and Android

- **`create --os windows`** makes a Windows sandbox in one of
  `windows.sizes`: `--size` names one, `--vcpu` and `--ram-gb` are one's
  own numbers, and anything between or outside them is `invalid_input`.
  `license_surcharge` says a Windows licence is billed on top. Its `exec`
  runs POSIX lines like any other's (Git Bash, at instabox.sh), with the
  work folder under its user's home.
- **`create --os android`** makes a Linux sandbox that runs Android, in the
  provider's Linux sizes from `android.default_vcpu` and `default_ram_gb`
  up. It is `running` once the phone has booted; one that has not in the
  time `create` has is `starting`.
- Neither takes `--gpu`, nor an `--image` other than its own.
- **Who may ask.** As for macOS, heavy jobs alone, by `os`. Windows needs
  the member's Allow Windows for the provider (`allow_windows`): off by
  default, the member's alone to set, turned off by the hub when the plugin
  stops saying `windows`; a Windows job is held to the Max job size.
  Android needs no switch: it is a Linux sandbox, billed as one, and held
  to the same Max job size. A plugin that says `macos`, `windows` or
  `android` and nothing of Linux is never sent a Linux job. Until the hub
  offers the feature `sandbox_screens`, it refuses a job on either.

### Screens

| Command | With | Answers |
| --- | --- | --- |
| `screen-start -- <id> [--os <os>] [--width <px>] [--height <px>]` | `screen` | `{ "running": true, "kind", "os", "controller", "agent_pausable", "width"?, "height"? }` |
| `screen-action -- <id> [--os <os>]`, the action on stdin | `screen` | `{ "ok", "text"?, "image_base64"?, "image_mime"?, "width"?, "height"?, "controller"?, "human_in_control"?, "structured"? }` |
| `screen-takeover -- <id> --mode <human\|agent>` | `screen` | `{ "controller", "agent_pausable" }` |
| `screen-stop -- <id>` | `screen` | `{ "stopped": true }` |
| `screen-stream -- <id> [--view-only] [--ttl <seconds>]` | `screen_stream` | `{ "url", "expires_at"?, "view_only" }` |
| `screen-stream-revoke -- <id>` | `screen_stream` | `{ "revoked": true }` |
| `screen-vnc -- <id>` | `screen_vnc` | `{ "ws_url", "credential_header"?, "credential_prefix"?, "headers"?, "subprotocols"? }` |

Options may come before `--` or after the id. With no `--os` the plugin
reads what the sandbox runs itself.

- **`screen-start`** makes sure the screen is there and runs, installing a
  desktop where the sandbox has none. `kind` is `x11`, `wayland`, `vm` (the
  machine's own screen) or `android`; `controller` is who drives it,
  `agent` or `human`; `agent_pausable` whether a person taking over holds
  the agent back. `width` and `height` are the screen's as it is shown, left
  out where they are not known; one that runs already keeps its size. A
  size asked is held to what the provider takes. A screen that cannot be
  made is `screen_failed`.
- **`screen-action`** does one thing, one JSON object on stdin:

  ```jsonc
  { "action": "click", "x": 640, "y": 400 }
  ```

  | `action` | Takes |
  | --- | --- |
  | `screenshot`, `list_windows` | |
  | `accessibility_tree` | `app`?, or `arguments`: `{ "pid", "window_id" }`? (else the front window) |
  | `click`, `double_click`, `right_click` | `x`, `y`, `button`? (`left`, `right`, `middle`) |
  | `move` | `x`, `y` |
  | `drag`, `swipe` | `x`, `y`, `x2`, `y2`, `duration_ms`? |
  | `scroll` | `direction` (`up`, `down`, `left`, `right`), `amount`? (notches, 3), `x`?, `y`? |
  | `type` | `text` |
  | `key` | `key`: `enter`, `a`, `f5`, `ctrl+l`; on Android `back`, `home`, `recents` or a `KEYCODE_` name |
  | `open_url` | `url`: `http://` or `https://` alone |
  | `launch_app` | `app`: its name, or an Android package's |
  | `mcp_tool` | `tool`, `arguments`?: a tool of the sandbox's own computer-use server |

  A point is one of the last `screenshot`'s pixels, whose size that answer
  gives: on Android the phone's, not the desktop's it is shown on. `ok`
  false with exit 0 is an action that reached the sandbox and was not done,
  `text` saying why; an error is one that did not, or that nothing there can
  do (`unsupported`). A screen that does not run is `screen_not_running`. A
  plugin never does an action twice: one that was sent and whose end is not
  known (its output lost, out of time) is `action_uncertain`, and pill never
  asks for it again as it is; any other error of an action means it was not
  done. Where the plugin cannot tell who controls the screen, only looking
  goes on. A picture is a PNG, JPEG or WebP. What it reads on stdin is quoted for every shell it
  passes and never written to a log or an error.
- **`screen-takeover`** gives the screen to a person or back to the agent.
  While a person has it, an action that only looks goes on; any other
  answers `{ "ok": false, "human_in_control": true }` and is not done.
  Where `agent_pausable` is false nothing is held back and `controller`
  stays `agent`.
- **`screen-stream`** makes an address that shows the screen in a frame to
  whoever has it, and `screen-stream-revoke` ends every one made. An
  account or key that may make none answers `unsupported`, and pill shows
  the screen by VNC instead. The address is a credential: pill keeps it in
  memory alone.
- **`screen-vnc`** says where the screen's VNC (RFB in a WebSocket) is, for
  the hub to carry to the person watching. A plugin **never prints the
  credential it was given**, here as anywhere: pill drops an answer that
  holds it. `credential_header` names the header the hub sends the
  credential it keeps in, after `credential_prefix` where there is one
  (`"Bearer "`, its space included). `headers` are any others, and
  `subprotocols` what `Sec-WebSocket-Protocol` offers; both may be secrets
  of their own, for the hub alone.
- **`screen-stop`** ends every address made for the screen. The sandbox
  goes on; one with nothing to end, or already gone, is stopped too.

At instabox.sh a screen is its desktop (`POST /v1/machines/{id}/desktop`).
An action is one call of the sandbox's `instabox-computer-use` MCP server
through a streamed `exec` (`Accept: text/event-stream`: an answer not
streamed is cut at 1 MiB, less than a screenshot), `xdotool` and `scrot` on
a Linux sandbox without it, and `adb` on Android. A takeover is held by the
API key and ends 30 seconds after its last call, so a person's is renewed
by any call the hub makes of the screen, and given back with
`--mode agent`. A workspace's key makes no addresses (`unsupported`).
Omarchy's Wayland desktop is watched and used by VNC and takes no actions.

### Integrated providers

Daytona answers at two APIs: v0 (`https://app.daytona.io/api`, Linux)
and v2 (`https://api.daytona.com`, Linux and Apple Silicon Macs). Its
plugin reads which from the credential's `api_version` (`v0`/`v2`, or
`PILL_SANDBOX_DAYTONA_API_VERSION`), else its `url`'s host
(`api.daytona.com` or `api.<region>.daytona.com` is v2), else its key (a
v2 project key is `dtn_` and at most 48 characters). A v0 key refuses
`--os macos` (`unsupported`, naming the v2 key to make). On v2 `list`
and `count` read `GET /sandboxes/search` across the regions' own APIs
(`GET /regions`), each sandbox once.

pill.dev ships nine, each set up in Settings, Places, Add cloud sandboxes
from the fields it asks for. A key given alone is kept as it is; with more
fields, as one JSON object of them.

| Provider | Plugin | Fields | Threads | Wakes | GPUs | macOS |
| --- | --- | --- | --- | --- | --- | --- |
| boat.dev | `pill-sandbox-boat` | `api_key` | yes | yes | — | — |
| instabox.sh | `pill-sandbox-instabox` | `api_key` | yes | yes | T4, RTX4090, L4, RTX5090, A100, PRO6000, H100 | 12c/24G · 24h min lease · Xcode CLT |
| daytona.io | `pill-sandbox-daytona` | `api_key`, `url`?, `target`?, `api_version`? | yes | yes | — | 24h min lease · Xcode + iOS Simulator (v2 keys) |
| e2b.dev | `pill-sandbox-e2b` | `api_key`, `domain`? | yes | yes | — | — |
| boxd.sh | `pill-sandbox-boxd` | `api_key`, `url`? | — | yes | — | — |
| sprites.dev | `pill-sandbox-sprites` | `api_key` | yes | yes | — | — |
| modal.com | `pill-sandbox-modal` | `token_id`, `token_secret` | yes (`0.0.0.0`) | — | T4 … B300 | — |
| blaxel.ai | `pill-sandbox-blaxel` | `api_key`, `workspace`, `region`? | yes (`0.0.0.0`) | yes | — | — |
| morph.so | `pill-sandbox-morph` | `api_key` | — | yes | — | — |

## v1.7: a daemon, archives and inline endpoints

Three additions that spare time as a sandbox is made: a plugin that stays
running, an archive unpacked in one call, and a sandbox's address given as it
is made. Each is optional and declared on its own. `api` stays `1`: a v1.6
hub ignores what it does not know, and a v1.7 hub asks a plugin that declares
none of it exactly what a v1.6 hub does.

```jsonc
{
  "create": ["project", "ttl", "from", "endpoint_port"],
  "capabilities": { "endpoint": true, "resume": true, "daemon": true, "upload_tar": true }
}
```

`capabilities.daemon` and `capabilities.upload_tar` are true or false, and
left out when false. Name `endpoint_port` in `create` only with
`capabilities.endpoint`: a `describe` that names it without is refused. The
types are in `pill-sandbox-sdk`'s `protocol`.

### `create --endpoint-port <p>`

Asks `create` for the private address of port `<p>` too, as
`endpoint -- <id> --port <p>` would give it, in its answer's `endpoint`
(see [Creating a thread's sandbox](#creating-a-threads-sandbox)).

**A sandbox made is always answered.** Once it has an id, `create` succeeds
with `id` and `state`, whatever became of the address:

- it runs, but the address could not be opened: leave `endpoint` out, and say
  why in `endpoint_error` if you can:
  `{"id": "...", "state": "running", "endpoint_error": {"code": "...", "message": "..."}}`;
- it still starts as the call's time runs out: `"state": "starting"`, with no
  `endpoint`;
- it failed, and could not be deleted: `"state": "starting"` too, with why on
  stderr. Only one that is deleted may fail `create` (`create_failed`, or the
  provider's refusal). Keep the delete within the call's time too: pill
  learns nothing from an answer that comes after it. This holds for every
  `create`, with `--endpoint-port` or without. In Rust,
  `pill_sandbox_sdk::failed_create` answers either way.

pill keeps one that runs, and asks `endpoint` for the address later. One that
does not come to run it destroys: once `status` has said `stopped` for a few
looks in a row, else as the time it may take to start is up. Never fail
`create` for its address: nothing would know of the sandbox.

### `upload-tar`

| Capability | Command | Output |
| --- | --- | --- |
| `upload_tar` | `upload-tar -- <id> --dest <dir> [--compression none\|gzip\|zstd] [--file <path>] [--sha256 <hex>]` | `{"bytes_uploaded": 0, "extract_ms": 0}` |

Unpacks a tar archive under `<dir>` in the sandbox.

- **The archive** is the file `--file` names on the hub's machine, else what
  comes on stdin, raw. Open the file to read only: it is pill's, and pill
  removes it. `--compression` is `none` when left out.
- **`--dest`** is a full path in the sandbox (`/workspace`,
  `/root/.pill/bin`): never relative, never with `~` or `..`
  (`invalid_input`). Make it, with every folder above it, if it is not there.
- **Nothing lands outside `<dir>`.** An archive that holds any of these
  fails whole with `unsafe_archive`, and nothing of it is unpacked:

  - an entry named from `/`, or with `..` in its name;
  - a symbolic link to a full path, or whose target leaves `<dir>`;
  - a hard link to a full path, or to anything outside `<dir>`;
  - an entry that would be written through a link to outside `<dir>`;
  - a device or a FIFO.

  A symbolic link with a relative target that stays inside `<dir>` is allowed,
  and made as it is (`node_modules/.bin/tsc -> ../typescript/bin/tsc`). Look
  through the whole archive before you write any of it, or unpack it aside
  first; never leave an entry out and answer as if it were unpacked whole. Use
  this exact code: on it pill sends a job's folder in pieces, as in v1, while
  another code fails the job.
- Files belong to the user `exec` runs as, and keep their modes. A file that is there
  already is replaced; nothing else in `<dir>` is touched.
- The call gets `PILL_SANDBOX_TIMEOUT_S`, more for a larger archive, and
  answers 3 seconds before that time runs out.
- With `--sha256`, the archive's SHA-256 as it is sent (compressed) is
  checked before the call succeeds.
- `bytes_uploaded` is the archive's size as it was read (compressed): pill
  holds it to the archive's own. `extract_ms` (optional) is how long the unpack
  took in the sandbox. Other keys, such as your own times, are ignored.

pill sends a job's folder so, into the folder `exec` runs in, before the
job's command starts. A failure that may pass (`network`, `timeout`,
`rate_limited`, ...) is asked again, three times in all: unpacking the same
archive again must be harmless.

pill sends what a thread's sandbox needs so too, each as an archive of one
regular file, in a new folder of its own under `$PILL_SANDBOX_HOME` (else
`~/.pill`) there: `pill-node`, gzipped (`<home>/bin/.pill-node.tar.<send>`), and
each repository's clone, or what changed in it where that is more than 2 MiB,
not compressed (`<home>/seed/<name>`). A script run by `exec` right after checks
the file, uses it and removes the folder, so the file must be whole, and the
folder and the file `exec`'s user's to remove, once the call succeeds. Each is
sent so once. Whatever else fails it (any other code, no answer in time, or
`bytes_uploaded` that is not the archive's size), pill sends the same in pieces
over `exec`, as in v1. `not_found`, `unauthorized`, `forbidden` and
`no_credential`, and an answer that holds the provider's secret, end it there:
`exec` would fail as well. Give those for nothing else.

An `upload-tar` that spends all the time it was given is taken to hang, where
that was at least 30 s and one more for each MiB of its archive. pill then asks
no `upload-tar` of that provider for 5 minutes, and sends the same over `exec`,
as in v1. That is twice as long each time in a row, an hour at most, and ends
once an archive is unpacked there or the plugin's program changes.

### `daemon`

`pill-sandbox-<name> daemon` stays running and takes commands on its stdin.
pill starts one for each provider, with the environment and secret any
command is given, and starts another when the secret or the program changes.
`describe` is still run as a command, given no secret. **Every command must go
on working when run by itself:** pill runs them so whenever the daemon does not
start, and a hub before v1.7 always does.

**Lines.** Each side writes one JSON object per line, in UTF-8, ended by
`\n`. A line is 16 MiB (16,777,216 bytes) at most without its `\n`,
either way. pill runs what would be longer as a command, and ends a daemon that
writes a longer one. Nothing else goes to stdout. Notes go to stderr, with no
secret in them: pill logs them, a few a minute. A note names no request, so
name the sandbox it is about. pill adds the sandboxes the daemon is asked to
`resume` just then, or was up to 2 seconds before: write a renewal's warning
(v1.5) before its answer.

**Start.** Once it can take requests, and within 5 seconds, the daemon writes

```json
{"ready": true, "api": 1, "protocol": "1.7"}
```

`protocol` is `"1.7"`, or a later `"1.x"`: a daemon that leaves it out is not
used.

A daemon that cannot start (a bad key, a missing variable) exits non-zero before
that, at once. pill then runs its commands one by one, and tries a daemon again later,
less often each time.

**Requests.**

```json
{"id": 42, "method": "status", "params": {"sandbox_id": "sb-1"}, "timeout_ms": 30000}
{"id": 42, "ok": true, "result": {"id": "sb-1", "state": "running"}}
{"id": 43, "ok": false, "error": {"code": "not_found", "message": "no such sandbox"}}
```

- `id` is an unsigned 64-bit integer, each request's larger than that of the
  one before it. Take many at once, and answer each as it is done, in any
  order.
- **Every `id` is answered exactly once**, whatever becomes of it.
- `timeout_ms` is the time the request has, in place of
  `PILL_SANDBOX_TIMEOUT_S`: answer 3 seconds before it runs out, as a command
  does.
- `result` is what the command prints, and `error` its `error`, with the same
  codes. What a command exits with is not said.

| `method` | `params` (optional ones with `?`) |
| --- | --- |
| `ping` | none; the `result` is `{}`. Answer it at once, however busy the daemon is: see **Whether it still answers** |
| `create` | the options of `create` by their names there: `image`, `thread`, `project`?, `ttl`?, `from`?, `inbound`?, `isolated`?, `size`?, `vcpu`?, `ram_gb`?, `gpu`?, `os`?, `job`?, `ephemeral`?, `endpoint_port`?. `ttl`, `vcpu`, `ram_gb` and `endpoint_port` are numbers, `isolated` and `ephemeral` are `true` |
| `status`, `stop`, `kill`, `destroy` | `sandbox_id` |
| `resume` | `sandbox_id`, `ttl_s`? (in place of `PILL_SANDBOX_TTL_S`) |
| `exec` | `sandbox_id`, `command` (a list: the program and its arguments), `stdin_b64`? |
| `endpoint`, `endpoint_revoke` | `sandbox_id`, `port`, `public`? |
| `upload_tar` | `sandbox_id`, `dest`, `compression`, `source_path`, `sha256`? |
| `sync` | `sandbox_id`, `to` |
| `count` | none |
| `list`, `warm_list` | `cursor`? |
| `warm_save` | `name`, `sandbox_id` |
| `warm_delete` | `name` or `id` |

A method for a command you do not declare fails with `unsupported`, and one
you do not know with `unknown_command`. Ignore a parameter you do not know.

- **`exec`** answers once the command ended:
  `{"exit_code": 0, "stdout_b64": "...", "stderr_b64": "..."}`, in standard
  base64, 4 MiB of each stream at most before it is encoded. A command that ran is
  `"ok": true` whatever it exited with. `"ok": false` says it could not be run.
- **`upload_tar`**'s `source_path` is a file on the hub's machine, there until
  the request is answered. Open it to read only; pill removes it.
- `"stream": true` in `exec`'s `params`, and frames
  `{"id": 42, "stream": "stdout" | "stderr", "data_b64": "..."}` before its
  answer, are kept for a later version: pill asks for none, and passes over any.

**Cancelling.** pill lets go of a request with a line that has no `id` of its
own, and so no answer:

```json
{"method": "cancel", "params": {"id": 42}}
```

The request cancelled is still answered, once and soon: with the error code
`cancelled`, or with its result if it was done by then. A `cancel` of one
answered already, or never asked, does nothing. One pill lets go of before it
was written is never sent, and its `id` is left out.

pill cancels a request whose time ran out, or that nobody waits for any more.
**A `create` whose sandbox has its id** is then answered with it, never
`cancelled`, however late:
`{"id": 42, "ok": true, "result": {"id": "sb-1", "state": "starting"}}`. pill
destroys that sandbox (`destroy`, run as a command) and never uses it: it may
not have every option asked for yet. Only a `create` answered in its time,
before any `cancel`, is kept, `starting` or `running`.

**Whether it still answers.** A daemon that leaves a cancelled request
unanswered for 3 seconds is sent a `ping`, and has 10 seconds to answer it. **It
must be answered while the daemon is busy**, with requests under way or a large
upload: read stdin and answer `ping` apart from the work. One that does not is
ended, and every request under way with it. So is one that reads nothing at all
from its stdin for 10 seconds while a request waits to be read.

**Ending.** Exit when stdin ends. A daemon that closes its stdin or its stdout,
or exits while a process it started holds its stdout open, has ended for pill:
what is left of its process group is killed. pill kills the daemon's whole
process group as it lets it go too: when the hub stops, the secret or program
changes, the secret is deleted, the provider is removed, or nothing was asked
of it for 10 minutes. When
a daemon ends with requests unanswered, pill runs by themselves those that are
the same done twice (reads, `endpoint`, `resume`, `stop`, `kill`, `destroy`,
`upload_tar`), and those it never got; it fails the others.

**Secrets.** As for a command: pill redacts any it finds in an answer, in
whatever way JSON or `exec`'s base64 writes it, and drops an answer that holds
one.

## Conformance: `pill-hub plugin test`

`pill-hub plugin test ./pill-sandbox-<name>` must pass before the plugin is
added. It checks that:

1. `describe` answers within 2 seconds with `api: 1` and only known fields,
   given no secret, as the hub runs it.
2. Every declared read field works: `count`, then `list` (followed through
   its pages) and `warm list`, each in the shape above.
3. Every undeclared optional command exits 3 with `unsupported`.
4. Errors are JSON on stdout, never a bare stack trace.
5. No secret value appears in stdout or stderr, including from `describe`,
   even though it is given none.
6. `name`, as `describe` gives it, is one a provider may have: plain text on
   one line, with at least one character that shows.
7. A plugin that declares `capabilities.daemon` (v1.7) starts one that says
   it is ready within 5 seconds, with its `protocol`, and answers `ping`.

It gives the plugin its secret as the hub does: `PILL_SANDBOX_CREDENTIAL`
from the shell when set, else made from the variables the plugin declares
(one: its value; several, such as Modal's or Blaxel's: one JSON object of
them), with each declared variable the shell sets passed too.

`--live` also runs `create`, `status`, `exec`, `sync` and `destroy` through a
full lifecycle against the real account, and checks that `exec` passes stdin,
stdout, stderr and the exit code through unchanged and that `destroy` is
idempotent. It runs only once every check above passes, and asks before it
starts anything that costs money: `--yes` answers for a script
(`plugin test <program> --live --yes`). Declined at the prompt, or with no
terminal to ask at and no `--yes`, the lifecycle is not run: it prints
`FAIL live: not run: ...`, ends with `conforms; live lifecycle not run`
(if every check above passed) and exits non-zero, since what was asked for
did not run.
