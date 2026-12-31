# Channel plugins (spec 2)

> **No webhooks.** Every new channel plugin reaches its provider itself:
> `inbound: "poll"` (it asks for what is new) or `inbound: "socket"` (it keeps
> an outbound WebSocket, SSE or long-poll stream open), with `backfill` to
> catch up after a gap. pill takes no inbound webhooks. `inbound: "webhook"`,
> the `webhook_secret` auth kind, `permissions.public_webhook`, the
> `webhook` call and `configure`'s `webhook_url` are legacy: they still work
> for plugins that already use them and are deprecated for new ones (see
> [Legacy: webhooks](#legacy-webhooks-deprecated)).

Spec 2 adds conversations (1:1 and groups), files by reference
(`fetch_media`), `send` with an idempotency key, `status`, `membership`
and `typing` notifications, `backfill`, and debounce defaults. Every
spec-1 shape still works: a spec-1 plugin loads and runs as before, and
the host speaks to each plugin in the highest version both speak.

A channel is how pill.dev reaches people outside it and how they reach it:
iMessage, Telegram, WhatsApp, email, a speaker in a room. Each is a
**plugin**: a package with a manifest and a program that speaks the channel
protocol. pill.dev ships five built in, iMessage through Sendblue
(`dev.pill.sendblue`), Linq (`dev.pill.linq`) or Photon
(`dev.pill.photon`), WhatsApp (`dev.pill.whatsapp`) and Telegram
(`dev.pill.telegram`), and runs custom plugins the same way. The three
iMessage plugins are each offered on their own, as "iMessage (Sendblue)",
"iMessage (Linq)" and "iMessage (Photon)"; a plugin installed by hand that
duplicates one of them is folded into it unless a channel runs on it. A built-in has
no private path; it uses exactly this contract.

The pieces in the repository:

| What | Where |
|---|---|
| The manifest's JSON Schema | `docs/plugins/pill-plugin.schema.json` |
| The host, the protocol types, the conformance test | `crates/plugin` |
| The built-in Sendblue plugin | `plugins/sendblue`, program `pill-sendblue` |
| The built-in Linq plugin | `plugins/linq`, program `pill-linq` |
| The built-in Photon plugin | `plugins/photon`, program `pill-photon` |
| The built-in WhatsApp plugin | `plugins/whatsapp`, program `pill-whatsapp` |
| The built-in Telegram plugin | `plugins/telegram`, program `pill-telegram` |
| A template to copy | `plugins/template-channel` |
| The conformance test | `pill plugin test <path>` |

### Related plugin guides

| Guide | For |
|---|---|
| [channel.md](channel.md) | Messaging channels (this page) |
| [integration.md](integration.md) | CLI, local MCP and remote MCP integrations |
| [place.md](place.md) | Places: sandbox providers and where work is kept |
| [pill-plugin.schema.json](pill-plugin.schema.json) | The JSON Schema every manifest is checked against |

A channel's `run` keeps the form on this page. Integrations, places and
sandbox providers name their program more strictly: a path in the package
(or a bare name, for integrations and places), never a shell, a launcher
(`env`, `npx`, `uvx`, ...) or a shell script. Integrations and places also
name only upper-case, non-hijacking environment variables. A sandbox
provider's secret names may be mixed case but never `LD_*` or `DYLD_*`.
See [integration.md](integration.md#runtime) and [place.md](place.md).

## The package

```
my-channel/
  pill-plugin.json     the manifest
  icon.svg             its icon, monochrome, drawn in currentColor, at most 8 KiB
  main.mjs             its program (any language)
  tests/webhook.json   webhook samples (legacy: only a plugin that takes webhooks)
```

## The manifest

`pill-plugin.json`, checked against the schema and by the host:

```json
{
  "spec": 2,
  "min_version": 1,
  "id": "dev.example.channel",
  "name": "Example channel",
  "version": "0.1.0",
  "kind": "channel",
  "publisher": "Your name",
  "icon": "icon.svg",
  "setup_url": "https://example.com/developers",
  "setup_note": "Create an API key on the provider's developer page and paste it below.",
  "run": {
    "command": "node",
    "args": [
      "main.mjs"
    ]
  },
  "capabilities": {
    "addresses": [
      {
        "kind": "username",
        "pattern": "@?[A-Za-z0-9_]{3,32}",
        "example": "@someone"
      },
      {
        "kind": "group_id",
        "pattern": "group:[A-Za-z0-9_-]{1,64}",
        "example": "group:team"
      }
    ],
    "conversations": [
      "direct",
      "group"
    ],
    "features": {
      "direct": [
        "typing",
        "reply_to"
      ],
      "group": [
        "reply_to"
      ]
    },
    "send": [
      "text",
      "typing",
      "image",
      "file"
    ],
    "receive": [
      "text",
      "image",
      "file"
    ],
    "emits": [
      "typing"
    ],
    "inbound": "socket",
    "backfill": true,
    "debounce": {
      "quiet_ms": 2000,
      "triggers": [
        "typing"
      ],
      "typing_stale_ms": 8000,
      "max_hold_ms": 90000,
      "fallback": {
        "when": [
          "group"
        ],
        "quiet_ms": 4000,
        "triggers": []
      },
      "skip_for": [
        "reaction"
      ]
    },
    "limits": {
      "per_minute": 30,
      "burst_per_second": 5,
      "text_length": 4096,
      "media_bytes": 26214400,
      "media_mimes": [
        "image/*",
        "application/pdf"
      ]
    }
  },
  "auth": [
    {
      "name": "token",
      "kind": "secret",
      "label": "API token"
    }
  ],
  "settings": [
    {
      "name": "base_url",
      "label": "The provider's address",
      "kind": "url",
      "default": "https://api.example.com"
    }
  ],
  "permissions": {
    "network": [
      "api.example.com"
    ]
  }
}
```

- **name**: plain text on one line: no control character, line or paragraph
  separator, or invisible format character, and at least one character that
  shows (joiners and variation selectors are fine inside a name, never the
  whole of it). A plugin whose own name breaks this is refused when it is
  attached, unless it is given another name there, held to the same rule.
- **id**: reverse-DNS, at most 128 bytes.
  **version**: `MAJOR.MINOR.PATCH`, then optionally a
  pre-release (`-rc.1`) and a build (`+build.5`), each of dotted parts of
  letters, digits and `-`, none of them empty; at most 128 characters in all.
  **kind**: `channel`.
  Integrations, places and sandbox providers share the same file and its
  shared fields, with their own fields beside them (see the
  [related guides](#related-plugin-guides)).
- **built_in**: only pill.dev's own. The host believes it only of the packages
  pill.dev ships; a package from anywhere else that says it is built in does
  not start.
- **run**: `./file` runs a file in the package (it may not point outside it); a
  bare name is looked up on the `PATH` (built-ins: beside the hub's program
  first).
- **capabilities** are declared, never guessed. The host refuses what a plugin
  did not declare before the plugin is asked:
  - `addresses`: the kinds it uses, any of `phone`, `email`, `username`,
    `handle`, `user_id`, `group_id`, `device` (a speaker or a room), each
    with a `pattern` a whole address matches and an `example` that does.
  - `audience`: `self_only` (only the member's own line: a speaker in his
    room, or a provider that can't message others), `contacts` (one-to-one
    with others), or `groups` (also groups; needs a `group_id` kind).
    Spec 2 may leave it out (`contacts`) and say `conversations` instead.
  - `conversations` (spec 2): `direct` and/or `group`. Group conversations
    need a `group_id` address kind: a send to a group goes to its key.
  - `features` (spec 2): what works in each kind of conversation,
    `{direct: [...], group: [...]}` from `typing`, `read_receipt`,
    `reaction`, `reply_to`, `buttons` (inline choice buttons on a message
    sent out), `edit` and `delete` (a message sent out changed or taken
    back, by the provider's id), `location_read` (the latest location a
    contact shares with the line, read on demand) and `location_request`
    (a request that a contact share it). A spec-1 manifest names none of
    the last five, and `buttons` and `edit` need `text` in `send`; the two
    location features need no `text` and are 1:1 only, never named under
    `group`. Typing and read receipts are often 1:1 only. The host refuses
    typing, read receipts, reactions, buttons, edits, deletes and location
    calls where they are not named, and drops `reply_to` where threading is
    not.
  - `emits` (spec 2): signals it sends the host: `typing`.
  - `debounce` (spec 2): its defaults, `{quiet_ms, triggers, typing_stale_ms,
    max_hold_ms, steer_quiet_ms?, fallback?: {when: [group, basic_transport],
    quiet_ms, triggers}, skip_for}`. See "Debounce" below.
  - `backfill` (spec 2): it answers `backfill`.
  - `send` and `receive`: from `text`, `voice_note`, `image`, `file`,
    `location`, `reaction`, `typing`, `read_receipt`, `speech` (spoken out
    loud), `call`, `card` (send only: an iMessage app card, below).
  - `voices`: it can list voices for `speech`; a voice can be set per contact
    or per agent.
  - `inbound`: `poll` or `socket`. Required when it receives. `webhook`
    is legacy and deprecated for new plugins.
  - `limits`: `per_minute`, `text_length` (characters), `media_bytes`,
    and from spec 2 `media_mimes` (`image/*` for any image; empty: any) and
    `burst_per_second` (a burst waits for its second rather than failing).
- **auth**: what it needs, as named fields of kind `secret`, `oauth` or
  `pairing` (a QR or a code shown to the member). `webhook_secret` (with
  `verify`, see [Legacy: webhooks](#legacy-webhooks-deprecated)) is
  deprecated for new plugins. Values are always secret references in the record; the
  values themselves reach the plugin only in `configure`.
- **settings**: what is not secret, with `kind` `text`, `url` or an address
  kind, and an optional `default`.
- **permissions**: `network` (the hosts it may reach: `api.example.com`, or
  `*.example.com` for names under it; on ports 443 and 80, or the one it
  names, `matrix.example.com:8448`; a service on the hub's own machine only
  as `127.0.0.1` or `localhost`, on any port or the one named), `files`
  (whole paths, or `~/...`, it may read outside its own folder), and
  the legacy `public_webhook` (it needs the hub's public webhook address;
  deprecated, left out by new plugins). The member
  approves these at install, as an ask; an update that asks for more is asked
  about again.

### Setup link: `setup_url` and `setup_note`

Every plugin says where a member signs up with its provider and finds the
keys it asks for: `setup_url`, an `https://` page, and `setup_note`, one line
shown beside the link ("Get your API Key ID and Secret Key from the
Sendblue dashboard."). Setup links out to it. A built-in plugin
must give `setup_url` (the host refuses its manifest without one); every
other plugin should. Anything but an `https://` address with a real host
is refused: no spaces or control characters, no user name (`user@`), a
numeric port if any, and a host that is `localhost` or a dotted name with
no empty labels. `channels.catalog` and `plugins.available` carry both,
and both drop a `setup_url` that fails that check.

### What a setup screen shows

All optional, all shown as data: `summary` (one line, at most 90
characters), `setup_steps` (`[{text, copy?, url?}]`, each `url` held to the
`setup_url` rules), `tips` (`[{title, text, copy?}]`), and on each auth
field and setting a `hint`, a `placeholder` and a `pattern` (a regular
expression a whole value matches; it must compile). A setting may list
`options` (`[{value, label}]`, values unique; a string `default` is one of
them). `capabilities.line_setting` names the setting that picks the line it
sends from (`from_number`), where its `health` lists the account's lines.
`pairing` says how the member claims the channel: `{mode, hint?}`, `mode`
one of `link_or_code`, `code`, `qr` (each needs the `pairing` feature),
`first_message` or `none`. `channels.catalog` carries all of it, with the
package's icon inline (`icon_svg`, at most 8 KiB) and the channels still
being set up (`setting_up_channels`).

## The protocol

JSON-RPC 2.0, **one message per line** (UTF-8 JSON, ending in `\n`) on the
plugin's standard input (from pill.dev) and standard output (from the
plugin). Standard error is its log; the host keeps its last lines. One
process runs per configured channel.

### Calls from pill.dev

| Method | Params | Result |
|---|---|---|
| `configure` | `{channel, settings, secrets, own_address?, webhook_url? (legacy), data_dir, protocol?, check_only?}` | `{}` |
| `health` (required) | `{}` | `{state: ok \| degraded \| failing \| needs_setup, reason?, tier?, account_label?, own_address?, lines?, error_kind?, invalid?, detail?, retry_after_ms?, chat_url?}` |
| `send` | `{to: {kind, address}, parts: [part], voice?, buttons?}` | `{id}` |
| `list_voices` | `{}` | `{voices: [{id, name, language?}]}` |
| `resolve` | `{address: {kind, address}}` | `{reachable, reason?}` |
| `pair_start` | `{}` | `{show: {kind: qr \| code \| link, value, code?, to?}}` |
| `pair_finish` | `{}` | `{paired, member_address?, own_address?, label?, voided?, reason?, chat_url?}` |
| `pair_cancel` (optional) | `{}` | `{}` |
| `webhook` (legacy) | `{headers: [[name, value]], body}` (body in base64) | `{status?, body?}` |
| `stop` | `{}` | `{}`, then exit |
| `fetch_media` (spec 2) | `{media_ref, dest, max_bytes}` | `{size, mime?}` |
| `backfill` (spec 2) | `{since}` | `{received: [received]}` |
| `edit` (spec 2, `edit`) | `{to, conversation?, id, text, buttons?}` | `{}` |
| `delete` (spec 2, `delete`) | `{to, conversation?, id}` | `{}` |
| `location` (spec 2, `location_read`) | `{to, conversation?}` | `{state: not_shared \| shared_no_fix_yet \| shared_with_fix, location?: {latitude, longitude, accuracy?, at?}}` |
| `request_location` (spec 2, `location_request`) | `{to, conversation?}` | `{requested?, id?}` |
| `set_profile_photo` (spec 2, `profile_photo`) | `{path?, media_type?, sha256?, assistant_name?}` | `{applied, skipped_reason?}` |

`location` and `request_location` are 1:1 only: the host refuses a
`group_id` target or a group `conversation` before the plugin is asked, and
a plugin refuses one asked straight (`refused`). `location` answers the
latest fix the contact shares: `location` only with `shared_with_fix`, and
the host turns a fix at `0,0` (the placeholder shown before one comes),
out of range or not finite into `shared_no_fix_yet` with no `location`;
an `accuracy` (meters) not finite or below 0 is dropped, and `at` is the
fix's time in epoch milliseconds. `request_location` is paced as a send
is; `requested` left out means taken, `false` is a refusal, and an answer
the host cannot read is a provider error. Neither waits for a webhook: a
plugin asks its provider outbound.

`set_profile_photo` sets the picture the line or bot shows its contacts
from the assistant's picture (Settings: the assistant's picture), where the
manifest declares `capabilities.profile_photo`. The host stages the picture
in the channel's own `tmp` (owner-only) and names it by `path`, with its
`media_type` and `sha256` (`sha256:<hex>`); no `path` clears the picture.
`assistant_name` is the assistant's one name, for a provider that needs one
beside a picture. Done, it answers `{applied: true}`: `applied` is
required, and an answer of `{}` reads as not applied (a skip with no
reason). A plugin that cannot (a shared line, a plan without it, a kind of
picture it does not take, its rate limit) answers
`{applied: false, skipped_reason}`: a skip, never an error, and never counted
against the channel's health. The host asks it only when the picture
changes (and once a channel never given one has one, or its account
changes: another bot's token or another line): a channel Pill never gave a
picture is never cleared, and one that failed is not asked again until the
picture changes or the channel (or the hub) is started again. It waits
90 s. A JPEG is taken by every built-in channel that sets one; Telegram
takes nothing else.

Spec 2's `send` also takes `conversation: {kind, key}`, `reply_to` (the
provider's id of the message it answers) and `idempotency_key`, and answers
`{id, state: accepted | uncertain}`. **The same key is the same message**:
a plugin whose provider has no idempotency keeps a journal and, before it
sends a key again after an uncertain attempt (a timeout, a dropped line),
looks at what it sent since the first attempt and answers with that one if
it landed. `uncertain` says it may still land; the host never sends it
again by itself. A `send` answer may also carry `timing`, the plugin's
own account of where the send's time went in whole milliseconds (Sendblue:
`lock_wait_ms`, `reconcile_ms`, `upload_ms`, `http_ms`, `total_ms`); the
host sums them by phase into the one log line it writes per reply. A
reply of several messages is keyed `<key>:<n>`, its files `<key>:f<n>`.
Typing between them is shown during the pause before each, never before
it, and waited for at most 1.5 s: a slow or failing typing call never
holds the reply, and one that fails is not tried again in that reply.
Sends to one conversation go in order; sends to others go beside them.
Files go as parts with a `path` (a file the host put
where the plugin can read it) or `data`; the plugin uploads them (Sendblue:
`/api/upload-file`, then `media_url`). No public address is needed.

Where the conversation has `buttons`, a spec-2 `send` may carry `buttons:
[{id, label}]`: at most 16, on a message (never on typing, a read receipt
or a reaction). Each `id` is 1 to 64 bytes and each `label` 1 to 64
characters, both on one line; the host trims them before they are sent.
No `id` twice, and no `label` twice, case aside. **A tap comes back as a
`received` message whose text is the tapped button's `label`**, the words
the member saw, with `reply_to` the message it was on where the provider
says. The `id` is the plugin's own key for the button with its provider
(Telegram's `callback_data`) and never reaches the thread: the plugin
looks up the label it belongs to (on the message the tap came from, or in
its own record of what it sent) and drops a tap whose `id` it never sent.

`edit` gives a message sent out new `text` (within `text_length`) and its
`buttons`: an `edit` without `buttons` removes the ones it had. `delete`
takes the message back. Both name the message by the `id` its `send`
answered, are checked against the conversation's features and the
channel's audience as a send is, and count toward `per_minute` and
`burst_per_second` as sends do. A group's address always goes to a group
conversation: `{to: group_id, conversation: {kind: direct}}` is refused.

`pair_start`'s `show` may carry a `code` beside a link or a QR: a command
the member can copy when the link will not open (`/start <token>`), and
`to`, where the member sends it (a phone number, an `@username` or an
email address; anything else is dropped). A link or code used in a group
chat is void: `pair_finish` answers `{paired: false, voided: true, reason}`
at once. The iMessage plugins pair by a phrase the member texts to the
line (`pill_plugin::pairing`): `pill-<word>-<word>-<four consonants>`,
never a digit (no provider takes it for a one-time code), claimed only in
a 1:1, swallowed (never passed on) and never answered.

`configure` with `check_only` is `channel.check`: the hub tries what was
pasted before keeping it, in a throwaway `data_dir`, with no webhook
address, within one 15 s deadline for `configure` and `health` together.
Only a plugin that declares `capabilities.check_only` is ever started for a
check; any other is answered `plugin_failed` without being started. A
running one-reader channel (WhatsApp) checked again on its own keys and
settings is answered from the health it last said, without asking it (a
changed `base_url` is probed). A claim swallowed by an iMessage plugin is
kept with its cursor for as long as a pairing holds, and the hub drops a
used claim said again 1:1, so a claim read again after a restart is never a
message. The plugin validates its settings and secrets and answers `health`
with a real call to the provider, and starts no poller or stream, writes no
state and sends nothing. A trouble's `error_kind` is one of
`missing_fields`, `auth_failed`, `invalid_settings`, `conflict_in_use`,
`rate_limited`, `unreachable`, `provider_error`, `plugin_failed`; `invalid`
names the fields it is about; a `configure` it refuses may name them in
`error.data.invalid`. `lines` are `{address, kind, label?, shared, status?}`
with `status` one of `active`, `pending`, `suspended`, `unknown`.
`pair_finish` answers `{paired}`, and may add what pairing found out:
`member_address` (the member's own address on the channel, such as a
Telegram user id; never a group's), `own_address` (the bot's) and a
`label`. A paired answer's `member_address` must be one of the plugin's
kinds and forms, or the answer is refused; an `own_address` that is not
one is dropped. An answer that is not paired keeps none of them.
`pair_finish` waits for a claim on whichever link is current — a new
`pair_start` during the wait replaces the pending link without ending the
wait — and answers within the host's 300 s limit (built-in plugins use
290 s); it answers `{paired: false}` immediately only when no link is
pending, which the hub reads as the link being over. `pair_cancel` (the
member's Cancel or Skip) voids the pending link: it claims nothing from
then on, a claim not yet taken is dropped, and a waiting `pair_finish`
answers `{paired: false}` at once. With no link pending it does nothing. A
plugin that answers it `-32601` has its link run out by itself, and a
`pair_finish` already waiting stays parked until then: a claim it answers
goes to the channel's newer wait if the member pressed Connect again and
it still waits (both waited on the one link), else the hub drops it and
logs why. The `code` and
`label` are shown as data: control characters are stripped and
each is cut at 200 characters. A `self_only` channel writes only to the
member's address once it has one (learned while pairing, or set by the
hub), else to the channel's own line; with neither, its sends are refused
("has no member address yet: pair it or set its line").

`fetch_media` is how a file a plugin announced is fetched: **the plugin
downloads it, through its own proxy, into `dest`**, a file the host made,
and stops past `max_bytes`. The host checks what is in `dest` (a plain
file, never a link or another name of a file elsewhere, never more than
`max_bytes`) before it stores it by content. Likewise a part's `path`, and
`set_profile_photo`'s, is a copy the host made for the plugin to read: gone
once the call is answered. The hub
never fetches an address a plugin gives, so a plugin cannot point the hub
at anything, and `permissions.network` stays what bounds where files come
from. A held sender's file is never fetched at all until the owner reveals
it.

`backfill` asks for what came in since `since` (milliseconds since 1970):
the host asks at start, after a restart and every ten minutes, from the
channel's last message in less a minute; and when a webhook comes to a
channel with no webhook secret set (below). What it answers goes through the
same checks and repeat filter as `received`.

`configure` comes first and once. `secrets` holds the values by the
manifest's auth names: keep them in memory only and never write them
anywhere. `data_dir` is a folder of its own to write in (its `HOME`).
`own_address` is the channel's own line where it has one. `protocol` is
`{version, features?}`: the highest protocol version the host and the plugin
both speak, and the features both name. The manifest says the plugin's range
with `spec` (the newest it speaks) and, optionally, `min_version`,
`max_version` and `features`. A plugin whose range the host's does not meet is
refused at install and at start, with both ranges named.

A **part** is `{kind, text?, url?, data?, mime?, name?, lat?, lon?,
accuracy?, at?, to?, emoji?}`: `text` for `text` and `speech`; `url` (or
`data` in base64) for files; `lat`/`lon` for `location`, with `accuracy`
(meters) and `at` (the fix's time, epoch milliseconds) where the provider
gives them; the host keeps a received location only when it is a real
place (in range, finite, never `0,0`) and drops a negative or non-finite
`accuracy`. `to` (the message it is about) and `emoji` for `reaction`;
`to` for `read_receipt`.

A `card` part carries `card: {url, id?, layout: {caption?, subcaption?,
trailing_caption?, trailing_subcaption?, summary?, image_url?}, live,
update_of?}`: a Pill card sent as a native app card (Photon's mini app,
Sendblue's `app_card`) that opens its `https://` `pill.link` page. It goes
in a send of its own, with a caption its bubble can show; the host refuses
it otherwise. The layout comes cleaned of times, dates and day words
(`pill_plugin::card_text`, which iMessage's data detectors would turn into
a plain text bubble), and the plugin cleans it again. `update_of` names the
provider's id `send` answered for a card sent before: the plugin changes
that card in place. Which app opens it is the line's own setting
(`card_app`, `card_app_name`, `card_extension_bundle_id`, `card_team_id`,
`card_app_store_id`), where its plugin's manifest declares it (the built-in
ones declare none yet); a line with none answers `card` as not supported, and
the hub sends the card's link in words instead.

### Notifications from the plugin

| Method | Params |
|---|---|
| `received` | `{from: {kind, address}, parts, at, id?, thread_hint?}`; spec 2 adds `conversation?, event?, reply_to?, reply_to_text?, transport?, from_name?, from_handle?` |
| `delivered` | `{id}` |
| `read` | `{id}` |
| `health_changed` | `{state, reason?, tier?}` |
| `status` (spec 2) | `{id, state: queued \| sent \| delivered \| read \| failed, error?, transport?}` |
| `membership` (spec 2) | `{conversation, participants, name?}` |
| `typing` (spec 2) | `{conversation?, from, on, at}` |

`at` is milliseconds since 1970. `id` is the provider's own, so a repeat is
known: the host passes each id on once. Parts of a kind it did not declare
under `receive` are dropped, and an address of a kind it does not use is not
passed on.

Spec 2's `received`:

```jsonc
{ "id": "<provider id>", "at": 0,
  "conversation": { "kind": "direct" | "group", "key": "<stable id>", "name": null,
                    "participants": [{ "kind": "user_id", "address": "7123456789" }] },
  "from": { "kind": "user_id", "address": "7123456789" },
  "event": "message" | "reaction" | "edit" | "unsend",
  "parts": [{ "kind": "text", "text": "…" },
            { "kind": "image", "media_ref": "<opaque>", "mime": "image/heic", "name": "IMG_1.HEIC",
              "size": null, "expires_at": 0 }],
  "reply_to": "<provider id of the message answered>",
  "reply_to_text": "<what that message said, where the provider quotes it>",
  "transport": "rich" | "basic",
  "from_name": "Sam Example (@sam_example)",
  "from_handle": "@sam_example" }
```

- A group needs a `key`; one without, or on a plugin that carries no
  groups, is not passed on. Never drop a group message in the plugin: the
  record holds an unknown group like any unknown sender, and a group is
  never trusted because the owner is in it.
- Only a `message` starts a turn. A reaction, an edit or an unsend passes on
  without parts if it has none, and is never held by the debounce.
- Files go by `media_ref` only: the host drops `url`, `path` and `data` from
  a spec-2 plugin's `received` parts.
- `transport: basic` is SMS or the like: no threading, no typing, and only
  pictures and video go out on it. Core never names a provider. Anyone can
  send an SMS in someone's name, so the record holds one from the owner's
  own address like an unknown sender's, unless he turned `owner_sms` on. It
  holds a contact's too until he lets one in, unless they only chat; in a
  group it is heard, marked as unverified, and never as the owner.
- A `transport` left out is taken as proven, so leave it out only on a line
  whose provider vouches for the sender (Telegram, WhatsApp). On any other,
  send it with every event, a reaction, an edit or an unsend too: `rich` only
  where the provider names a service that vouches for its sender, else
  `basic`, one it left out or one unknown to the plugin included. Go by the
  message's own service, never its chat's. A spec 1 plugin has no `transport`:
  the host drops what one says, so all it sends is taken as proven. Write a
  line whose provider does not vouch for the sender to spec 2.
- `reply_to` is the message actually answered (on Sendblue,
  `thread_originator`, not the message before it), and never a reaction.
- `reply_to_text` is optional and only beside `reply_to`: the part of that
  message the sender quoted, else that message's words, as the provider
  gives them (Telegram's `quote.text`, else `reply_to_message.text` or
  `caption`). Send it trimmed and bounded (a few hundred characters); the
  host keeps a 120-character preview, and the thread is told it before its
  own memory of that message. Leave it out where the provider says nothing
  of the message answered: the hub previews what it heard or sent itself.
- `typing.at` is the provider's time in the same clock as `received.at`, so
  a late one (at or before that sender's last message) is ignored.
- `from_name` is the name the sender shows: a hint, never proof of who
  they are.
- `from_handle` is the sender's public handle as the provider itself
  records it for `from` (Telegram's `from.username`), never read from a
  shown name or the message. It's one word: the host trims it and keeps it
  only at 64 characters or fewer, with no whitespace or control characters.
  Spec 1 drops it. Today the record matches it only as a Telegram-style
  `@username` (case and `@` aside), and only against a waiting
  pre-approval on the line. The contact it makes keeps `from`, so a known
  sender is matched by `from` alone, never by a handle.

### Plans: `tier`

A provider with plans (free, paid, enterprise…) allows different things on
each. Every plugin whose provider has plans reports the one the account is
on as `tier` in its `health` answer, detected from the provider's API, a
webhook or the member's settings, so Settings shows what the plan lacks
before the agent tries it. The shape is the same for every plugin, channel
or sandbox (`PluginTier` in `pill_proto::tier`):

```jsonc
{ "id": "free",                  // machine key: free, ai_agent, paid, blue_ocean, enterprise, unknown…
  "label": "Free (shared line)", // what a member reads
  "source": "api",               // how it was found: api | webhook | config | unknown
  "available": ["direct_dm", "verified_contacts", "webhooks"],
  "unavailable": [               // each feature the plan lacks, and why
    { "feature": "group_create", "label": "Create group chats", "reason": "Requires Sendblue Blue Ocean plan" } ] }
```

- Detect it best effort. A plan endpoint that is missing (404/405), slow or
  refusing never fails an otherwise `ok` check: say
  `{"id": "unknown", "label": "Plan pending detection", "source": "unknown"}`
  and refuse nothing for it.
- A plan name the plugin does not know is `unknown`, never guessed from
  other signs. A tier inferred from something weaker than a named plan
  (Sendblue's lines: dedicated lines look the same on every paid plan)
  lists in `unavailable` only what that sign proves the account lacks.
- The newest word on the plan wins: when a webhook reveals the plan (or a
  new one), it replaces what the API said, and the plugin sends
  `health_changed` with the new `tier` at once whenever the tier changes;
  a plan probe already in flight never overwrites it. The host passes it on
  to the record, which keeps the last tier said (a later answer without one
  keeps it; a `signed_out` answer without one clears it, as a new key
  clears what a plugin knew of the old account).
- Plan probes are bounded: Sendblue asks its lines and limits endpoints at
  once, 5 seconds in all, so they never hold `health` up.
- Gate at run time only on what the plugin knows for sure before sending:
  a send that needs a feature the plan lacks is answered with error `1005`
  whose message names the feature, the plan and what it needs ("Create
  group chats is not available on the Free (shared line) plan: Requires
  Sendblue Blue Ocean plan"). Where a send can't be told apart before the
  provider sees it (Sendblue's group sends always name an existing group),
  the provider decides, and its own plan refusal, whether a 400/422 or a
  403, is passed on as `1005` with the plan named, never as a raw error or
  a sign-in failure.
- Feature keys are the plugin's own words, kept stable: `direct_dm`,
  `group_create`, `group_reply`, `proactive_outbound`, `dedicated_line`,
  `media`, `typing`, `webhooks`…

### Errors

A JSON-RPC error `{code, message, data?}`: `-32601` a method it does not do
(answer every unknown method this way), `-32602` bad params, `1001` the
address can't be reached, `1002` the provider refused its sign-in, `1003`
the provider's rate limit (`data.retry_after_ms`), `1004` the provider
failed, in its words, `1005` refused for the account's plan (`tier`), in
words naming the plan (a provider's 403 that is about the plan is `1005`,
not `1002`). The host also answers `1005` for what it refused
before the plugin saw it, `1003` (with `data.retry_after_ms`) for a message
over the channel's `per_minute`, and `1007` while the plugin is not running:
both pass, so the same call may be made again.

## Legacy: webhooks (deprecated)

New plugins do not take webhooks: they poll or keep a socket open, and
answer `backfill`. This section stays for the plugins that already take
them, which keep working. `crates/plugin/tests/fixtures/webhook-channel`
(tests only) keeps this path covered by the conformance test and the hub's
channel tests.

The hub has one public address for webhooks: `/hooks/<channel id>`
(`PILL_HUB_HOOKS` is where it listens; `PILL_HUB_HOOKS_URL` is the public
address that reaches it, given to the plugin as `webhook_url`). The host
checks each webhook with the channel's `webhook_secret` the way `verify`
says, before the plugin sees it:

- `equals`: the header holds the secret itself (after `prefix`).
- `hmac_sha256`: the header holds the HMAC-SHA256 of the body with the
  secret, in hex (after `prefix`, e.g. `sha256=`).

One that fails is answered 401 and never reaches the plugin. The host also
answers these itself:

- 404: a channel the hub doesn't run (none by that name, paused, or one that
  takes no webhooks).
- 503 with `Retry-After`, for the provider to post again: the channel's
  plugin is not running (the hub or the channel is starting, or the plugin
  could not start), or the hub could not look the channel up just then,
  whatever its name. The copy of a hub left behind by a move runs no
  channels, so it answers this for each one that takes webhooks.
- 502: the plugin answered with an error or not in time, or it has stopped by
  itself. One that stopped is started again after a short wait, a few times at
  most, and then answers 502 until the channel is started again. If starting
  it again fails, that is not tried again, and it answers 503 until the
  channel is started again.

Whether a stopped channel takes webhooks is told by its approved
`public_webhook` alone. One approved for it whose `inbound` is not `webhook`
is answered 503 while its plugin is stopped, and 404 while it runs.

A `webhook_secret` may be optional (`"required": false`) only for a plugin
that backfills. With none set, a webhook proves nothing: it is answered 200,
its body never reaches the plugin, and the host starts the channel's backfill
at once, one at a time with one more owed and at most one each 5 s. A plugin
that takes webhooks must declare `public_webhook` and a `webhook_secret`, and
ship samples in `tests/webhook.json`:

```json
[{ "headers": [["content-type", "application/json"]],
   "body": { "from": "@someone", "text": "Hello" },
   "expect": { "from": { "kind": "username", "address": "@someone" }, "parts": ["text"] } },
 { "body": { "type": "delivered" }, "expect": { "parts": [] } }]
```

`expect.parts: []` means nothing is to come of it.

## Lifecycle

1. Installed (from a file, a git URL or a URL): the manifest is checked, its
   permissions shown, and the member asked. Updates show what grew.
2. A channel is configured: the plugin, its settings and its secret
   references. The hub runs it, never another machine.
3. The host starts the program with an empty environment except `PATH`,
   `HOME` (its own folder), `TMPDIR`, `LANG`, `PILL_CHANNEL` and the proxy,
   held by the operating system to its own files and that proxy (see
   [Security](#security)), calls `configure`, then `health`.
4. It runs: sends, resolves, polls or streams (or, for a legacy plugin,
   takes webhooks); `received` is held by the debounce,
   then becomes a message for the record (`hub.channel_received`), which
   puts it in its thread or holds it as a request. A file of the member's,
   or of a contact whose assistant runs on the hub's machine, is fetched
   through `fetch_media` and stored by content; a voice note's words are
   written down by the workspace's transcription model.
5. If it dies, it is said to be failing (with its exit and last log line)
   and started again, a few times, waiting longer each time. One that cannot
   be started or refuses `configure` is said to be down until it starts.
6. `stop`: it answers and exits; after 5 seconds it is ended. Whatever it
   started ends with it, either way.

Its first `health` answer is passed on to the record as well as each change
after it.

### Built-in plugins and replies

The hub installs the packages in its folder of built-in plugins
(`PILL_HUB_PLUGINS`) that say they are built in, when it starts
(`hub.plugin_built_in`). What a turn of a thread ends with goes back on the
channel and to the address its `reply_on` names (set by what came in on a
channel): in the contact's own style on that channel, else the channel's,
else `texting`, and in the contact's voice there where the plugin lists
voices.

## Debounce

The hub holds what comes in a moment and takes a batch as one turn, so a
photo and its caption, or three quick texts, are answered once. The timer
is the hub's; a plugin only emits signals. The member's line setting picks
the wait (`none`, `1.5s`, `2s, waits while typing`, `5s`); the plugin's
`debounce` supplies how stale typing is, the most a batch is held, and the
fallback wait.

- A batch is taken `quiet_ms` after its latest message.
- While the sender is typing (1:1, `rich`, a plugin that emits `typing`, a
  line set to wait for it) it is held on. Typing older than
  `typing_stale_ms` (8 s) is stale: typing-off often never arrives.
- Typing whose `at` is at or before that sender's last message is late and
  ignored; a message taken clears its sender's typing.
- Nothing is held past `max_hold_ms` (90 s) from the oldest message held.
- Groups and `basic` transport wait for quiet only (the fallback's
  `quiet_ms` where the line waits on typing).
- Reactions, edits and unsends skip the wait.
- While a file of the batch is still being fetched, it is held
  (`media_pending`), within the same cap.

## Security

- **Network**: a plugin's only way out is the host's proxy on loopback
  (`HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY`, and `NODE_USE_ENV_PROXY=1` for
  Node's fetch). It allows `CONNECT` and plain HTTP to the approved hosts and
  refuses every other with 403, keeping the name. A refused host fails the
  conformance test and shows in the channel's health: `needs_setup` with
  `invalid_settings` and the setting in `invalid` when a `url` setting names
  the refused address, its port with it (whatever the plugin made of the
  403) or, with the plugin in trouble, any address the channel may not reach;
  else `degraded` while the plugin says it works, and `failing` with
  `plugin_failed` when it is in trouble as the host is refused. One that says
  it is `degraded` by a kind of its own stays so: with `unreachable` or
  `provider_error` the refused host is named in `reason` after its own words;
  with any other, such as `rate_limited`, nothing is changed.
  `auth_failed` with a host refused only between two checks reads as
  `plugin_failed` once, then as it is until the plugin works again, in
  `health_changed` as in the answer to `health`.
  An approved host refused because its name led to a private address (said as
  that, not as a missing permission), or because a tunnel opened for another
  host named it in its TLS, counts only until the next `health` that is
  refused nothing; the second is never laid to a setting. A host no entry
  names, in a tunnel's TLS too, counts as long as the plugin runs.
  The proxy looks the host up itself and reaches it only at a public
  address, on the ports its entry allows; a tunnel (`CONNECT`) carries TLS
  whose `server_name` is that very host, so plain `http://` goes as an
  absolute-URI request, one to a connection, never through `CONNECT`
  (Node's `fetch` tunnels it: use `https://`). A service on the hub's own
  machine, approved as `127.0.0.1` or `localhost`, is held to none of these.
  A program that opens sockets itself is stopped by the operating system on
  Linux and macOS: no other address, no UDP, nothing to listen on. Windows
  does not hold it yet.
  Install asks name every host, and review applies to custom plugins.
- **Secrets** reach a plugin only in `configure`, in memory. The record holds
  only their names. A legacy webhook secret stays in the host to verify
  webhooks.
- **Capabilities**: parts, address kinds and forms, audience, conversations,
  features, voices, text length, file size and type, and rate are checked by
  the host before a plugin is asked.
- **Files**: the hub never fetches an address a plugin gives (spec 1's
  `url` is shown as words only); files come through `fetch_media` into a
  file the host made, are checked, and are stored by content
  (`<uploads>/<sha[0:2]>/<sha>/<safe-name>`, mode 0600) with their type
  sniffed from their bytes, the declared type kept beside it. A held
  sender's files are fetched only when the owner reveals one, into
  quarantine.
- **Files**: it runs in its package's folder with its own folder as `HOME`,
  the one place it writes (`TMPDIR` is in it; `/tmp` is not its). It reads
  that, its package, the system's folders and the `PATH`'s, and
  `permissions.files` (whole paths, or `~/...`; one with `..` in it is
  refused); not the hub's data by any name, a link's among them, nor the rest
  of the person's home. On Linux it cannot start a session or a process group
  of its own (`setsid`, `setpgid`): it and all it starts end together.

## How the agent writes on each channel

A channel has a style, `{preset, instructions?}`. The presets' words live in
the hub (`crates/plugin/src/style.rs`, versioned); the record keeps the
preset's name and a member's own instructions.

- `texting`: several short messages, casual, with personality, the way people
  text each other.
- `casual`: casual, one message.
- `direct`: as in a thread, complete and direct, one message.
- `custom`: the member's own instructions, e.g. how a voice connector should
  speak.

All four are offered on every channel. pill.dev does not sort channels into
text or voice and never hides or refuses a preset by what a plugin sends; the
built-ins are written for text. A reply's words go as `text` where the plugin
sends text, else as `speech`, in the contact's voice where the plugin lists
`voices`.

Which holds: a contact's override, then the channel's style, then `texting`,
the default for every channel no one has set a style on.
The reply takes a list of messages, and the hub keeps the shape: `texting`
sends up to six (fewer under a low `per_minute`), the rest joined into the
last, with typing shown between them when the plugin sends `typing`; every
other preset sends one. A text longer than `text_length` is cut at a space.

## The conformance test

```
pill plugin test <path> [--setting name=value]... [--secret name=value]...
                        [--allow host]... [--built-in] [--json]
```

It runs the package against a stand-in hub and checks, each by name: the
manifest is sound; its name is plain text on one line (the rule under
**name** above); it starts and takes `configure`; it says how it is; it
resolves an address of each kind it uses; it sends each part it declares
(from spec 2, its files for it to upload: a 1x1 PNG and a silent Ogg Opus
note as bytes in `data`, and a tiny PDF by `path`, a file in its own
`data_dir/tmp`, as the hub sends files); where 1:1 conversations have
them, it sends buttons and edits and deletes a message; it lists its
voices, speaks in each and refuses one it does not have; for a legacy
plugin that takes webhooks, each webhook sample becomes a message once
verified (or nothing, as expected) and one with a wrong proof never
reaches it; it starts pairing if it pairs; it
answers an unknown call with `-32601`; it reached only the hosts it
declared; it stays up; and it stops when asked. Secrets it is not given are
made-up values. `--allow` adds a host (a stand-in of its provider) and
`--setting base_url=...` points it there.

## Writing one with an agent

"Build one with an agent" starts a thread whose first message holds this
specification, the template and the conformance command
(`pill_plugin::brief::agent_brief`). The agent copies the template, writes
the plugin, runs `pill plugin test` until every check passes, then raises an
install ask. The installed package's source is `made_here`, with the thread.

## Examples

- `plugins/sendblue`: iMessage through Sendblue, spec 2, `inbound: socket`.
  Phone and email addresses, 1:1 and group conversations, text and files
  both ways (uploads through `/api/upload-file`), typing and read receipts
  1:1 only, SMS downgrades as `basic`, sends reconciled against what was
  sent before they are sent again. Its key is two secrets, `api_key_id` and
  `api_secret`. It takes no webhooks and needs no public address:
  - **Stream.** It keeps Sendblue's live account events open itself
    (`GET /api/v2/events?types=message.received,message.created,message.updated,typing.changed`,
    server-sent events, with `sb-api-key-id` and `sb-api-secret-key`).
    Sendblue's envelope (`{id, type, occurred_at, version, data}`) and a
    bare row named by `event:` are both read. Sendblue calls `data`
    minimal, so a message is never taken from it: an inbound `message.*`
    event wakes a read of the message list, which gives the full row (its
    group, files, transport, swiped message). Only a message that came in
    (`message.received`, or an untyped bare row that reads as a new
    message) is awaited: one not listed yet is read for again after 1, 2
    and 4 s, each on its own clock (a read for another one, or one woken
    by anything else, never counts against it), then left to the next
    interval. It counts as given once a read gives it in any form (the
    message, or an edit or unsend of it). An edit, an unsend or any other
    change to a message only wakes one read. Typing (`typing.changed`)
    and our own sends' statuses are taken from the stream, the only place
    they come from. Heartbeats in
    any form (comments, `event: ping`, a dotless `type`, non-JSON `data`)
    and events that are not messages pass quietly.
  - **Reconnect.** A drop is opened again after 1 s, doubling to 60 s with
    up to a quarter's jitter, and from 1 s again only once a stream stayed
    open 30 s (heartbeats alone never reset it); a refused key waits the
    full 60 s. A stream silent for 60 s (Sendblue sends a heartbeat every
    15 s) is taken as dead. Each opening sends the last event's id as
    `Last-Event-ID`, kept in memory only, forgotten on `configure` and on
    any 4xx, and never sent unless it is a plain header value. A stream
    that comes back after a drop wakes a read at once, at most once every
    30 s, so a flapping stream never floods the message list.
  - **Poll.** Every 60 s, and at once when woken, never twice within 1 s,
    it reads the line's inbound history
    (`GET /api/v2/messages?is_outbound=false&sendblue_number=...&updated_at_gte=...`,
    oldest first) from a cursor less a 2-minute overlap, kept in
    `inbound.json` in its data folder. A start with no cursor (a new
    channel, or one whose `inbound.json` was lost or unreadable) starts the
    cursor at that moment, and a floor no poll goes under at Sendblue's own
    clock: the `Date` of its account check (`GET /api/account/webhooks`),
    taken back by the time that answer took (the longer of the monotonic
    and wall clocks' times, so neither a wall clock stepped back nor the
    machine sleeping meanwhile lifts it), less 5 s. A hub clock ahead of
    Sendblue's, or a slow answer, never hides the first messages after
    setup, and a new channel replays about 5 s from before it, more after
    a slow answer (up to the time it took). With no readable `Date`, or one
    more than a day from the hub's clock, the floor is the hub's own moment
    less 60 s, so up to a minute from before setup can be replayed. A
    start with a cursor reads at once. The cursor moves to when a read
    began, or to the newest row when the history ran past 50 pages.
  - **Backfill.** The hub's `backfill` reads from its `since` less the
    same 2-minute overlap. `inbound.json` also keeps when its cursor was
    made; a backfill from a hub that first heard the line after that (its
    `since`, the last message in less 60 s as `channels.rs` asks, at or
    after that moment less 65 s) never goes under the poll's floor, so the
    hub's 10-minute tick or a restart soon after a new channel's first
    message replays nothing from before setup. A backfill from older
    history (the hub knew the line before the cursor was made: a lost or
    unreadable `inbound.json`) reads the whole overlap, so what came in
    while the plugin was away is still given; the record knows a repeat by
    its handle. So does one with no cursor yet (its account check still
    out) or one from a cursor written before `made` was kept.
  - **Once.** Reads and the hub's `backfill` share one repeat filter keyed
    by Sendblue's handle (`<handle>:edit:<digest>` and `<handle>:unsend` for
    edits and unsends; who, when and what for a row with no handle), held
    in memory only. `inbound.json` holds the cursor, floor and when it was
    made, never a handle: after a restart, a message given just before it
    is given again, since the hub may not have committed it yet (it holds a
    message a moment while the sender types), and the hub's record knows a
    repeat by its command id (`channel:<channel>:<handle>`).
- `plugins/whatsapp`: WhatsApp through Meta's Agent Platform API, spec 2,
  `inbound: poll`. An agent made in WhatsApp (Settings > Agents) talks with
  its creator alone, so it is `self_only`, 1:1, on `user:<id>` addresses.
  Its key is one secret, `api_key`. It long-polls `GET /updates` itself
  from the offset kept in `cursor.json` (no webhooks, no public address);
  a fresh channel skips what WhatsApp kept from before it. Files come in by
  an opaque `media_ref`, fetched by `fetch_media` from `api.whatsapp.com`
  or `lookaside.fbsbx.com` and checked against the SHA-256 WhatsApp gave.
  `backfill` answers from the last messages kept in `recent.json`. Sends go
  one at a time to a person, paced to Meta's per-minute quota, with each
  idempotency key kept in `sends.json`; the API keeps no history of sends,
  so `uncertain` is final.
- `plugins/linq`: iMessage (with RCS and SMS fallback) through Linq's
  Partner API v3, spec 2, `inbound: poll`. Phone, email and group
  addresses, 1:1 and group conversations, text, files and voice notes both
  ways, tapbacks, inline replies, typing, read receipts (1:1 only) and
  edits. Its key is one secret, `api_token` (a Bearer token); `from_number`
  is optional (the account's first line otherwise). It takes no webhooks:
  it polls the chats that moved since its last look, adaptively (every
  ~2.5 s while a conversation is live, down to 15 s once quiet), within a
  per-minute budget, keeping its cursor and its send journal in its data
  folder. A line with Zero-Day Retention reads as degraded.
- `plugins/photon`: iMessage through Photon, spec 2, `inbound: socket`.
  Its key is one secret, `api_key` (a Beta `pho_sk_...` key or a Stable
  project secret), and it needs the `project_id` setting (`required: true`,
  so Settings holds Add back until it is filled). It speaks both Photon
  platforms (`api_mode`: `auto`, `beta_v2` or `stable_v1`): Beta over
  Photon's Socket.IO event stream, Stable over gRPC-Web subscriptions, each
  a connection it opens itself and replayed from its last sequence on
  reconnect; no webhooks. The plan (Free and Pro on a shared line, Business
  and Enterprise on dedicated lines) is read at `health` and reported as
  the tier.
- `plugins/telegram`: a Telegram bot through the Bot API, spec 2,
  `inbound: poll`, with `pairing`. 1:1 chats and groups, on `user_id` and
  `group_id` addresses, with quoted replies, reactions, typing, inline
  buttons, and edits and deletes of what it sent. Its key is one secret,
  `bot_token`, never logged. It long-polls `getUpdates` from the offset
  kept in `cursor.json` (a webhook left on the bot is removed at
  `configure`). Pairing gives a single-use `t.me/<bot>?start=<nonce>` link
  the owner opens to claim the bot. A bot in a group sees every message
  only with privacy mode off (BotFather's `/setprivacy`, Disable).
- `plugins/template-channel`: a spec-2 username channel, `inbound: poll`
  with `backfill`: a poller that keeps its cursor in `cursor.json` and
  passes each message on once (the ids it has seen are kept in memory
  only), and a `backfill` that answers every message since the time asked,
  leaving repeats to the host's check of ids. Groups, typing, files by
  reference and idempotent sends, in dependency-free Node. It takes no
  webhooks; its poll is a stub to fill in with the provider's calls.
- `crates/plugin/tests/fixtures/webhook-channel` (tests only): the legacy
  webhook channel, HMAC-signed webhooks and `tests/webhook.json` samples,
  kept so the conformance test and the hub's tests cover that path.
- `crates/plugin/tests/fixtures/speaker` (tests only): `audience: self_only`,
  `send: [speech]`, `addresses: [device]`, two voices. A speaker needs no
  speaker code in pill.dev.
- `crates/plugin/tests/fixtures/chat` (tests only): a spec-2 `self_only`
  bot chat on `user_id`, with `buttons`, `edit` and `delete` 1:1, and
  pairing that shows a link with a `code` and finds the member's address.
