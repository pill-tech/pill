# Audit: Dropbox Sign (`dev.pill.dropbox-sign`)

`dev.pill.dropbox-sign` · package `0.1.0` · audited 2026-12-23.

| | |
|---|---|
| Program | `pill-dropbox-sign`, pill's own helper, built from https://github.com/pill-tech/pill (`crates/plugin/src/bin/pill-dropbox-sign.rs`) |
| Upstream | https://github.com/pill-tech/pill |
| License | `MIT`, as the rest of pill |
| Install | `system_binary`: it ships in every pill release beside `pill-node`, and the node finds it there |
| Talks to | Dropbox Sign's REST API v3 at `https://api.hellosign.com/v3`, nothing else |
| Tier | `open_source_cli` |
| Runs | `any_node` on macos and linux; proxied through the hub |

## Why a helper of pill's own

- **Dropbox's hosted MCP server** (`mcp.dropbox.com`) has tools for signature requests, but its help page (https://help.dropbox.com/integrations/connect-dropbox-mcp-server) lists none for templates or a signing order, and its sign-in registers only clients Dropbox has approved: a registration is answered `403 registration_not_supported`.
- **The community packages** looked at bring much more than an API call needs. `@drbaher/sign-cli` 0.9.0 depends on a PostgreSQL client, `pdfjs-dist` and `pdf-lib`, and runs a script as it installs; `@pontx/dropbox-sign` 0.1.2 is built on two beta packages of a general API toolkit.
- The REST API is small, documented (https://github.com/hellosign/hellosign-openapi) and takes one API key. The helper is a small Rust program with no dependency outside pill's own (hyper, rustls with `ring`, serde): it reads the key from its environment, makes one request, prints JSON and keeps nothing.

## Sign-in

- `auth.flow` `api_key_guided`: the member makes an API key in Dropbox Sign (Settings, API) and pastes it once. It is kept in the machine's key store and reaches the program only as `DROPBOX_SIGN_API_KEY`.
- The key is sent as HTTP Basic (`<key>:`, an empty password) to `api.hellosign.com` alone. The address is fixed in the program: no flag or variable changes it, and a redirect is not followed.
- No flag takes the key, and it is never printed: an answer or an error that repeats it has it taken out. Error texts are cut to one line with control characters removed.
- The check is `check` (`GET /account`), which prints the account's id, email address, paid flags and quotas. A `401` is told as signed out.

## Levels, held by pill

A Dropbox Sign API key reaches the whole account: there is no read-only key. `runtime.tier_subcommands` holds Read-only to an allowlist of subcommands, each of which only ever sends a `GET`.

| Level | Subcommand | Request |
|---|---|---|
| Read-only | `check`, `account` | `GET /account` |
| Read-only | `requests` | `GET /signature_request/list` |
| Read-only | `request` | `GET /signature_request/{id}` |
| Read-only | `download` | `GET /signature_request/files/{id}` |
| Read-only | `templates` | `GET /template/list` |
| Read-only | `template` | `GET /template/{id}` |
| Read-only | `template-download` | `GET /template/files/{id}` |
| Read-only | `team` | `GET /team` |
| Standard | `send` | `POST /signature_request/send` |
| Standard | `send-template` | `POST /signature_request/send_with_template` |
| Standard | `remind` | `POST /signature_request/remind/{id}` |
| Standard | `cancel` | `POST /signature_request/cancel/{id}` |
| Standard | `update-signer` | `POST /signature_request/update/{id}` |

Left out on purpose: making accounts, deleting templates, removing a finished request from the account, and everything that takes a callback address. Nothing runs forever: there is no `watch`, and `watch` is blocked.

## Sending

- **Live unless asked.** A send is live, and legally binding, unless `--test-mode` is given; both switches refuse a value, so `--test-mode=false` is an error rather than a test, and an option never takes the next option as its value.
- **`--dry-run`** checks every input, reads the files and prints the request as it would be sent, without calling Dropbox Sign. The preview names each file and its size, never the folder it is in, and says whether the request would be binding.
- **Sent once.** Nothing is tried again by itself. A send that got no answer, one that cannot be read, or a `5xx`, says it may have gone through and to look at the requests first.
- **Signing order.** `send` takes an order for every signer or for none. A template keeps its own order and the API takes none with it, so `send-template` refuses one rather than drop it.
- **Paid plan.** Live requests need a paid Dropbox Sign API plan. A `402` says so, and that a test request does not. The sign-in sheet says both before a key is pasted.

## Files

- `--file` attaches at most 10 regular files of at most 25 MB each. `--file-url` takes `https://` addresses alone, with no sign-in in them, and Dropbox Sign fetches those itself.
- `download` and `template-download` write a new file only (`create_new`), never over one already there, at most 50 MB, and leave nothing behind when the answer is an error.
- An id is ASCII letters, digits, `_` and `-` alone, so none can climb or add to a request's path.

## Network and telemetry

`permissions.network` lists `api.hellosign.com` and no other host. Requests go through `HTTPS_PROXY` when one is set, and a proxy address that cannot be read is an error, never a way round it. There is no telemetry, no update check and no webhook: Dropbox Sign never calls in, and pill opens no address for it.

## Icon

Dropbox Sign's own mark, from the logo on https://sign.dropbox.com, redrawn on a 24-unit grid. Its near-black half is drawn in `currentColor`, so it reads on dark and light alike.
