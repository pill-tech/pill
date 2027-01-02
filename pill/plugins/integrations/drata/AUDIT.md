# Drata: audit

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.drata.com/mcp/` (US), `https://mcp-euc1.drata.com/mcp/` (EU), `https://mcp-apse2.drata.com/mcp/` (APAC): Drata's own hosted MCP, picked by the profile's region |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE `S256` and dynamic client registration, tokens kept by the hub per profile |
| Category | `security_privacy` / `compliance_audits` |
| Offered | not yet: held back on every hub (`HIDDEN_BUILT_IN_INTEGRATIONS`) until a live sign-in has shown the token's `iss` and `aud`, a return with no `iss`, `readOnlyHint` on its tools and one renewal: see [What a live end-to-end test needs](#what-a-live-end-to-end-test-needs) |
| Audited | 2027-01-01, against Drata's MCP guide (https://help.drata.com/en/articles/13379899-drata-mcp-setup-usage-guide) and the live servers, signed out |

**Not seen yet: a signed-in account.** No token of Drata's and no tool list
has been read. What a sign-in still has to show is under
[What a live end-to-end test needs](#what-a-live-end-to-end-test-needs).

## Live checks (2027-01-01)

The three regions answer alike, each on its own hosts:

| | US | EU | APAC |
|---|---|---|---|
| Server | `mcp.drata.com` | `mcp-euc1.drata.com` | `mcp-apse2.drata.com` |
| Audience its sign-in asks for | `https://mcp-us.drata.com` | `https://mcp-eu.drata.com` | `https://mcp-apac.drata.com` |
| Issuer of the sign-in server behind it | `https://drata-prod.us.auth0.com/` | `https://drata-prod.eu.auth0.com/` | `https://drata-prod.au.auth0.com/` |

- **The address ends in a slash.** `POST /mcp` answers `307` to `/mcp/`, and
  the hub follows no redirect, so the manifest names `/mcp/`, as Drata's
  guide does.
- **Challenge.** `POST /mcp/` with no token answers `401` with
  `WWW-Authenticate: Bearer realm="drata-mcp"`: no `resource_metadata`, so
  the hub reads the well-known addresses.
- **Protected resource metadata (RFC 9728).** The address for the path is
  `404`; the root document names the server's origin as `resource`
  (`https://mcp.drata.com`) and one authorization server,
  `https://mcp.drata.com/auth0-proxy`.
- **Authorization server (RFC 8414).** Both well-known addresses with the
  issuer's path last are `404`;
  `https://mcp.drata.com/auth0-proxy/.well-known/openid-configuration`
  answers with `issuer: https://mcp.drata.com/auth0-proxy` (exactly the one
  asked for), `authorization_endpoint` under that issuer, `token_endpoint`,
  `registration_endpoint` and `revocation_endpoint` on
  `drata-prod.us.auth0.com`, and `S256`.
- **Registration (RFC 7591).** Each region registered a public client
  (`201`, `token_endpoint_auth_method: none`).
- **The audience.** Each region's `/auth0-proxy/authorize` answers `302` to
  its Auth0 host's `/authorize` with `audience` set to the one in the table,
  whatever `resource` was asked for.
- **The issuer.** Each Auth0 host's own
  `/.well-known/openid-configuration` names the issuer in the table, with its
  trailing slash.
- **No `iss` on the way back (RFC 9207).** No metadata offers
  `authorization_response_iss_parameter_supported`. Sent on with
  `prompt=none`, Auth0 came back with `error=login_required` and `state`
  alone in every region, and no `iss`. A successful return has not been seen.

## Why `sibling_audiences`

The metadata names a proxy on the server's own host as the issuer, while
Auth0 mints the tokens: a token is for `https://mcp-us.drata.com` and is
issued by `https://drata-prod.us.auth0.com/`, and neither is the server's
address or the discovered issuer. So the manifest lists one entry for each
region: that server alone, that region's audience alone, and that region's
Auth0 issuer, matched byte for byte. One region's audience or issuer never
counts at another's. `token_audiences` stays out: it would let an audience
count at all three servers.

## Access levels

- **Two things decide what a sign-in can do**, and Drata takes what both
  allow: the permissions a Drata admin picked under Settings, MCP OAuth
  Configuration, and the signed-in user's role. Without that configuration no
  one in the company can sign in. Permissions added later need a new sign-in.
  Drata's guide has the admin set an expiration date on it and does not say
  what happens then, so the setup step names the date as the first thing to
  check if sign-in stops working.
- **Every permission is asked for at every level.** The proxy replaces the
  scopes asked for with all 59 it offers, so scopes can't hold Read-only.
- **Read-only** (`capability_tiers` `read_only`) is held by Pill alone:
  `read_only_enforcement: tool_annotations` offers only tools the server
  marks `readOnlyHint: true` and never `destructiveHint: true`, and refuses
  any other call. If Drata marks none, a Read-only grant shows no tools
  rather than guessing.
- **Drata's read-only roles** hold it at Drata too: its guide says Read-only
  Admin, Read-only Control Manager and the like see what the full role sees
  and cannot use a create, update or delete permission. The setup tip points
  to them.
- **Standard** offers every tool the sign-in gets. Drata's permissions include
  creating, changing and deleting risks, evidence and vendors, and changing
  controls and personnel; the safety notes ask for the member's word first.

## Runtime review

- **Data leaves the workspace.** Every call goes to Drata's servers;
  `agent_hints.safety_notes` say so, and the tier badge marks it closed
  source.
- **Network.** For each region its MCP host, its audience's host and its one
  Auth0 host, each written out: never `*.auth0.com`, where anyone can have a
  tenant. The browser also passes through Drata's own sign-in pages, which
  the hub never calls.
- **No program.** A remote MCP runs nothing on a machine.
- **Tokens.** The hub keeps one sign-in per profile. The audience list is kept
  with it and checked again at every renewal, so a change to it in the
  manifest counts from the next sign-in.

## Triggers

None, on purpose: `triggers_policy: "none"`, `triggers_none_reason: "no_upstream_read_api"`, the nearest of the reasons there are. Looked at on 2027-01-01.

- **No tool to poll is documented.** Drata's guide gives permissions and example prompts, never a tool's name, its arguments or its answer, and the tool list needs a sign-in. This integration reaches the MCP server alone.
- Look again once a signed-in `tools/list` has been read: failing monitoring tests and expired evidence are the two worth watching.

## What a live end-to-end test needs

A Drata account, in each region if possible, whose admin has set up MCP OAuth
Configuration. It has to show:

1. The access token is a JWT whose `iss` is the table's issuer byte for byte,
   and whose `aud` holds the table's audience. Anything else is refused at
   Connect, and nothing is kept.
2. The return that carries the code has no `iss`. The metadata's issuer is the
   proxy, so one naming Auth0 would be refused.
3. `tools/list` answers, and which tools carry `readOnlyHint`.
4. One renewal goes through.

It is run on a review hub kept apart: `PILL_HUB_REVIEW_INTEGRATIONS=drata`
lets that hub connect Drata while it is held back, by command, as the app
still draws nothing of it. Once all four are seen, take its line out of
`HIDDEN_BUILT_IN_INTEGRATIONS` and the app's `HIDDEN_CATALOG_IDS`.

## Re-audit

Re-check the three server addresses, their metadata, the audience each
`/auth0-proxy/authorize` asks for and each Auth0 issuer when Drata changes its
MCP guide, and recheck the tool annotations once a signed-in tool list has been
read. A hosted server has no version for the daily advisory audit to pin.
