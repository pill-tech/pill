# Vanta: audit

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.vanta.com/mcp` (US), `https://mcp.eu.vanta.com/mcp` (EU), `https://mcp.aus.vanta.com/mcp` (Australia): Vanta's own hosted MCP, picked by the profile's region |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE `S256` and dynamic client registration, tokens kept by the hub per profile |
| Category | `security_privacy` / `compliance_audits` |
| Audited | 2026-12-18, against Vanta's MCP documentation (https://developer.vanta.com/docs/vanta-mcp) and the live servers |

## Why the hosted server

Vanta's earlier open-source local server (`VantaInc/vanta-mcp-server`, MIT,
npm `@vantasdk/vanta-mcp-server`) is archived, and its README now opens with
"Deprecated" and points to the hosted server. It also signed in with an
OAuth client ID and secret written to a file, where the hosted server signs
in as the member. The hosted server is the one Vanta maintains, so Pill uses
it and badges it as closed source.

## Live checks (2026-12-18)

Each region's server, sent an `initialize` with no token:

| Server | Answer |
|---|---|
| `https://mcp.vanta.com/mcp` | `401`, `WWW-Authenticate: Bearer error="invalid_token", error_description="Missing Authorization header", scope="mcp-api.all:write", resource_metadata="https://mcp.vanta.com/.well-known/oauth-protected-resource"` |
| `https://mcp.eu.vanta.com/mcp` | `401`, the same challenge naming `https://mcp.eu.vanta.com/.well-known/oauth-protected-resource` |
| `https://mcp.aus.vanta.com/mcp` | `401`, the same challenge naming `https://mcp.aus.vanta.com/.well-known/oauth-protected-resource` |

- **Protected resource metadata (RFC 9728).** Each region's root document
  names its own origin as `resource` (`https://mcp.vanta.com`,
  `https://mcp.eu.vanta.com`, `https://mcp.aus.vanta.com`) and one
  authorization server, `https://api.vanta.com/mcp`, with
  `scopes_supported: ["mcp-api.all:write"]`. The challenge points at that
  root document, on the server's own origin, so the origin is accepted as
  the resource.
- **Authorization server (RFC 8414).**
  `https://api.vanta.com/.well-known/oauth-authorization-server/mcp`
  answers `200` with `issuer: https://api.vanta.com/mcp` (exactly the one
  asked for), `authorization_endpoint` and `token_endpoint` on
  `api.vanta.com`, `registration_endpoint:
  https://api.vanta.com/oauth/register`, `code_challenge_methods_supported:
  ["S256"]`, `response_types_supported: ["code"]` and
  `token_endpoint_auth_methods_supported: ["none"]` (a public PKCE client).
  Every region uses this one authorization server.

## Access levels

- **One scope.** Vanta offers a single scope, `mcp-api.all:write`, and its
  documentation says there is no read-only mode: non-admin users get the
  same tools minus a small set Vanta keeps for admins, and each user can
  read and change only what their Vanta role allows.
- **Read-only** (`capability_tiers` `read_only`) is held by Pill alone:
  `read_only_enforcement: tool_annotations` offers only tools the server
  marks `readOnlyHint: true` and never `destructiveHint: true`, and refuses
  any other call. If Vanta marks none, a Read-only grant shows no tools
  rather than guessing.
- **Standard** offers every tool the signed-in role sees, and an agent can
  change whatever that role can: Editors and Collaborators can change
  things, not only Admins. The setup tip and the safety notes say so, and
  point to a view-only Vanta role to keep Vanta itself to reading.

## Runtime review

- **Data leaves the workspace.** Every call goes to Vanta's servers;
  `agent_hints.safety_notes` say so, and the tier badge marks it closed
  source.
- **Network.** The three regional MCP hosts and `api.vanta.com` (sign-in
  and tokens) only.
- **No program, no triggers yet.** A remote MCP runs nothing on a machine.
- **Tokens.** Vanta's refresh tokens are single use, with a short grace
  window for a retry; the hub keeps one sign-in per profile.

## Triggers

None yet. The hosted server has a `tests` tool: Vanta's own plugin calls it by that name for tests with the status `NEEDS_ATTENTION` ([`VantaInc/vanta-mcp-plugin`](https://github.com/VantaInc/vanta-mcp-plugin), read 2026-12-26). Nothing public says how the hosted tool pages or filters, or what its answer looks like: its description names only `testId`, and the arguments and answers known (`statusFilter`, `pageSize`, `results.data`) are those of Vanta's REST API and its archived local server. A first page taken for the whole list would tell of tests that came and went.

To add one, with a signed-in account: read `tests` and `listTests` in `tools/list` for their arguments and `readOnlyHint`, and call `tests` once for its answer.

## What a live end-to-end test needs

The sign-in and every tool need a Vanta customer account. The checks above
cover the server's discovery and sign-in metadata only; the tool list and
its read-only marks have not been seen yet.

## Re-audit

Re-check the three server addresses, their metadata and Vanta's scope list
when Vanta changes its MCP documentation, and recheck the tool annotations
once a signed-in tool list has been read. A hosted server has no version
for the daily advisory audit to pin.
