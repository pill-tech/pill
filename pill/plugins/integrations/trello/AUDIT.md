# Audit: Trello (`dev.pill.trello`)

Audited 2026-12-23 against Trello's hosted MCP server and Atlassian's documentation. Every check ran signed out of Trello.

| | |
|---|---|
| Server | Atlassian's own hosted MCP server for Trello, Streamable HTTP |
| Address | `https://mcp.trello.com/v1` |
| Documentation | https://support.atlassian.com/trello/docs/connect-trello-to-ai-assistants-with-trello-mcp/ (the manifest's `setup_url`), https://github.com/atlassian/trello-mcp-server |
| Tier | `official_remote_mcp` |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Atlassian |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `projects_tasks` |

This server reaches Trello alone. Jira and Confluence are separate built-ins.

## Live checks (2026-12-23 UTC)

- `POST /v1` (`initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.trello.com/.well-known/oauth-protected-resource/v1"`.
- **RFC 9728** at that address: **HTTP 200**, `resource` `https://mcp.trello.com/v1` (the server's address exactly), one authorization server on `https://auth.atlassian.com`, and the twelve scopes below.
- **RFC 8414** `https://auth.atlassian.com/.well-known/oauth-authorization-server/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3`: **HTTP 200**, the `issuer` named, authorize and token endpoints on the same host, a `registration_endpoint`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` including `none`, grants including `refresh_token`.
- **Registration** (RFC 7591, a public client): **HTTP 201** with `token_endpoint_auth_method` `none`, both for a loopback redirect and for an `https://` one. No `redirect_uri` is pinned.

## Sign-in and levels

`remote_mcp_oauth` with `registration: "dcr"`, PKCE `S256`, one token set per profile. The member picks one or more Trello workspaces on the consent page.

| Level | Scopes |
|---|---|
| Read-only | `offline_access`, `read:me`, `read:account`, `read:board:trello`, `read:organization:trello`, `read:member:trello`, `read:member.inbox:trello`, `read:member.planner:trello` |
| Standard | the same, with `write:board:trello`, `write:organization:trello`, `write:member.inbox:trello`, `write:member.planner:trello` |

**Read-only is held by scopes** (`read_only_enforcement: "oauth_scopes"`): a Read-only profile never asks for a `write:` scope. `offline_access` keeps the sign-in going and grants no change. Trello also applies the member's own permissions.

## Tools

Trello's tools come in pairs, one that reads and one that writes, for boards, lists, cards, checklists, Inbox and Planner, with search and member lookups beside them. Atlassian documents that none deletes for good: boards, lists and cards are archived. A write tool can change who sees a board, so the safety notes ask agents to confirm that, and any comment, bulk edit or archiving.

## Checks

- **Data leaves the workspace.** Every call goes to Atlassian; a tip and the first safety note say so.
- **Network.** `mcp.trello.com` is the server, `auth.atlassian.com` the sign-in.
- **No program, no listener, no webhooks.** What Pill polls is under Triggers.

## Triggers

Read from Atlassian's own `trello-use` skill (https://github.com/atlassian/trello-mcp-server, `e50668d`), 2026-12-26. Not yet run against a live account.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `list.cards_changed` | `trelloReadCard` `{action: "list_by_list", listId, limit: 50}` | 120 s | `cards`, told apart by `id` |

- **What is documented.** The tool, the action, `listId`, and that a list's id is an ARI.
- **What is not.** The answer's shape: `{cards: [...], pageInfo}` is the tool's own description in a third-party catalog's capture of the server's live `tools/list` (docs.composio.dev, read 2026-12-26). A card's other fields are not named there, so none is watched and none can be filtered on.
- **The first 50 cards**, the most one page holds. `limit` (1 to 50, 25 when left out) is named in the capture alone, not in Atlassian's skill. Trello adds a card at the bottom unless told otherwise, so in a list of more than 50 a new one is missed, and one pushed past the 50th reads as gone.
- **Left out.** New comments on a card: Atlassian's skill calls that action gated, and the skill and the capture name its card argument differently.
- **Read-only.** The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`. That list was not read: if it is not marked so, the trigger calls nothing and says so.

## Not checked

No Trello account was signed in, so the signed-in tool list and a refused write on a Read-only profile are still to be confirmed.

## Re-audit

Re-read both metadata documents and Atlassian's guide when they change. The authorization server's address holds an id of its own; the hub finds it from the server's metadata each time, so nothing here pins it.
