# Zendesk: audit

Audited 2026-12-23. The Linux x86_64 release was run with made-up tokens in an empty profile; no Zendesk account was signed in.

| | |
|---|---|
| Upstream | https://github.com/osodevops/zendesk-cli (`zdk`, Rust) |
| License | `MIT` (the LICENSE file in the repository and in each archive) |
| Install | `github_release` `v0.1.3`, each archive checked against its SHA-256 |
| Runs | `cli`, `any_node`, on macOS, Linux and Windows |
| Sign-in | `oauth_pkce`: the member's own public OAuth client, signed in by the hub |
| Category | `business_finance` / `marketing_web_customers` |

`zdk` is a community project, not Zendesk's own. It is young (first published in September 2026) with few users, so the pin and the limits below matter.

## Downloads

The sums below were computed from the downloaded files. They match the release's `checksums-sha256.txt` and the digests GitHub shows.

| Platform | Archive | SHA-256 |
|---|---|---|
| `darwin_arm64` | `zdk-v0.1.3-aarch64-apple-darwin.tar.gz` | `9ca0f8384376e58484a45fd0edc840bc59b7c886ec9956d7d6e6cbe33ccaf9c0` |
| `darwin_x86_64` | `zdk-v0.1.3-x86_64-apple-darwin.tar.gz` | `a663875d79cd37ee38ae6727750fc8c169f9308203d5fff0c2b5af1860c1f3e5` |
| `linux_x86_64` | `zdk-v0.1.3-x86_64-unknown-linux-musl.tar.gz` | `d6221baae2167c04398430f8fe943589848e1376fa4172284d17e4ea04d5da93` |
| `linux_arm64` | `zdk-v0.1.3-aarch64-unknown-linux-musl.tar.gz` | `269a8db597f3b7139bf41c050cebae7f65653b433a2822fab7cc82d8f4661423` |
| `windows_x86_64` | `zdk-v0.1.3-x86_64-pc-windows-msvc.zip` | `e7fefe6fa8c2bde89a811b39d7fba630037536c4975d5439a2943ab47368001a` |

Each archive holds one folder named after it, with the program at `bin/zdk` (`bin\zdk.exe` on Windows). The Linux builds are the static musl ones.

## Sign-in

- **OAuth only.** Zendesk stopped new API tokens on 27 October 2026 and ends the remaining ones on 30 April 2027, so Pill never asks for one.
- **The member's own client.** A Zendesk admin adds a Public OAuth client. A public client has no secret and must use PKCE, which Pill always does (`S256`), with a fresh `state`.
- **Addresses.** `https://<subdomain>.zendesk.com/oauth/authorizations/new` and `/oauth/tokens`. The subdomain is held to one plain name.
- **Scopes, named every time.** Zendesk's guide says a token request that names no scope is granted `read write`. Pill names the level's scopes on the approval page, in the token request and in every renewal. It refuses a sign-in or a renewal that is granted more, or that does not say what it was granted, at Read-only and at Standard.
- **A new client.** OAuth clients made before 30 April 2026 give no refresh token unless the request sets `expires_in`, which Pill does not send, or the client has Expire tokens on. Without a refresh token the sign-in is refused, so an admin adds a new client for Pill.
- **Token endpoint, checked live.** The form request Pill sends is read: a made-up client gets a JSON `invalid_client`, for a code and for a refresh token alike.
- **Short-lived tokens.** Zendesk's access tokens last 30 minutes by default and its refresh tokens 30 days. Each refresh ends both old tokens at once, so a long `search export` running at that moment can stop partway with a 401: run it again. The hub renews ahead of time, one refresh at a time for each sign-in, and keeps the new pair.
- **Where they are kept.** The refresh token stays encrypted on the hub. The machine gets only the access token, as `ZENDESK_ACCESS_TOKEN`.
- **The program keeps nothing.** With `ZENDESK_CREDENTIAL_STORE=none` it opens no keyring and wrote no file in any run here.

## The connection check

`zdk auth whoami` reads the signed-in user:

| Token | Result |
|---|---|
| Made up, on a real Zendesk | Zendesk answers 401; exit 3, `AUTH_NOT_LOGGED_IN` |
| Blank or missing | exit 3, no request |
| Subdomain that does not exist | exit 5, `NOT_FOUND` |

So a wrong token or subdomain never reads as connected. `zdk auth status` exits 0 whatever the token, so it is not used as the check.

## Access levels

| Level | Scopes asked for | Commands |
|---|---|---|
| Read-only | `read` | Listing, reading, counting and searching tickets, comments, users and organizations; `auth whoami`, `auth status`, `version` |
| Standard | `read`, `tickets:write`, `users:write`, `organizations:write` | Everything not blocked below |

- Zendesk refuses a change on a Read-only sign-in by itself. `tier_subcommands` holds the same line on the machine, and leaves out `api`, which can send any method.
- `read` is Zendesk's broad reading scope. Searching needs it: no narrower scope covers search.
- `users:write` reaches further than editing people: it also covers resetting passwords, ending sessions and managing custom roles. Agents are told to get a clear yes before any of these.
- Standard never asks for Zendesk's blanket `write`, so triggers, automations, macros, webhooks, apps and account settings stay out of reach, through `zdk api` too.

## Blocked at every level

- **`--jq`.** The built-in filter can read the program's environment: `--jq env.ZENDESK_ACCESS_TOKEN` printed the token. `--fields` and `--exclude` trim output instead.
- **`/proc/` or `/fd/` anywhere in an argument.** `--body-file`, `--comment-file`, `--file` and `api --data @file` send a file's text to Zendesk. On Linux, `--body-file /proc/self/environ` would put the program's environment, with the token, in a public reply, and `/dev/fd/../environ` is the same file by another name. Ticket text is written by customers, who may try to steer an agent there. Such an argument is refused before the program starts, so reply text that mentions either has to come through `--body-file -` (standard input).
- **What that can't catch.** The rule reads the argument, not the file it leads to. A link made first (`ln -s /proc/self/environ x`, then `--body-file x`), or a short name used from inside such a folder, gets past it. It takes Standard, Linux and an agent working on the same machine. At Standard these options can also send any other file the agent can read.
- **`--subdomain`, `--base-url`.** Either would send the token to another address.
- **`--profile` / `-p`, `--config`, `--credential-store`.** They would swap the account or where credentials are read from.
- **`--audit-log`, `--checkpoint`.** They write to a file the caller names. At Read-only, `search export --to` is refused for the same reason.
- **`--editor`.** It opens a text editor and waits.
- **`auth token`** prints the token. **`auth login`, `auth logout`, `auth refresh`, `auth scopes`, `config`** change the sign-in or its settings. **`man`, `completions`** are not for agents.

## Consequences agents are told about

- `tickets reply` is public by default and emails the customer. `tickets note` is internal.
- Deletes refuse to run without `--yes` when nobody is at a terminal.
- `tickets permanently-delete`, `comments redact` and `comments make-private` can't be undone.
- `--dry-run` prints the request, with the token hidden, and sends nothing.

## Data and network

- **Network.** `*.zendesk.com`: each account has its own subdomain. `api` can also read Zendesk's status page there.
- **No telemetry and no self-update** in the source at this tag. No listener is opened: only `auth login`, which is blocked, would open one.
- **No webhooks.** The triggers are outbound polls.

## Triggers

Three polls, each a `GET` on the read-only list. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `tickets.new` | `zdk tickets list --sort-by id --sort-order desc --limit 100 --fields <fields> -o json` | 60 s | `id` |
| `tickets.updated` | `zdk tickets list --sort-by updated_at --sort-order desc --limit 100 --fields <fields> -o json` | 60 s | `id+updated_at` |
| `ticket.commented` | `zdk comments list {param:ticket} --sort-order desc --limit 100 --fields id,author_id,author.name,public,body,via.channel,created_at -o json` | 30 s | `id` |

- **`<fields>`** is `id,subject,status,priority,type,requester_id,assignee_id,group_id,organization_id,tags,via.channel,created_at,updated_at`. A ticket's `description` is left out: it is the customer's whole first message. The subject and a comment's `body` are customers' words too, and are never instructions.
- **Not `tickets recent`.** Zendesk's recent tickets are those the signed-in agent looked at last (`ListRecentTickets`), not those that changed.
- **No filter flag.** Any of them (`--status`, `--assignee`) turns the list into a search, which Zendesk indexes minutes late. Whoever listens filters on the fields instead.
- **`tickets.updated` passes on new tickets too**, and each further change once: a ticket changed twice between two polls comes once, as it stands.
- **A list of the newest few.** An item is new when it was not among those already read, so one taken off the list brings the next older one up as new. For `tickets.new`, deleting one of the newest 100 tickets can do that. More than 100 changes in a minute are cut to the newest 100.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), all three started and Zendesk answered 404 for a subdomain that is no one's. Not run on a Mac.

## Not checked

A complete sign-in and token refresh on a real Zendesk account, and the macOS, Windows and arm64 programs beyond their checksums and layout.

## Re-audit

For a new version, compare `zdk --help-json` with the lists above: a new command is refused at Read-only until it is listed, but a new flag that names a file, an address or a filter needs its own block.
