# Bigcapital: audit

Audited 2026-12-19. The client's tests, the published wheel's install from PyPI, and every command below ran in a clean cloud sandbox. They ran against a stand-in Bigcapital that serves the response examples of Bigcapital's own published API reference (https://docs.bigcapital.app/api-reference), checks the API key and organization header, and logs each request.

| | |
|---|---|
| Upstream | https://github.com/pill-tech/pill-bigcapital |
| License | `Apache-2.0` |
| Program | `bigcapital` (open_source_cli, runtime `cli`) |
| Pin | `uv` `pill-bigcapital` at exactly `0.1.0`, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `api_key_guided`: the address and an optional organization id as fields, the API key as a secret |
| Category | `business_finance` / `accounting_finance` |
| Access | Read-only (reads); Standard (also drafts, and posts to the books only when asked) |

## Why a client of its own

Bigcapital is open-source accounting software you run yourself. It is licensed AGPL-3.0, and so is the one existing third-party MCP server for it, which bundles Bigcapital's SDK. No permissively licensed client was on npm, PyPI or a release page.

`pill-bigcapital` is a small client written for this integration:

- It holds no Bigcapital code. It sends HTTP requests to the REST API your own instance serves, as documented in Bigcapital's API reference.
- It depends on nothing outside Python's standard library: the wheel's metadata has no `Requires-Dist`.
- It is Apache-2.0 licensed, and its source is public.

## Provenance

- **Source:** https://github.com/pill-tech/pill-bigcapital, tag `v0.1.0` at commit `7edb8c5e9ea4ae7f38ba4604e5196549e96effd3`.
- **Built and published by GitHub Actions** through PyPI's OIDC Trusted Publisher, in run https://github.com/pill-tech/pill-bigcapital/actions/runs/50458418238. Both files carry a PEP 740 attestation. Re-read from PyPI's integrity API, it names the publisher `{"kind": "GitHub", "repository": "pill-tech/pill-bigcapital", "workflow": "publish.yml", "environment": "pypi"}`.
- **Release hardening:**
  - Tags matching `v*` are immutable: ruleset `29969808` blocks deleting, moving or force-pushing them, with no bypass.
  - The `pypi` environment accepts only `v*` tags (policy `71665262`), and every publish waits for the repository owner's approval.
  - `publish.yml` runs on a `v*` tag push only, with no manual trigger. It checks that the tag matches the package version, runs the tests, and checks the built files before uploading.
  - Every action in both workflows is pinned to a full commit SHA.
- **PyPI:** https://pypi.org/project/pill-bigcapital/0.1.0/, published 2026-12-19. The digests below are PyPI's, re-read and re-hashed in the sandbox. Neither file is yanked.

| File | Size | SHA-256 |
|---|---|---|
| `pill_bigcapital-0.1.0-py3-none-any.whl` | 13,513 | `ddfcd0710d48aada2c6e72d449eb1ccdfafdd7af0d41a6e7f14b52116dca2a19` |
| `pill_bigcapital-0.1.0.tar.gz` | 15,798 | `2fb44952bd0b26b90bfc8479f6dd52ddc60d9354ef0104da91b6225f9e95ffcd` |

Install command, exactly as Pill builds it:

```
uv tool install --no-cache --no-build pill-bigcapital==0.1.0
```

The wheel is pure Python, licensed `License-Expression: Apache-2.0` with its `LICENSE` inside. It has no `Requires-Dist`, so `uv` installs this one package and nothing else, and it links one program, `bigcapital`.

## Commands

| Level | Commands | Request |
|---|---|---|
| Read-only | `whoami` | `GET /api/organization/current` (the connection test) |
| Read-only | `accounts list`, `accounts get ID` | `GET /api/accounts[/{id}]` |
| Read-only | `reports trial-balance`, `balance-sheet`, `profit-loss`, `general-ledger`, `journal` with `--from`, `--to`, `--basis`, `--no-zero`, `--account` | `GET /api/reports/trial-balance-sheet`, `/balance-sheet`, `/profit-loss-sheet`, `/general-ledger`, `/journal` |
| Read-only | `journals`, `invoices`, `bills`, `customers`, `vendors`: `list` (`--page`, `--page-size`) and `get ID` | `GET /api/manual-journals`, `/sale-invoices`, `/bills`, `/customers`, `/vendors` |
| Standard | `journals create --date D --entry ACCOUNT_ID:DEBIT:CREDIT[:NOTE] ...` (`ACCOUNT_ID` is the account's numeric `id` from `accounts list`, not its code) | `POST /api/manual-journals` with `publish: false` unless `--publish` |
| Standard | `journals publish ID` | `PATCH /api/manual-journals/{id}/publish` |
| Standard | `invoices create --data JSON`, `bills create --data JSON` | `POST /api/sale-invoices` (`delivered: false` unless `--deliver`), `POST /api/bills` (`open: false` unless `--open`) |

Each level is enforced by `runtime.tier_subcommands`: a read-only grant runs only the read commands. Every write has `--dry-run`, which prints the request and sends nothing. The client has no delete, edit, void, reopen or close command, so none can be granted.

A manual journal is checked before it is sent. It needs at least two lines, each with a debit or a credit but not both, and debits equal to credits in exact decimals. An unbalanced journal is refused with exit 2, and nothing is ever balanced for the caller.

## Connection

- In Pill, the address is a `url` field, which takes `https://` addresses only. A plain `http://` address is refused at setup, including the `http://<IP-ADDRESS>:8000` that Bigcapital's Docker guide ends with, so the field's hint, the setup note and a tip explain the https options:
  - put Bigcapital behind a reverse proxy, or
  - on a tailnet, run `tailscale serve` and use its `https://….ts.net` name.
- The program reads the address from `BIGCAPITAL_URL` and drops a trailing `/api`. Run outside Pill, it also accepts plain `http` to loopback, Tailscale's 100.64.0.0/10 and fd7a:115c:a1e0::/48 ranges, and `.ts.net` names, where WireGuard already encrypts the traffic. Anywhere else it refuses plain `http` before sending anything.
- The key goes in `Authorization: Bearer`, and the optional `BIGCAPITAL_ORGANIZATION_ID` in the `organization-id` header, as Bigcapital's API reference describes.
- Redirects are never followed, so the key is only ever sent to `BIGCAPITAL_URL`.
- Error messages never repeat the key.
- An answer is capped at 64 MiB, and each request times out after 60 s.

## What it was checked against

The stand-in served 22 pages of Bigcapital's API reference:

- the organization
- accounts
- the five reports
- manual journals: list, details, create and publish
- invoices, bills, customers and vendors: list, details, and create where offered

Every route served Bigcapital's own response example where the page gives one. Where a page gives none, it served an object built from the schema's field examples. Four pages document no answer body at all: vendor list and details, and invoice and bill create. For those it answered `null`.

Results:

- **Reads.** Each of the 18 read commands made exactly one request: the right path and query, the key, the organization header, and `Accept: application/json`. Each printed the served JSON unchanged.
- **Trial balance.** The answer keeps the reference's `data.accounts[]` rows with `debit`, `credit`, `balance` and `currency_code`.
- **Drafts.** `journals create` sent `date`, `publish: false` and indexed `entries` with `accountId`, `debit` and `credit`. That covers what `CreateManualJournalDto` requires, and the stand-in refuses a body that lacks a required field.
- **Refused before sending.** No request was made for an unbalanced journal, a `--dry-run`, an invoice marked delivered without `--deliver`, plain http to a public host, or an unknown command (`journals delete`).
- **Server refusals.** A wrong key gave exit 1 with `HTTP 401`, and the key did not appear in any output. A missing organization header gave the stand-in's 400 message.

## Triggers

One poll every 600 s, on the read-only list: `invoices.changed`, `bigcapital invoices list --page-size 50`. It is a `GET`, never a webhook. Invoices are known by `id`, in `data`; `balance`, `due_amount`, `delivered_at` and `updated_at` are watched. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

- **`due_amount` is what a payment moves.** `balance` is what the invoice was for, before any payment (Bigcapital's `SaleInvoice` model: `dueAmount` is the total less what was paid, credited or written off).
- **Names.** Bigcapital's API reference writes them in camelCase (`dueAmount`). Its server answers in snake_case (`due_amount`): `SerializeInterceptor` renames every key, and its code was run on a list to be sure those inside `data` are renamed too. Both were read on its `develop` branch, not on a running instance.
- **The newest 50 by when they were made** (`created_at`, the server's own default). A payment on an older invoice is not seen, and as new invoices come the oldest leave the list, each a `removed` event with only `previous`. The client has no option to sort or filter.
- **It needs a public address, on port 443.** A trigger always runs in the node's own sandbox, whose proxy opens HTTPS on 443 alone and refuses a name that leads to a private address, Tailscale's 100.64.0.0/10 included. So with a `tailscale serve` name, a LAN address or another port every poll fails, and five failures in a row park it. An agent's own call on the machine that keeps the connection is not held so. Run in that sandbox on Linux x86_64 (2026-12-26), it reached a public site, and was refused (`403 Forbidden`) at a name that leads to 100.64.0.1. Not run on a Mac.

## Telemetry

None. The client sends requests to `BIGCAPITAL_URL` only. The wheel's code names no other address, and the stand-in's log showed every request going to the configured `/api`.

## Updates

No self-update command exists. A new version is a re-pin.

## Network

Only the member's own Bigcapital address, which they type in. `permissions.network` cannot name it ahead of time.

## Credentials

The API key is sealed, and Pill gives it to each run as `BIGCAPITAL_API_KEY`. Bigcapital lets the member revoke the key at any time.

## Platforms

macOS and Linux. Windows was not checked.
