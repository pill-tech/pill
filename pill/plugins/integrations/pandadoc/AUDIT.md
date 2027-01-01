# Audit: PandaDoc (`dev.pill.pandadoc`)

Audited 2026-12-23; how Pill checks a send, 2026-12-26; signed in, 2027-01-01. The live checks of 2026-12-23 used no PandaDoc account. Those of 2027-01-01 used a Free test workspace in the Global region (`mcp.pandadoc.com`), on an isolated hub, with made-up content: no document was sent, and Europe was not signed in to.

## Upstream and provenance

| | |
|---|---|
| Server | PandaDoc MCP, PandaDoc's own hosted MCP server |
| Address | `https://{region.mcp}/v1/mcp` (Streamable HTTP): `mcp.pandadoc.com` (Global) or `mcp.pandadoc.eu` (Europe) |
| Publisher | PandaDoc, Inc. |
| Documentation | https://www.pandadoc.com/mcp/, https://github.com/PandaDoc/mcp-server-guide and https://developers.pandadoc.com/docs/how-to-use-the-pandadoc-mcp-server (each HTTP 200) |
| Plans | Every PandaDoc plan, including Free, within the plan's document limits. Sending needs a verified email address. |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by PandaDoc |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |
| Icon | PandaDoc's own mark and green, from the logo on pandadoc.com, on a rounded tile, the letters drawn larger to read at small sizes |

## Live checks (2026-12-23 UTC)

For both regions:

- `POST /v1/mcp` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.pandadoc.com/.well-known/oauth-protected-resource/v1/mcp"`. The metadata is on the server's own origin.
- **RFC 9728** `GET /.well-known/oauth-protected-resource/v1/mcp` returns **HTTP 200**: `resource` `https://mcp.pandadoc.com/v1/mcp` (the server's address exactly), `authorization_servers` `["https://app.pandadoc.com/"]`, `scopes_supported` `["read", "write", "documents:read", "documents:edit", "documents:send"]`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `GET https://app.pandadoc.com/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://app.pandadoc.com/` (the one asked for, exactly), `authorization_endpoint` `/oauth2/authorize`, `token_endpoint` `/oauth2/access_token`, `registration_endpoint` `/oauth2/register/`, `grant_types_supported` `["authorization_code", "refresh_token"]`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_basic", "client_secret_post", "none"]`, `client_id_metadata_document_supported` `true`, and the same five scopes.
- **RFC 7591** `POST /oauth2/register/` with a loopback redirect and `token_endpoint_auth_method: "none"` returns **HTTP 201**.

| Region option | MCP server | Issuer and sign-in endpoints |
|---|---|---|
| `us` (default) | `mcp.pandadoc.com`: 401 + RFC 9728 (HTTP 200) | `https://app.pandadoc.com/`: RFC 8414 (HTTP 200), registration (HTTP 201) |
| `eu` | `mcp.pandadoc.eu`: 401 + RFC 9728 (HTTP 200), `resource` `https://mcp.pandadoc.eu/v1/mcp` | `https://app.pandadoc.eu/`: RFC 8414 (HTTP 200), registration (HTTP 201) |

`permissions.network` lists all four hosts. The `region` select fills `runtime.remote_mcp_url` only from its own options' `vars`, so no other host can be reached. PandaDoc keeps the regions apart: an account signs in, and its documents are returned, only in its own region.

## Signed-in checks (2027-01-01 UTC)

- **Consent.** For Standard, PandaDoc's screen asks, word for word:
  - "Read your documents, templates, contacts and workspace data"
  - "Create and edit content, and manage workspace users, settings and payments"
  - "Send documents and forms, and manage approvals and payments"
- **`tools/list`.** 51 tools for Standard, 48 for Read-only. `documents_list`, `documents_details_get` and `documents_content_get` are marked `readOnlyHint: true, destructiveHint: false`; `documents_send` is marked `readOnlyHint: false, destructiveHint: true`. The 48 are more than the 31 tools PandaDoc's pages call reads (`crates/hub/src/integrations/preflight/hosted/reads.rs`), and how each is marked was not recorded: some may be writes, which Pill's own `readOnlyHint` check would hide.
- **A write with a Read-only token.** `documents_delete`, called straight on the server with a made-up document ID, was refused: HTTP 200, with the JSON-RPC `result` `isError: true` and "Authorization failed for tool 'documents_delete': not found or not authorized". The message names the tool, which points to the permission, but it also says "not found", and the same call was not made with a Standard token to compare.
- **Disconnecting.** With Pill disconnected in PandaDoc (Settings, Authorized apps), the Standard and the Read-only token each got **HTTP 401** on `initialize`.
- **Inputs.** The two reads before a send take no property but these (`additionalProperties: false`). `documents_details_get` requires `document_id` (a string, `format: "pd-shortuuid"`); `documents_content_get` requires `document_id` and `content_format` (`"plaintext"` or `"markdown"`).
- **Answers.** Both reads give `{content: [{type: "text", text: "<JSON>"}], isError: false, structuredContent: {...}}`, with no `_meta`.
  - `documents_details_get`: `structuredContent` is the document itself, under no wrapper, with 34 fields. A send is checked against three: `id` (the one asked for), `content_date_modified`, and `recipients`, each with `email`, `recipient_type` (`"signer"`), `signing_order` (`null`), `delivery_methods` (`{sms: false, email: true}`) and `phone` (`""`).
    - A recipient also has a `type`, which is checked too: one that is neither `recipient` nor `contact` is refused as a contact group. It was a text, but its value was not recorded. The rest of a recipient (`id`, `contact_id`, `roles`, `redirect`, `shared_link` and others) is not checked.
    - Among the fields Pill does not look at are `fields` (each with a `value` and `is_filled`), `pricing`, `grand_total` and `hidden_blocks_sending`.
  - `documents_content_get`, as Markdown: `structuredContent` is `{format: "markdown", body, etag: null}`, and the text block's JSON is `{format: "markdown", content, etag: null}`. `body` and `content` are the same text once normalized.

## Sign-in

`remote_mcp_oauth` with `registration` left at `auto`: the server offers dynamic client registration, so the hub registers a public PKCE client with a loopback redirect. No client ID, secret or API key is asked of the member. The hub keeps each profile's tokens (`oauth_token_set`). PandaDoc ties each sign-in to one user and the one workspace open in the browser when access is allowed, within that user's own role; the Region hint and the setup steps say so. A workspace admin can turn the connection off in PandaDoc.

## Access levels

PandaDoc documents what each scope allows: `read` and `documents:read` view the account, documents and templates; `write` and `documents:edit` create and edit them; `documents:send` sends for signature and sends reminders. So each level asks for its own scopes:

- **Read-only** asks for `["read", "documents:read"]` with `read_only_enforcement: "both"`: the hub asks for those alone, refuses a token answer that names a wider grant, and also lists and calls only tools PandaDoc marks `readOnlyHint: true` (never `destructiveHint: true`). `require_granted_scope` is left off, so a token answer that leaves `scope` out is taken as granting what was asked for; the tool-annotation check applies either way. PandaDoc's server refused a write sent straight to it with a Read-only token (Signed-in checks, above).
- **Standard** asks for `["read", "write", "documents:read", "documents:edit", "documents:send"]`. It can send legally binding signature requests to people outside the workspace, so the safety notes tell agents to show the document, recipients and message and get the member's explicit approval before sending, and to confirm reminders, status changes, recipient changes, archiving, deletions, a changed approval workflow, and replaced quote lines or template roles (`agent_hints.safety_notes`). Pill holds a send, a reminder, a change of recipients and every other write until the member approves a pre-flight (`crates/hub/src/integrations/preflight/hosted.rs`), and reads the document (`documents_details_get`) before a send to check its recipients, who signs and who is copied, their order and when its content last changed against it. A contact given by id is looked up by the signer's email (`contacts_list`); a contact group is refused, with an email of its own or without, and so is an approver, whom an approval cannot say. A recipient who is texted the document too is named with their number. The document's text is checked too ("What a send is checked against", below). Nothing follows a sent document's signing, so its outward action stays open. Reads and new drafts pass. A workspace or role whose Approvals is anything but "Accept everything" can ask before a call.
- No `admin` level.

## What a send is checked against

`documents_send` goes out only on an approval that pins one Deliverable at an explicit, committed `revision`. Before the approval is used, over the member's own signed-in session and with no other address fetched, the hub:

1. reads `documents_details_get`: recipients, signing order, and `content_date_modified`, which the approval names. An answer whose `id` or `document_id` is another document's refuses the send;
2. reads `documents_content_get` with `content_format: "markdown"`, and hashes the text (SHA-256, with line ends as `\n` and none after the last line). An answer that is empty, is not text alone, holds two different texts, is of another document or version, or carries any field Pill does not know, whatever it says and wherever in the answer it stands (it may mean the text is cut short), refuses the send. A field that is `null` says nothing and is passed over, as the `etag` seen so far is; an `etag` with a value refuses the send until one has been seen and understood;
3. reads the pinned revision's own bytes from the hub's store and checks their size and SHA-256 against the revision, never trusting what the revision says of itself. The Deliverable is `text/plain`, of the thread's own project, and not archived, and its file is one the thread may read. Pill picks how to show a file by its extension before its type, so one whose name, or whose path on a machine, ends in any extension but `.txt` is refused as well (`NDA.md` would open as a drawn preview, which leaves text out). Its text, hashed the same way, must be the document's. Where the Deliverable is itself a provider's document, it must be this PandaDoc document.

A Deliverable renamed, given another revision or changed in any other way after the member was last asked refuses the send, whether that was before the yes or after it: ask again. So the member is shown the document's Markdown as plain source, not as a drawn preview, and approves the very text that is compared.

What this cannot do:

- **Documents without text.** An uploaded or scanned PDF that `documents_content_get` gives no text for is refused, never sent unchecked. A PDF Deliverable is refused too: send such a document from PandaDoc.
- **An edit in between.** `documents_send` takes no version to send, so an edit made in PandaDoc between Pill's read and PandaDoc's send goes out unseen.
- **Only what the text says.** Pictures, layout, and whatever else PandaDoc leaves out of that text are not compared. Pricing tables are in the text: an item's name and its price were both there (2027-01-01). Whether the values filled into a document's fields are has not been verified: the test draft's one field, a signer's, could not be filled while editing. `documents_details_get`, which Pill already reads before a send, gives each field's `value` and `is_filled`, so it may be a way to check them; Pill does not look at them today. Filling a draft's fields needs no approval.
- **Characters that draw nothing.** An invisible character, or one that turns the direction of a text, is compared like any other. How Pill's text view shows one has not been verified.
- **PandaDoc's word.** PandaDoc prepares the text itself, and its API can answer that it is not ready yet. Pill cannot tell a text that lags behind a recent edit from the current one.

Both reads' inputs and answers are as seen signed in (Signed-in checks, above), and the hub's tests hold its parser to those shapes (`crates/hub/src/integrations/preflight/hosted/tests.rs`). Were they to change, what happens depends on the read. In `documents_content_get`, any field Pill does not know refuses the send. In `documents_details_get`, a field Pill needs that is missing or unreadable refuses it (the recipients, their emails, who signs, or when the content last changed), but a field Pill does not know is ignored, and so is a missing `id`. `documents_send` itself has not been called live.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls PandaDoc itself. No program runs on any node, and nothing listens.
- **Data.** Documents, recipients and messages go through PandaDoc's servers, as they would from PandaDoc's own apps. A `tips` entry and the first safety note say so. PandaDoc says some tools (those that need its AI features turned on) use OpenAI's models under a zero data retention agreement; a workspace admin turns those features on in PandaDoc.
- **Tools.** PandaDoc publishes the full list, with what each one reads or changes, at https://developers.pandadoc.com/docs/mcp-tools. Which ones an account sees depends on its plan, role and workspace settings.
- **Webhooks.** None: nothing public listens. Triggers are the hub's own calls (Triggers, below).
- **Telemetry.** None of Pill's. The hub only calls the hosts above.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Open-source alternatives considered

Pill prefers an audited open-source tool over a hosted server. Each one found signs in with a PandaDoc API key, which has no read-only scope to ask for:

- **PandaDoc's own MCP bundle** (`PandaDoc/pandadoc-mcpb`, MIT) is a wrapper that sends an API key to another PandaDoc hosted server, so it is no more open.
- **Servosity's PandaDoc CLI** (`servosity/msp-skills`, Go) and **Mindstone's PandaDoc MCP server** (`@mindstone/mcp-server-pandadoc`, FSL-1.1-MIT, which is source-available) are community wrappers of the REST API.

PandaDoc's hosted server signs in with one click, keeps no long-lived key, and splits reading, editing and sending into separate scopes. It is the safer choice.

## Triggers

Read from PandaDoc's own MCP pages (https://developers.pandadoc.com/docs/mcp-tools), its public plugin (https://github.com/PandaDoc/mcp-server-guide) and its REST reference (`GET /public/v1/documents`), 2026-12-26. `documents_list` was called signed in on 2027-01-01, with `count: 5` and the same sort.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `documents.status_changed` | `documents_list` `{count: 100, sort_by: "date_status_changed", sort_order: "desc"}` | 120 s | `results`, by `id`: `status` |

- **What is proven how.** The tool (Reads), `count` up to 100, `sort_by` and its default `date_status_changed` are in the pages and the plugin today. `sort_order: "desc"` is from a skill the plugin carried from 2026-12-17 to 2026-12-21 (`b3b171e4`); today's say it is ascending when left out. The signed-in call took both sort arguments and gave a `results` array directly. The other fields are from REST.
- **`added` and `removed`.** The page holds the 100 documents whose status changed last. One that others push out reads as `removed`, and comes back as `added` when its status next changes. Filter on `current.status`.
- **Status names.** A live draft reads `Draft`, not REST's `document.draft`. No other status has been seen: filter with `contains`, case aside, until they have.
- The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`, as it does.

## Re-audit

Still to check:

- whether `documents_content_get` gives the values filled into fields, by the sender or by default, and whether `fields[].value` and `fields[].is_filled` in `documents_details_get` do;
- a write refused with a Read-only token that a Standard token is allowed, on a document made for the test, and how each of the 48 Read-only tools is marked;
- what a non-null `etag` means, if `documents_content_get` ever gives one;
- one approved `documents_send`, live, of a text document. Record the recipient as `documents_details_get` gives it before the send, above all the exact `recipients[].type`, then `id`, `contact_id`, `roles`, `redirect` and `shared_link`. If `type` is neither `recipient` nor `contact`, Pill refuses every send as one to a contact group. Put the value in the hub's test, which assumes `recipient`;
- both regions' RFC 9728/8414 metadata and scopes, when PandaDoc changes its MCP documentation.
