// Pictures of a custom plugin's technical details, shut and open (itm_01MARMZEM03SZF823NJTR9SYJH; before it
// itm_01M9YQ9F83S8M278M478X1R6JT, N1 and M1, and itm_01MAQ6RNZBWMRJPTDRY3C134K0): Add custom plugin's check, the plugin's
// page in test, Approve's confirm, each as it stands and then with "Technical details" open; the page and the confirm
// where the plugin's machine cannot hold a call from elsewhere, or is not heard from; and a plugin whose connection
// outlived the hub's plugins file (Review 2 m3). Then an approved, connected plugin's "Other machines and sandboxes"
// switch (waves/active #25724, default on since #26009): on by default with its machine's sandbox gate open, off as its
// owner turns it, Allow's confirm to turn it on again, on while its machine cannot hold a call from elsewhere
// (g-host-on-shut-cannot: the caption says why, the switch can still be turned off), and off with the gate shut either
// way. Then a plugin kept to its machine (an MCP server, `local_host_only`: on, its "Not sandboxed" line, and its
// machine gone, m4), plugins in test whose browser sign-ins are the ones to look at (`i-`: hosted, two ways in, an address
// with a setup choice in it, the longest a manifest may write), and a hosted one (`remote_mcp`: "Hosted server, all
// machines", no switch, r1). For the UI quality gate's screenshot pack: desktop (1440x900, a mouse), tablet (834x1194, a
// finger) and phone (390x844, a finger), in Ink and Paper, each `plugin-<state>-<viewport>-<theme>.png` in one folder (by
// default test/shots-out/26009, beside integrations-proxy-default-shots.mjs's). `SHOTS_VIEWS` and `SHOTS_PARTS` (walk,
// shut, host, signins, kinds, uses, installs), comma-separated, take some of them alone. Not a test: it says what it could not reach and goes
// on. It exits 1 at its end if there was any, if anything technical stands unfolded, if the facts on calls from other
// machines are not as they should be, or if opening the details moves the line pressed or a confirm's buttons.
//
//   CHROME=… node test/custom-plugin-runs-shots.mjs [folder]
//
// The demo's stand-in node reads no plugin files, so `integration.plugin_check`, `.plugin_add` and `.plugin_approve`
// are answered in the page, as the hub answers them for the template plugin (`plugins/template-integration`), and the
// hub's own `integration.catalog` answer is given the plugins the owner would see, and its machine's word on its sandbox
// as the pass asks (`sessionStorage.__cpGate`: open, cannot, unknown, offline). The approved plugin's connection, and the switch's
// write, are the real hub's, as is everything else.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { NOT_HELD, PINNED_INSTALLS, SHUT, factsMisread, installsMisread, linesMisread } from "./plugin-ask-world.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");

const root = resolve(process.argv[2] ?? resolve(dirname(fileURLToPath(import.meta.url)), "shots-out/26009"));
const out = root;
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];
/** What was reached and is wrong. */
const failed = [];

const HASH = "sha256:3f0c9a1e5b7d2c48a6e1f09b8d73c5a2e4f6b1d8c0a9e7f3b5d2c1a0e9f8d7c6";
/** What the hub answers for the template plugin, as `execution` (PluginExecution). */
const EXECUTION = {
  mode: "cli",
  command: "example",
  args: ["--no-color"],
  env_overrides: { DO_NOT_TRACK: "1", EXAMPLE_NO_UPDATE_CHECK: "1", EXAMPLE_TELEMETRY: "off" },
  // A way in's own, drawn with their values as "Variables, work".
  provider_env_overrides: { work: { EXAMPLE_API_HOST: "api.work.example.com", EXAMPLE_ORG_MODE: "true" } },
  proxy_allowed: true,
  network_hosts: ["api.example.com"],
  // What a call from elsewhere is allowed beyond its sandbox's own: two ports of its own, two a profile gives.
  exec_helpers: ["printenv", "trivy"],
  egress_ports: [
    { port: 993, security: "tls" },
    { port: 587, security: "smtp_starttls" },
    { port_field: "imap_port", default_ports: [993], security: "tls" },
    { port_field: "smtp_port", default_ports: [587], security: "smtp_starttls" },
  ],
  install: {
    strategy: "github_release",
    version: "1.4.2",
    downloads: [
      { platform: "darwin_arm64", url: "https://github.com/example/example-cli/releases/download/v1.4.2/example_1.4.2_darwin_arm64.tar.gz", sha256: "0".repeat(64) },
      { platform: "linux_arm64", url: "https://github.com/example/example-cli/releases/download/v1.4.2/example_1.4.2_linux_arm64.tar.gz", sha256: "0".repeat(64) },
      { platform: "linux_x86_64", url: "https://github.com/example/example-cli/releases/download/v1.4.2/example_1.4.2_linux_x86_64.tar.gz", sha256: "0".repeat(64) },
    ],
  },
  triggers: [{ id: "deploys.failed", name: "Deploy failed", kind: "poll", args: ["deploys", "list", "--status", "failed", "--after={cursor}", "--json"], every_secs: 60 }],
  setup: [
    { step: "login", provider: "work", args: ["auth", "login", "--web"] },
    { step: "test", provider: "work", args: ["auth", "status", "--json"] },
    { step: "logout", provider: "work", args: ["auth", "logout"] },
  ],
  seed_files: ["config/settings.json"],
  extra_envs: ["EXAMPLE_API_HOST", "EXAMPLE_CACHE_DIR", "EXAMPLE_CONFIG_DIR", "EXAMPLE_ORG_MODE"],
  secret_envs: ["EXAMPLE_TOKEN"],
  sign_ins: [
    {
      authorize_url: "https://accounts.example.com/oauth2/authorize",
      token_url: "https://api.example.com/oauth2/token",
      extra_params: { access_type: "offline", prompt: "consent" },
      scopes: [{ level: "read_only", scopes: ["deploys.read"] }, { level: "standard", scopes: ["deploys.read", "deploys.write"] }, { level: "admin", scopes: [] }],
      client_id: "{client_id}",
    },
  ],
};

/** The approved plugin: open to other machines by default (#26009), so the switch starts on. */
const SHIPYARD = "com.example.shipyard";
/** An approved MCP server kept to its machine (`local_host_only`), as Dia is: reached from elsewhere, unconfined. */
const DIATOOLS = "com.example.diatools";
/** The same, on a machine that is gone (m4): shut, never "Can use it through a machine that is gone". */
const GONEDESK = "com.example.gonedesk";
/** A tool in test on that machine: no Approve, and its details still say why no other machine may use it (R1-P2-1). */
const GONETEST = "com.example.gonetest";
/** An approved hosted MCP server (`remote_mcp`): the hub calls it for every machine; no switch (r1). */
const RELAYDOCS = "com.example.relaydocs";
const GONE_NODE = "nod_01GONE0000000000000000000";
const LOCAL_MCP = { mode: "stdio_mcp", command: "dia-tools-mcp", args: ["serve"], env_overrides: {}, proxy_allowed: true, local_host_only: true, network_hosts: [], install: { strategy: "system_binary", downloads: [], constraints: [] }, triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [] };
const HOSTED_MCP = { mode: "remote_mcp", remote_mcp_url: "https://mcp.relaydocs.example/mcp", args: [], env_overrides: {}, proxy_allowed: true, local_host_only: false, network_hosts: [], install: { strategy: "remote_mcp", downloads: [], constraints: [] }, triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [], sign_ins: [{ hosted: true, extra_params: { token_access_type: "offline" }, scopes: [{ level: "read_only", scopes: ["account_info.read", "file_requests.read", "files.content.read", "files.metadata.read", "sharing.read"] }, { level: "standard", scopes: ["account_info.read", "file_requests.read", "file_requests.write", "files.content.read", "files.content.write", "files.metadata.read", "files.metadata.write", "sharing.read", "sharing.write"] }], registration: "dcr", redirect_uri: "http://127.0.0.1:51136/callback", read_only_enforcement: "both", require_granted_scope: true, token_audiences: ["https://identity.relaydocs.example/resources"] }] };

/**
 * Plugins in test whose sign-ins are the ones to look at before Approve (waves/active #59788, M4): a hosted server's, two
 * ways in (shaped as the built-in Emails' are), an address whose host is a setup choice, and the longest a manifest may
 * be: 8 parameters of 32-character names and 64-character values.
 */
const RELAYNOTES = "com.example.relaynotes";
const MAILROOM = "com.example.mailroom";
const REGIONDESK = "com.example.regiondesk";
const LONGFORM = "com.example.longform";
/** Hosted, at an address a region fills in; and at each company's own. Both sign in elsewhere too (itm_01MAS6EYAC467GECEYCXX9KKEQ). */
const REGIONBOOKS = "com.example.regionbooks";
const STAFFDESK = "com.example.staffdesk";
/** Hosted on the member's own server, whose port is given; signed in to with a key, so it has no sign-in facts. */
const LOGHOUSE = "com.example.loghouse";
/** Signed in with a device code by its machine: it opens no address of the manifest's, and calls three. */
const DEVICEDECK = "com.example.devicedeck";
/**
 * A Mac's own, with files outside its folders and what macOS has to permit, so its triggers run outside the sandbox
 * (itm_01MB00TYSCGKXF821RDPYJYA4J): in test, and the same approved and connected.
 */
const NOTEDESK = "com.example.notedesk";
const NOTEDESK_OK = "com.example.notedeskok";
/** Python packages uv installs, in test: one that pins the Python it is installed on (`install.python`), one that does not. */
const PYDESK = "com.example.pydesk";
const PYDESK_PLAIN = "com.example.pydeskplain";
const UV = { ...EXECUTION, command: "pydesk", install: { strategy: "uv", package: "pydesk-cli", version: "2.3.0", downloads: [], constraints: ["httpx>=0.27,<1"] } };
const USES = { ...EXECUTION, command: "notedesk", macos_node_only: true, files: ["~/Library/Group Containers/group.com.example.notedesk", "~/Documents/Notedesk"], os_permissions: ["full_disk_access", "calendars"], unconfined: true };
const graph = (...names) => names.map((n) => (n === "offline_access" ? n : `https://graph.microsoft.com/${n}`));
const cliWith = (command, sign_ins) => ({ ...EXECUTION, command, setup: [{ step: "test", args: ["auth", "status", "--json"] }], triggers: [], seed_files: [], extra_envs: ["EXAMPLE_CONFIG_DIR"], sign_ins });
const IN_TEST = [
  [RELAYNOTES, "Relay Notes", "Team notes, for agents.", "mcp", { ...HOSTED_MCP, remote_mcp_url: "https://mcp.relaynotes.example/mcp", sign_ins: [{ ...HOSTED_MCP.sign_ins[0], scopes: [...HOSTED_MCP.sign_ins[0].scopes, { level: "admin", scopes: [] }] }] }],
  [REGIONBOOKS, "Region Books", "Books in your region, for agents.", "mcp", { ...HOSTED_MCP, remote_mcp_url: "https://books.example.{region.tld}/mcp", remote_mcp_values: [{ name: "region.tld", chosen: true, values: ["com", "eu", "com.au", "co.in", "co.jp"] }], sign_ins: [{ ...HOSTED_MCP.sign_ins[0], sign_in_hosts: ["accounts.example.org", "*.example.net"] }] }],
  [LOGHOUSE, "Loghouse", "Your own server's logs, for agents.", "mcp", { ...HOSTED_MCP, remote_mcp_url: "https://{host}:{port}/services/mcp", remote_mcp_values: [{ name: "port", chosen: false, values: ["8089"] }], secret_envs: ["LOGHOUSE_MCP_TOKEN"], sign_ins: [] }],
  [STAFFDESK, "Staffdesk", "Your company's people, for agents.", "mcp", { ...HOSTED_MCP, remote_mcp_url: "https://{subdomain}.staffdesk.example/mcp", sign_ins: [{ ...HOSTED_MCP.sign_ins[0], sign_in_hosts: ["login.staffdesk.example", "accounts.identity.example"] }] }],
  [
    MAILROOM,
    "Mailroom",
    "Mail in Gmail and Outlook, for agents.",
    "cli",
    cliWith("mailroom", [
      {
        provider: "google_oauth",
        authorize_url: "https://accounts.google.com/o/oauth2/v2/auth",
        token_url: "https://oauth2.googleapis.com/token",
        extra_params: { access_type: "offline", prompt: "consent" },
        scopes: [{ level: "read_only", scopes: ["https://www.googleapis.com/auth/gmail.readonly"] }, { level: "standard", scopes: ["https://www.googleapis.com/auth/gmail.modify", "https://www.googleapis.com/auth/gmail.send"] }],
        client_id: "{client_id}",
      },
      {
        provider: "outlook_oauth",
        authorize_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
        token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        extra_params: { prompt: "select_account" },
        scopes: [{ level: "read_only", scopes: graph("Mail.Read", "offline_access") }, { level: "standard", scopes: graph("Mail.ReadWrite", "Mail.Send", "offline_access") }],
        client_id: "{client_id}",
      },
    ]),
  ],
  [
    REGIONDESK,
    "Regiondesk",
    "Chats in your region, for agents.",
    "cli",
    cliWith("regiondesk", [
      {
        authorize_url: "https://accounts.{region.domain}/oauth/v2/auth",
        token_url: "https://accounts.{region.domain}/oauth/v2/token",
        setup_values: [
          { name: "region.domain", chosen: true, values: ["regiondesk.example", "regiondesk.eu.example", "regiondesk.in.example", "regiondesk.au.example"] },
          { name: "client_id", chosen: false, values: ["1000.REGIONDESK"] },
        ],
        extra_params: { access_type: "offline" },
        scopes: [{ scopes: ["chats.read", "messages.read"] }],
        client_id: "{client_id}",
      },
    ]),
  ],
  [
    LONGFORM,
    "Longform",
    "The longest sign-in a manifest may write.",
    "cli",
    cliWith("longform", [
      {
        authorize_url: `https://accounts.longform.example/${"tenant-".repeat(12)}/oauth2/authorize`,
        token_url: `https://tokens.longform.example/${"tenant-".repeat(12)}/oauth2/token`,
        extra_params: Object.fromEntries(Array.from({ length: 8 }, (_, i) => [`p${i}_${"parameter_name_".repeat(3)}`.slice(0, 32), `${i}${"Value-0123456789.".repeat(4)}`.slice(0, 64)])),
        scopes: [{ level: "read_only", scopes: ["read"] }, { level: "standard", scopes: ["read", "write"] }, { level: "admin", scopes: [] }],
        client_id: "{client_id}",
      },
    ]),
  ],
  [
    DEVICEDECK,
    "Devicedeck",
    "Decks on your machines, for agents.",
    "cli",
    cliWith("devicedeck", [
      {
        device_url: "https://api.example.com/oauth/device/code",
        token_url: "https://api.example.com/oauth/token",
        revoke_url: "https://api.example.com/oauth/revoke",
        scopes: [{ scopes: ["decks.read", "decks.write"] }],
        client_id: "devicedeck-cli",
      },
    ]),
  ],
];

const STUB = (node) => `(() => {
  const node = ${J(node)};
  const execution = ${J(EXECUTION)};
  const localMcp = ${J(LOCAL_MCP)};
  const hostedMcp = ${J(HOSTED_MCP)};
  const gate = () => { try { return sessionStorage.getItem("__cpGate") || "open"; } catch { return "open"; } };
  const checked = { kind: "integration_plugin_checked", id: "com.example.weatherdesk", name: "Weatherdesk", plugin_kind: "cli", category: "software_cloud", subcategory: "app_hosting", program: "example", summary: "Deploys and their status, for agents and routines.", file: "/Users/sam/weatherdesk/pill-plugin.json", manifest_sha256: ${J(HASH)}, execution };
  const rows = [
    { id: "com.example.weatherdesk", name: "Weatherdesk", line: "Deploys and their status, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "example", file: "/Users/sam/weatherdesk/pill-plugin.json", node, state: "test", from: "file", levels: ["read_only", "standard", "admin"], level: "admin", manifest_sha256: ${J(HASH)}, execution },
    { id: ${J(SHIPYARD)}, name: "Shipyard", line: "Releases and their rollouts, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "example", file: "/Users/sam/shipyard/pill-plugin.json", node, state: "ok", from: "file", levels: ["read_only", "standard", "admin"], level: "admin", manifest_sha256: ${J(HASH)}, execution },
    { id: ${J(DIATOOLS)}, name: "Dia Tools", line: "Tabs and pages in Dia, for agents.", cat: "web_media_design", group: "web", aliases: [], type: "mcp", program: "dia-tools-mcp", file: "/Users/sam/dia-tools/pill-plugin.json", node, state: "ok", from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: ${J(HASH)}, execution: localMcp },
    { id: ${J(GONEDESK)}, name: "Gonedesk", line: "Desk notes, for agents.", cat: "web_media_design", group: "web", aliases: [], type: "mcp", program: "gonedesk-mcp", file: "/Users/sam/gonedesk/pill-plugin.json", node: ${J(GONE_NODE)}, state: "ok", from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: ${J(HASH)}, execution: { ...localMcp, command: "gonedesk-mcp" } },
    { id: ${J(GONETEST)}, name: "Gonetest", line: "Notes on a machine that is gone, for agents.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "example", file: "/Users/sam/gonetest/pill-plugin.json", node: ${J(GONE_NODE)}, state: "test", from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: ${J(HASH)}, execution },
    { id: ${J(RELAYDOCS)}, name: "Relay Docs", line: "Team docs, for agents.", cat: "files_documents", group: "docs_knowledge", aliases: [], type: "mcp", file: "/Users/sam/relay-docs/pill-plugin.json", node, state: "ok", from: "file", levels: ["read_only", "standard"], level: "read_only", manifest_sha256: ${J(HASH)}, execution: hostedMcp },
    ...${J(IN_TEST)}.map(([id, name, line, type, execution]) => ({ id, name, line, cat: "software_cloud", group: "app_hosting", aliases: [], type, ...(type === "cli" ? { program: execution.command } : {}), file: "/Users/sam/" + (execution.command || "relay-notes") + "/pill-plugin.json", node, state: "test", from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: ${J(HASH)}, execution })),
    ...[[${J(NOTEDESK)}, "test"], [${J(NOTEDESK_OK)}, "ok"]].map(([id, state]) => ({ id, name: "Notedesk", line: "Your notes and dates, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "notedesk", file: "/Users/sam/notedesk/pill-plugin.json", node, state, from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: ${J(HASH)}, execution: ${J(USES)} })),
    ...[[${J(PYDESK)}, { python: "3.13" }], [${J(PYDESK_PLAIN)}, {}]].map(([id, pin]) => ({ id, name: "Pydesk", line: "Tickets and their replies, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "pydesk", file: "/Users/sam/pydesk/pill-plugin.json", node, state: "test", from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: ${J(HASH)}, execution: { ...${J(UV)}, install: { ...${J(UV.install)}, ...pin } } })),
    { id: "com.example.lost", name: "com.example.lost", line: "", aliases: [], type: "cli", state: "error", error: "no plugin of this id is kept by the hub, only its connection (a plugins file lost or unreadable leaves one): remove it, then add the plugin again", from: "file", levels: [], node },
  ];
  const answers = {
    "integration.plugin_check": { kind: "integration_plugin_checked", ...checked },
    "integration.plugin_add": { kind: "integration_plugin_added", id: "com.example.weatherdesk", state: "test" },
    "integration.plugin_approve": { kind: "integration_plugin_approved", id: "com.example.weatherdesk", state: "ok" },
  };
  const catalogReqs = new Set();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        try {
          const d = ev.data;
          if (!d || d.op !== "reply" || !catalogReqs.has(d.req)) return;
          catalogReqs.delete(d.req);
          const v = d.value && typeof d.value === "object" ? d.value : null;
          // A machine's word alone (\`only\`) is left without plugins, as the hub answers it.
          // The hub lists a connection whose plugin it keeps nothing of as an error row (Shipyard's, here): the page's
          // own rows stand in its place.
          if (v && !v.only) v.plugins = [...(Array.isArray(v.plugins) ? v.plugins : []).filter((r) => !rows.some((x) => x.id === r.id)), ...rows];
          if (v && node && v.node_capabilities && typeof v.node_capabilities === "object") {
            const g = gate();
            if (g === "unknown") delete v.node_capabilities[node];
            else v.node_capabilities[node] = { ...(v.node_capabilities[node] || {}), sandboxes_integrations: g === "open", online: g !== "offline" };
          }
        } catch {}
      });
    }
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "cmd" && m.name === "integration.plugin_add" && globalThis.__cpAddChanged) {
          const why = "/Users/sam/weatherdesk/pill-plugin.json changed since it was checked: check it again, then add it";
          const data = { op: "answer", answer: { id: m.id, ok: false, reason: why, rejected: { kind: "conflict", why } } };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), 60);
          return;
        }
        if (m && m.op === "cmd" && m.name === "integration.plugin_approve" && globalThis.__cpApproveRefused) {
          const why = "Studio server did not answer in time: try again";
          const data = { op: "answer", answer: { id: m.id, ok: false, reason: why, rejected: { kind: "conflict", why } } };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), 60);
          return;
        }
        if (m && m.op === "cmd" && answers[m.name]) {
          const data = { op: "answer", answer: { id: m.id, ok: true, rev: 0, output: answers[m.name] } };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), 60);
          return;
        }
        if (m && m.op === "get" && m.ask && m.ask.what === "read" && m.ask.name === "integration.catalog") catalogReqs.add(m.req);
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { timeout: 30_000 }).toString());
const go = (app, screen) => app.run(`__pill.go({ project: null, screen: ${J(screen)} })`);
const settings = (app, area, ...path) => go(app, { kind: "settings-page", area, ...(path.length ? { path } : {}) });
const press = (app, scope, words) =>
  app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].find((b) => b.textContent.trim() === ${J(words)}); if (!b) return false; b.click(); return true; })()`);
const scrollTo = (app, sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; e.scrollIntoView({ block: 'start' }); scrollBy(0, -72); return true; })()`);

async function shot(app, name, ready, tag) {
  try {
    if (ready) await app.until(ready, 12_000);
    await wait(450);
    const file = join(out, `plugin-${name}-${tag}.png`);
    await app.shot(file);
    taken.push(file);
  } catch (e) {
    missed.push(`${name}-${tag}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

/** The three places the details stand: Add's check, the plugin's page, Approve's confirm. */
const ADD = ".um-int-add-out";
const PAGE = ".us-page";
const APPROVE = ".um-int-approve-cf";
const TRIGGER = ".um-int-tech > .u-fold-t";
const isOpen = (scope) => `document.querySelector(${J(`${scope} ${TRIGGER}`)})?.getAttribute('aria-expanded') === 'true'`;

/** As it opens: one line, "Technical details", shut, and nothing technical beside it (no code, no address, no hash). */
async function folded(app, scope, name, tag) {
  const wrong = await app.run(`(() => {
    const at = document.querySelector(${J(scope)}), t = at?.querySelectorAll(${J(TRIGGER)}) ?? [];
    if (t.length !== 1) return ['there are ' + t.length + ' Technical details'];
    const wrong = [], r = t[0].getBoundingClientRect();
    if (t[0].textContent.trim() !== 'Technical details') wrong.push('it says ' + t[0].textContent.trim());
    if (t[0].getAttribute('aria-expanded') !== 'false') wrong.push('it is open');
    if (matchMedia('(pointer: coarse)').matches && r.height < 43.5) wrong.push('its line is ' + r.height + 'px under a finger');
    // Its words on the edge the names over it start on.
    const name = [...at.querySelectorAll('.u-facts dt, .us-row-n')].at(-1), start = t[0].querySelector('span').getBoundingClientRect().left;
    if (!name || Math.abs(name.getBoundingClientRect().left - start) > 0.5) wrong.push('its words start at ' + start + ', the names over it at ' + name?.getBoundingClientRect().left);
    const code = [...at.querySelectorAll('code')].filter((e) => e.getClientRects().length).map((e) => e.textContent);
    if (code.length) wrong.push('code stands unfolded: ' + code.join(', '));
    const said = at.innerText;
    for (const w of ['sha256:', 'https://', 'pill-plugin.json', 'Command\\n', 'Extra ports']) if (said.includes(w)) wrong.push('it says ' + w.trim());
    return wrong;
  })()`);
  for (const w of wrong ?? ["not read"]) failed.push(`${name}-${tag}: ${w}`);
}

/** Its facts read as they do on a plugin's ask, on a phone as on a desktop (plugin-ask-world.mjs). */
async function agreedTo(app, el, name, tag) {
  for (const w of (await app.run(factsMisread(el))) ?? ["not read"]) failed.push(`${name}-${tag}: ${w}`);
}

/**
 * Each word of a command, and each part of an address or a path, is whole on its line (`.arg`): one that spans two is
 * wider than its column, never split at a hyphen where it would fit on the next (`--status`). And it is in the
 * product's code font, without ligatures, within its column.
 */
async function whole(app, scope, name, tag) {
  const wrong = await app.run(`(() => {
    const wrong = [], args = [...document.querySelectorAll(${J(`${scope} .um-int-tech code .arg`)})].filter((e) => e.getClientRects().length);
    if (!args.length) return ['no words of code are marked whole'];
    // Letter for letter: no ligature draws two dashes as one, or closes up an address's slashes.
    for (const e of document.querySelectorAll(${J(`${scope} .um-int-tech code`)})) if (getComputedStyle(e).fontVariantLigatures !== 'none') wrong.push(e.textContent.slice(0, 60) + ' is drawn with ligatures');
    const face = getComputedStyle(document.documentElement).getPropertyValue('--u-mono').split(',')[0].replace(/["']/g, '').trim();
    for (const e of args) {
      const code = e.closest('code'), col = (e.closest('.um-int-runs-l') ?? e.closest('dd')).getBoundingClientRect(), r = e.getBoundingClientRect(), says = e.textContent.slice(0, 60);
      const line = parseFloat(getComputedStyle(code).lineHeight), font = getComputedStyle(code);
      if (font.fontSize !== '13px' || !font.fontFamily.includes(face)) wrong.push(says + ' is in ' + font.fontSize + ' ' + font.fontFamily.slice(0, 40));
      if (r.right > col.right + 0.5 || r.left < col.left - 0.5) wrong.push(says + ' runs past its column');
      if (r.height < line * 1.5) continue;
      const was = e.style.cssText;
      e.style.cssText = 'white-space:nowrap;max-width:none';
      const own = e.getBoundingClientRect().width;
      e.style.cssText = was;
      if (own <= col.width + 0.5) wrong.push(says + ' is split over ' + Math.round(r.height / line) + ' lines, ' + Math.round(own) + 'px in a column of ' + Math.round(col.width));
    }
    return [...new Set(wrong)];
  })()`);
  for (const w of wrong ?? ["its words not read"]) failed.push(`${name}-${tag}: ${w}`);
}

/** In a value that is wrapped inside a word, a last line of a letter or two is an orphan: `api.work.example.co`, `m`. */
async function orphans(app, scope, name, tag) {
  const found = await app.run(`[...document.querySelectorAll(${J(`${scope} .um-int-tech code .arg`)})].filter((e) => e.firstChild && e.getClientRects().length).flatMap((e) => {
    const range = document.createRange(); range.selectNodeContents(e);
    const lines = [...range.getClientRects()];
    const one = parseFloat(getComputedStyle(e).fontSize) * 0.6;
    return lines.length > 1 && lines.at(-1).width < one * 2.5 ? [e.textContent.slice(0, 60)] : [];
  })`);
  for (const w of found ?? ["its lines not read"]) failed.push(`${name}-${tag}: ${w} leaves a letter or two on a line of its own`);
}

/**
 * On a phone's plugin page the details are one soft panel, as the lists over them are: what is open is inside it, 16px
 * from its edges, on the panel's own tone.
 */
async function panelled(app, name, tag) {
  if (!tag.startsWith("phone")) return;
  const wrong = await app.run(`(() => {
    const t = document.querySelector('${PAGE} .um-int-tech'), g = t?.querySelector('.um-int-tech-g'), rows = document.querySelector('${PAGE} .us-rows');
    if (!g) return ['no group is open'];
    const a = t.getBoundingClientRect(), b = g.getBoundingClientRect(), last = [...t.querySelectorAll('.um-int-tech-g')].at(-1).getBoundingClientRect(), wrong = [];
    if (Math.abs(b.left - a.left - 16) > 0.5 || Math.abs(a.right - b.right - 16) > 0.5 || Math.abs(a.bottom - last.bottom - 16) > 0.5) wrong.push('the details are ' + [b.left - a.left, a.right - b.right, a.bottom - last.bottom].map(Math.round).join(', ') + 'px inside their panel');
    if (/^rgba\\(0, 0, 0, 0\\)$|^transparent$/.test(getComputedStyle(t).backgroundColor)) wrong.push('the details have no panel');
    return wrong;
  })()`);
  for (const w of wrong ?? ["its panel not read"]) failed.push(`${name}-${tag}: ${w}`);
}

/**
 * Opens it, or shuts it, as a press does. The line pressed stays where it was (but in a phone's sheet, which stands on
 * the foot and grows up), and a confirm's buttons stay whole on the screen.
 */
async function unfold(app, scope, name, tag, open = true) {
  const at = `(() => { const r = document.querySelector(${J(`${scope} ${TRIGGER}`)})?.getBoundingClientRect(); return r ? Math.round(r.top) : null; })()`;
  if ((await app.run(isOpen(scope))) === open) return;
  const before = await app.run(at);
  await app.run(`document.querySelector(${J(`${scope} ${TRIGGER}`)})?.click()`);
  await app.until(`(${isOpen(scope)}) === ${open}`, 4000).catch(() => failed.push(`${name}-${tag}: it does not ${open ? "open" : "shut"}`));
  await wait(260);
  const after = await app.run(at);
  if (open && before !== after && !(scope === APPROVE && tag.startsWith("phone"))) failed.push(`${name}-${tag}: the line pressed moved from ${before} to ${after}`);
  if (open) await whole(app, scope, name, tag);
  // The checksum's and the longest sign-in's lengths are the examples' own: what is measured is the plugin the pictures are of.
  if (open && /^[ac]-/.test(name)) await orphans(app, scope, name, tag);
  if (open && scope === PAGE) await panelled(app, name, tag);
  if (scope !== APPROVE) return;
  const off = await app.run(`[...document.querySelectorAll('.u-confirm > .u-sheet-f .u-btn')].filter((b) => { const r = b.getBoundingClientRect(); return r.top < 0 || r.bottom > innerHeight; }).map((b) => b.textContent.trim())`);
  if (off?.length !== 0) failed.push(`${name}-${tag}: ${(off ?? ["the buttons"]).join(", ")} off the screen`);
}

/**
 * What a call from another machine is allowed, in the open details under `scope`: Access saying `others` (with `help`
 * under it, where its machine is the reason), Helper programs, Network and Extra ports, in one group. The group is brought
 * to the middle and taken (unless `take` is false), then measured. Fails where a fact is not there, is out of its order or
 * says something else, a part runs past its column or over another, or a tag's tone is the one it sits on.
 */
async function declared(app, scope, name, tag, { others, help = "", take = true }) {
  await unfold(app, scope, name, tag);
  const seen = await app.run(`(() => {
    const dts = [...document.querySelectorAll(${J(`${scope} .um-int-tech-g[aria-label="Other machines"] dt`)})], keys = dts.map((d) => d.textContent);
    const wrong = [];
    if (keys.join() !== "Access,Helper programs,Network,Extra ports") return { wrong: ["facts are " + keys.join(", ")] };
    const dd = (k) => dts[keys.indexOf(k)].nextElementSibling;
    const helpers = dd("Helper programs"), ports = dd("Extra ports");
    const words = (e) => e.innerText.replace(/\\s+/g, " ").trim();
    // The middle of the group in the middle of what scrolls it: the confirm's body, the page's own column, else the window.
    const first = dts[0];
    let box = first.parentElement;
    while (box && !(box.scrollHeight > box.clientHeight + 8 && /auto|scroll/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
    const last = ports.nextElementSibling?.matches(".u-facts-h") ? ports.nextElementSibling : ports;
    const mid = (first.getBoundingClientRect().top + last.getBoundingClientRect().bottom) / 2;
    const seenIn = box && box !== document.scrollingElement && box !== document.body ? box.getBoundingClientRect() : { top: 0, bottom: innerHeight };
    (box ?? window).scrollBy({ top: mid - (seenIn.top + seenIn.bottom) / 2, behavior: "instant" });
    const top = first.getBoundingClientRect().top, bottom = last.getBoundingClientRect().bottom;
    if (${take} && (top < seenIn.top || bottom > seenIn.bottom)) wrong.push("the group is not all on the screen: " + Math.round(top) + " to " + Math.round(bottom));
    const access = dd("Access"), other = words(access), why = access.nextElementSibling?.matches(".u-facts-h") ? words(access.nextElementSibling) : "";
    if (!(${J(others)}.endsWith(" ") ? other.startsWith(${J(others)}) : other === ${J(others)})) wrong.push("Access says " + other);
    if (${J(help)} ? !why.endsWith(${J(help)}) : why) wrong.push("Access's reason says " + why);
    if (words(helpers) !== "printenv trivy") wrong.push("helpers say " + words(helpers));
    const said = [...ports.querySelectorAll(".um-int-runs-port")].map(words).join("; ");
    if (said !== "993 TLS; 587 SMTP STARTTLS; imap_port default 993 TLS; smtp_port default 587 SMTP STARTTLS") wrong.push("ports say " + said);
    for (const dd of [helpers, ports]) {
      const col = dd.getBoundingClientRect();
      const parts = [...dd.querySelectorAll("code, .um-int-runs-meta, .um-int-runs-tag")].map((e) => [e.textContent, e.getBoundingClientRect()]);
      for (const [t, r] of parts) if (r.right > col.right + 0.5 || r.left < col.left - 0.5) wrong.push(t + " runs past its column");
      parts.forEach(([t, a], i) => parts.slice(i + 1).forEach(([u, b]) => { if (a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5) wrong.push(t + " is over " + u); }));
    }
    const chip = ports.querySelector(".um-int-runs-tag");
    let under = chip?.parentElement;
    while (under && /^rgba\\(0, 0, 0, 0\\)$|^transparent$/.test(getComputedStyle(under).backgroundColor)) under = under.parentElement;
    if (chip && under && getComputedStyle(chip).backgroundColor === getComputedStyle(under).backgroundColor) wrong.push("a tag cannot be told from what it sits on");
    return { wrong };
  })()`);
  for (const w of seen?.wrong ?? ["not read"]) failed.push(`${name}-ports-${tag}: ${w}`);
  if (take) await shot(app, `${name}-ports`, null, tag);
}

/** What Approve's confirm says of other machines, unfolded: the value, and the reason under it where its machine is one. */
const approveOthers = `(() => { const d = [...document.querySelectorAll('.um-int-approve-cf > .u-facts dt')].find((d) => d.textContent === 'Other machines'); return d ? [...d.parentElement.querySelectorAll('dd')].map((e) => [...e.querySelectorAll('.um-int-runs-l')].map((l) => l.textContent).join(' / ') || e.textContent).join(' | ') : ''; })()`;
/** Once what is coming in has come: a confirm grows into its place, and what is in it moves until it has. */
const atRest = (app) => app.run(`Promise.all(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished.catch(() => {}))).then(() => true)`);
const cancel = async (app) => {
  await press(app, ".u-sheet", "Cancel");
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
};

async function walk(app, tag) {
  const page = `!!document.querySelector('.us-page #us-t')?.textContent`;
  // Add custom plugin: a file checked, what it adds and what it runs, Add plugin under them.
  await settings(app, "integrations", "plugins", "add");
  await app.until(`${page} && !!document.querySelector('.um-int-add input, .um-int-add textarea')`, 12_000).catch(() => {});
  await app.run(`(() => { const i = document.querySelector('.um-int-add input, .um-int-add textarea'); if (!i) return false; i.focus(); i.value = '~/weatherdesk/pill-plugin.json'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await press(app, ".um-int-add", "Check file");
  await shot(app, "a-add-plugin-checked", `!!document.querySelector('${ADD} ${TRIGGER}')`, tag);
  await folded(app, ADD, "a-add-plugin-checked", tag);
  await unfold(app, ADD, "a-add-plugin-open", tag);
  await agreedTo(app, `document.querySelector('${ADD}')`, "a-add-plugin-open", tag);
  if (await scrollTo(app, ADD)) await shot(app, "a-add-plugin-open", null, tag);
  await app.run(`(() => { const b = [...document.querySelectorAll('.um-int-add-out .us-acts button')].at(-1); b?.scrollIntoView({ block: 'end' }); return !!b; })()`);
  await shot(app, "a-add-plugin-open-end", null, tag);
  await declared(app, ADD, "a-add-plugin", tag, { others: "Cannot use it until approved" });
  // The file changed on its machine after the check: Add is refused, the check cleared, Check file the primary again.
  await app.run(`globalThis.__cpAddChanged = true`);
  await press(app, ".um-int-add-out", "Add plugin");
  await app.run(`window.scrollTo(0, 0)`);
  await shot(app, "a-add-plugin-changed", `document.body.textContent.includes('The file changed after it was checked') && !document.querySelector('.um-int-tech')`, tag);
  await app.run(`globalThis.__cpAddChanged = false`);

  // The plugin's page, in test, its details shut, then open; then Approve's confirm the same way.
  await settings(app, "integrations", "plugins", "com.example.weatherdesk");
  // As it is met, before any scrolling: its name, its line and Approve whole on the screen.
  await app.until(`${page} && !!document.querySelector('${PAGE} ${TRIGGER}')`, 12_000).catch(() => {});
  await app.run(`(window.scrollTo(0, 0), true)`);
  await shot(app, "c-plugin-page", `!!document.querySelector('${PAGE} ${TRIGGER}')`, tag);
  const met = await app.run(`(() => { const b = [...document.querySelectorAll('${PAGE} .us-acts button')].find((b) => b.textContent.trim() === 'Approve')?.getBoundingClientRect(), t = document.querySelector('.us-page #us-t')?.getBoundingClientRect(); return !!b && !!t && t.top >= 0 && b.top > t.bottom && b.bottom <= innerHeight; })()`);
  if (!met) failed.push(`c-plugin-page-${tag}: it is not met at its top, its name and Approve on the screen`);
  // Its level says what it can do, in Approve's words.
  const level = await app.run(`document.querySelector('section[aria-labelledby=plg-level]')?.innerText.replace(/\\s+/g, ' ') ?? ''`);
  if (!/Admin/.test(level) || !/Full access/.test(level)) failed.push(`c-plugin-page-${tag}: Can do says ${level}`);
  await folded(app, PAGE, "c-plugin-page", tag);
  await app.run(`document.querySelector('.us-page .us-danger')?.scrollIntoView({ block: 'end' })`);
  await shot(app, "c-plugin-page-end", null, tag);
  await unfold(app, PAGE, "c-plugin-open", tag);
  await shot(app, "c-plugin-opened", null, tag);
  await agreedTo(app, `document.querySelector('${PAGE} .um-int-tech')`, "c-plugin-open", tag);
  if (await scrollTo(app, `${PAGE} .um-int-tech`)) await shot(app, "c-plugin-open", null, tag);
  await declared(app, PAGE, "c-plugin", tag, { others: "Cannot use it until approved" });
  // Approve, over the page as it is met: its own details shut.
  await unfold(app, PAGE, "c-plugin-shut", tag, false);
  await app.run(`window.scrollTo(0, 0)`);
  if (await press(app, PAGE, "Approve")) {
    await shot(app, "c-plugin-approve", `!!document.querySelector('.u-sheet ${APPROVE}')`, tag);
    await folded(app, APPROVE, "c-plugin-approve", tag);
    const says = await app.run(approveOthers);
    if (!/^Can use it through [^|]+$/.test(says ?? "")) failed.push(`c-plugin-approve-${tag}: Other machines says ${says}`);
    await unfold(app, APPROVE, "c-plugin-approve-open", tag);
    await agreedTo(app, `document.querySelector('${APPROVE}')`, "c-plugin-approve-open", tag);
    await shot(app, "c-plugin-approve-open", null, tag);
    await declared(app, APPROVE, "c-plugin-approve", tag, { others: "Can use it through " });
    // Its end: the ports, the file and the checksum.
    const BODY = `document.querySelector('.u-confirm > .u-sheet-b')`;
    await app.run(`(() => { const b = ${BODY}; b.scrollTop = b.scrollHeight; return true; })()`);
    await shot(app, "c-plugin-approve-end", null, tag);
    // Refused with its details open and scrolled to their end: why is brought into sight, and again the second time.
    await app.run(`(globalThis.__cpApproveRefused = true)`);
    for (const turn of ["once", "again"]) {
      await app.run(`(() => { const b = ${BODY}; b.scrollTop = b.scrollHeight; return true; })()`);
      await press(app, ".u-confirm", "Approve");
      const seen = `(() => { const n = document.querySelector('${APPROVE} > .u-note.fault')?.getBoundingClientRect(), b = ${BODY}?.getBoundingClientRect(); return !!n && n.height > 0 && n.top >= b.top - 0.5 && n.bottom <= b.bottom - 24; })()`;
      await app.until(seen, 5000).catch(() => failed.push(`c-plugin-approve-refused-${tag}: why it was refused is not on the screen (${turn})`));
      if (!(await app.run(isOpen(APPROVE)))) failed.push(`c-plugin-approve-refused-${tag}: its details shut (${turn})`);
    }
    if ((await app.run(`document.querySelectorAll('.u-confirm [role=alert]').length`)) !== 1) failed.push(`c-plugin-approve-refused-${tag}: it is not said once`);
    await shot(app, "c-plugin-approve-refused", null, tag);
    await app.run(`(globalThis.__cpApproveRefused = false, true)`);
    // Shut again: as it opened.
    await unfold(app, APPROVE, "c-plugin-approve-shut", tag, false);
    await folded(app, APPROVE, "c-plugin-approve-shut", tag);
  } else missed.push(`c-plugin-approve-${tag}: no Approve`);
  await cancel(app);

  // m3: a connection whose plugin the hub no longer keeps: an error, removable.
  await settings(app, "integrations", "plugins", "com.example.lost");
  await shot(app, "c-plugin-orphan", page, tag);
  await settings(app, "integrations");
  await shot(app, "a-root-with-plugins", `${page} && document.body.textContent.includes('Weatherdesk')`, tag);
}

/**
 * In test on a machine that cannot hold a call from elsewhere, on one not heard from, then on one the hub says is away:
 * approving would not let other machines use it (or may not), so neither the page nor the confirm says it would. Then on
 * a machine that is gone: no Approve, and the page still says why.
 */
async function shutInTest(app, tag, mode) {
  for (const [gate, others, help] of [
    ["cannot", "Cannot use it yet", "Not supported on Studio server."],
    ["unknown", "Not known yet", "Waiting to hear from Studio server."],
    ["offline", "Not known yet", "Studio server is offline."],
  ]) {
    await reload(app, mode, gate);
    await settings(app, "integrations", "plugins", "com.example.weatherdesk");
    await app.until(`!!document.querySelector('${PAGE} ${TRIGGER}')`, 12_000).catch(() => {});
    await declared(app, PAGE, `d-shut-${gate}`, tag, { others, help });
    await unfold(app, PAGE, `d-shut-${gate}-shut`, tag, false);
    await app.run(`window.scrollTo(0, 0)`);
    if (!(await press(app, PAGE, "Approve"))) {
      missed.push(`d-shut-${gate}-approve-${tag}: no Approve`);
      continue;
    }
    await shot(app, `d-shut-${gate}-approve`, `!!document.querySelector('.u-sheet ${APPROVE}')`, tag);
    const [v, why] = String(await app.run(approveOthers)).split(" | ");
    if (v !== others || !why?.endsWith(help)) failed.push(`d-shut-${gate}-approve-${tag}: Other machines says ${v}, ${why}`);
    await cancel(app);
  }
  await reload(app, mode, "open");
  await settings(app, "integrations", "plugins", GONETEST);
  await app.until(`!!document.querySelector('${PAGE} ${TRIGGER}') && document.querySelector('.us-page #us-t')?.textContent.includes('Gonetest')`, 12_000).catch(() => {});
  await declared(app, PAGE, "d-shut-gone", tag, { others: "Cannot use it", help: "Its machine is gone." });
  if (await app.run(`[...document.querySelectorAll('${PAGE} .us-acts button')].some((b) => b.textContent.trim() === 'Approve')`)) failed.push(`d-shut-gone-${tag}: Approve is offered`);
}

// A section's id is its heading's (LSection): the section is the one it labels.
const HOST = "section[aria-labelledby=plg-host]";
const SWITCH = `document.querySelector('${HOST} [role=switch], ${HOST} .u-switch')`;
const switchOn = `(() => { const s = ${SWITCH}; return !!s && (s.getAttribute('aria-checked') === 'true' || s.dataset.state === 'checked' || s.hasAttribute('data-checked')); })()`;
const caption = `(document.querySelector('${HOST} .um-int-say')?.textContent ?? '')`;

/** Reloads the page with its machine's word on its sandbox as `gate` says. */
async function reload(app, mode, gate) {
  await app.run(`sessionStorage.setItem('__cpGate', ${J(gate)})`);
  // Through a blank page: the same address with another hash would only move the hash, keeping the catalog read.
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await wait(300);
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}

/** The approved plugin's "Other machines and sandboxes": on by default, off, Allow's confirm, on, then the gate shut. */
async function host(app, tag, mode, conn) {
  const at = async (id = SHIPYARD) => {
    await settings(app, "integrations", "plugins", id);
    await app.until(`!!document.querySelector('#plg-host') && !!${SWITCH}`, 12_000).catch(async (e) => {
      // What the page shows instead: approve it first, in error, no longer here, or no Runs on.
      const said = await app.run(`[...document.querySelectorAll('.us-page [id]')].map((e) => e.id).join(',') + ' :: ' + (document.querySelector('#plg-access')?.innerText ?? 'no access').replace(/\\s+/g, ' ').slice(0, 300)`).catch(() => "");
      throw new Error(`${e.message ?? e} | page: ${said}`);
    });
    await scrollTo(app, "#plg-host");
  };
  // On by default: nothing said on the connection is on (a run before this one may have left a word: on, as default).
  cmd(app.hub, "integration.update", { connection: conn, proxy_allowed: true });
  await reload(app, mode, "open");
  await at();
  await shot(app, "g-host-on-default", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);
  // Off holds at once, as the owner turns it.
  await app.run(`${SWITCH}?.click()`);
  await shot(app, "g-host-off", `!${switchOn} && ${caption}.startsWith('Only threads on')`, tag);
  // Approved and off: what a call would be allowed stays, to read before it is turned on again.
  await declared(app, PAGE, "g-host-off", tag, { others: "Cannot use it", take: false });
  await scrollTo(app, "#plg-host");
  // On again asks first: the confirm, then Allow writes it through the real hub.
  await app.run(`${SWITCH}?.click()`);
  await shot(app, "g-host-confirm", `!!document.querySelector('.u-sheet') && document.querySelector('.u-sheet').textContent.includes('Let other machines use it?')`, tag);
  const allowed = await press(app, ".u-sheet", "Allow");
  if (!allowed) missed.push(`g-host-on-${tag}: no Allow`);
  await app.until(`!document.querySelector('.u-sheet') && ${switchOn}`, 8000).catch(() => {
    missed.push(`g-host-on-${tag}: Allow did not turn it on; set through the hub instead`);
    cmd(app.hub, "integration.update", { connection: conn, proxy_allowed: true });
  });
  await scrollTo(app, "#plg-host");
  await shot(app, "g-host-on", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);
  await declared(app, PAGE, "g-host-on", tag, { others: "Can use it through ", take: false });
  // On, while its machine cannot hold a call from elsewhere: the caption says why, the switch can still be turned off.
  await reload(app, mode, "cannot");
  await at();
  await shot(app, "g-host-on-shut-cannot", `${switchOn} && !document.querySelector('${HOST} [role=switch][aria-disabled=true], ${HOST} [role=switch]:disabled') && ${caption}.includes('cannot hold calls from other machines')`, tag);
  // The gate shut and the switch off: not to be turned on, each machine's reason under it.
  cmd(app.hub, "integration.update", { connection: conn, proxy_allowed: false });
  await reload(app, mode, "cannot");
  await at();
  await shot(app, "g-host-shut-cannot", `!${switchOn} && ${caption}.includes('cannot hold calls from other machines')`, tag);
  await reload(app, mode, "unknown");
  await at();
  await shot(app, "g-host-shut-unknown", `${caption}.includes('has not heard yet')`, tag);
  cmd(app.hub, "integration.update", { connection: conn, proxy_allowed: true });
  await app.run(`sessionStorage.setItem('__cpGate', 'open')`);
  await reload(app, mode, "open");
}

/** A plugin kept to its machine (an MCP server: no sandbox gate), the same on a machine that is gone, and a hosted one. */
async function kinds(app, tag, made) {
  const runs = `(document.querySelector('${PAGE} .um-int-tech')?.textContent ?? '')`;
  if (made[DIATOOLS]) {
    await settings(app, "integrations", "plugins", DIATOOLS);
    await app.until(`!!document.querySelector('#plg-host')`, 12_000).catch(() => {});
    await scrollTo(app, "#plg-host");
    await shot(app, "h-local-mcp-on", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);
    await unfold(app, PAGE, "h-local-mcp-open", tag);
    await scrollTo(app, `${PAGE} .um-int-tech`);
    await shot(app, "h-local-mcp-open", `${runs}.includes('Not sandboxed')`, tag);
  } else missed.push(`h-local-mcp-${tag}: no connection`);
  if (made[GONEDESK]) {
    await settings(app, "integrations", "plugins", GONEDESK);
    await app.until(`!!document.querySelector('#plg-host')`, 12_000).catch(() => {});
    await unfold(app, PAGE, "h-local-mcp-gone", tag);
    await scrollTo(app, "#plg-host");
    await shot(app, "h-local-mcp-gone", `${caption}.includes('is gone') && ${runs}.includes('Its machine is gone.') && !${runs}.includes('Can use it through')`, tag);
  } else missed.push(`h-local-mcp-gone-${tag}: no connection`);
  if (made[RELAYDOCS]) {
    await settings(app, "integrations", "plugins", RELAYDOCS);
    await app.until(`!!document.querySelector('${PAGE} ${TRIGGER}')`, 12_000).catch(() => {});
    await shot(app, "h-remote-mcp-page", null, tag);
    await folded(app, PAGE, "h-remote-mcp-page", tag);
    await unfold(app, PAGE, "h-remote-mcp", tag);
    // A hosted server has no Runs on section and no switch: the hub calls it for every machine.
    await shot(app, "h-remote-mcp", `!document.querySelector('#plg-host') && !document.querySelector('${HOST}') && !${SWITCH} && ${runs}.includes('Hosted server, all machines')`, tag);
    await scrollTo(app, `${PAGE} .um-int-tech`);
    await shot(app, "h-remote-mcp-open", `${runs}.includes('Hosted server, all machines') && ${runs}.includes('token_access_type=offline')`, tag);
    // Its end: past the phone's dock, whose tokens it accepts.
    if (!(await factAt(app, "Accepts tokens for"))) missed.push(`h-remote-mcp-open-end-${tag}: no Accepts tokens for`);
    await shot(app, "h-remote-mcp-open-end", null, tag);
  } else missed.push(`h-remote-mcp-${tag}: no connection`);
}

/** The end of a page: the fact named `k` brought to the middle of the screen, clear of the phone's dock. */
const factAt = (app, k) => app.run(`(() => { const e = [...document.querySelectorAll('.us-page .um-int-tech dt')].find((d) => d.textContent === ${J(k)}); e?.scrollIntoView({ block: 'center' }); return !!e; })()`);

/** Each plugin in test: its page's details open, and Approve's confirm shut, open and at its end, its buttons where they were. */
async function signIns(app, tag) {
  for (const [id, name, , , execution] of IN_TEST) {
    const slug = name.toLowerCase().replace(" ", "-");
    const hosted = execution.mode === "remote_mcp";
    await settings(app, "integrations", "plugins", id);
    await app.until(`!!document.querySelector('${PAGE} ${TRIGGER}') && document.querySelector('.us-page #us-t')?.textContent.includes(${J(name)})`, 12_000).catch(() => {});
    await folded(app, PAGE, `i-${slug}-page`, tag);
    await unfold(app, PAGE, `i-${slug}-open`, tag);
    if (execution.remote_mcp_values) {
      await scrollTo(app, `${PAGE} .um-int-tech`);
      await shot(app, `i-${slug}-address`, `document.querySelector('${PAGE} .um-int-tech').textContent.includes(${J(execution.remote_mcp_values[0].chosen ? "is one of" : "starts as")})`, tag);
    }
    if (hosted && !execution.sign_ins.length) continue;
    if (!(await factAt(app, hosted ? "Parameters" : "Addresses"))) missed.push(`i-${slug}-${tag}: no sign-in facts`);
    await scrollTo(app, `${PAGE} .um-int-tech-g[aria-label="Sign-in"]`);
    await shot(app, `i-${slug}-sign-in`, null, tag);
    if (!hosted) await declared(app, PAGE, `i-${slug}`, tag, { others: "Cannot use it until approved" });
    await unfold(app, PAGE, `i-${slug}-shut`, tag, false);
    await app.run(`window.scrollTo(0, 0)`);
    if (!(await press(app, PAGE, "Approve"))) {
      missed.push(`i-${slug}-approve-${tag}: no Approve`);
      continue;
    }
    await shot(app, `i-${slug}-approve`, `!!document.querySelector('.u-sheet ${APPROVE}')`, tag);
    await folded(app, APPROVE, `i-${slug}-approve`, tag);
    await unfold(app, APPROVE, `i-${slug}-approve-open`, tag);
    await shot(app, `i-${slug}-approve-open`, null, tag);
    // What is still below fades out (--um-cf-more): 56px, shrinking over the last 32px of the way to 24px, where the last
    // line is sharp.
    const fade = `(() => { const e = document.querySelector('.u-confirm > .u-sheet-b'); return e ? [getComputedStyle(e).getPropertyValue('--um-cf-more').trim(), e.scrollHeight - e.scrollTop - e.clientHeight] : null; })()`;
    const faded = async (where) => {
      const [px, left] = (await app.run(fade)) ?? [];
      if (!(Math.abs(parseFloat(px) - (24 + Math.min(32, Math.max(0, left)))) <= 1.5)) missed.push(`i-${slug}-${where}-${tag}: the fade is ${px} with ${left}px still below`);
    };
    await faded("approve");
    // Longer than the screen: the body scrolls under buttons that stay where they are.
    const at = `(() => { const b = [...document.querySelectorAll('.u-sheet button')].find((b) => b.textContent.trim() === 'Approve')?.getBoundingClientRect(); return b ? [Math.round(b.top), b.bottom <= innerHeight] : null; })()`;
    const before = await app.run(at);
    const scrolls = await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet, .u-sheet *')].find((e) => e.scrollHeight > e.clientHeight + 8 && /auto|scroll/.test(getComputedStyle(e).overflowY)); if (!b) return false; b.scrollTop = b.scrollHeight; return true; })()`);
    if (scrolls) {
      await shot(app, `i-${slug}-approve-end`, null, tag);
      await faded("approve-end");
    } else missed.push(`i-${slug}-approve-${tag}: the open confirm does not scroll`);
    const after = await app.run(at);
    if (!hosted) await declared(app, APPROVE, `i-${slug}-approve`, tag, { others: "Can use it through " });
    if (!before?.[1] || J(before) !== J(after)) missed.push(`i-${slug}-approve-${tag}: the buttons moved or are off the screen (${J(before)} then ${J(after)})`);
    await cancel(app);
  }
}

/**
 * What one uses of its machine's own: its page and Approve's confirm open at it, and Allow's confirm once approved. Then
 * Approve's confirm where its machine lets no other in, shut and open at Access: what is not sandboxed is said there too,
 * after why (`linesMisread`). Here, not in `shut`, so that pictures of this plugin are never taken without those states.
 */
async function uses(app, tag, mode, conn) {
  const GROUP = `.um-int-tech-g[aria-label="Machine access"]`;
  const at = (scope) => app.run(`(() => { const e = document.querySelector(${J(`${scope} ${GROUP}`)}); e?.scrollIntoView({ block: 'center' }); return !!e; })()`);
  await settings(app, "integrations", "plugins", NOTEDESK);
  await app.until(`!!document.querySelector('${PAGE} ${TRIGGER}')`, 12_000).catch(() => {});
  await folded(app, PAGE, "u-notedesk-page", tag);
  await unfold(app, PAGE, "u-notedesk-page", tag);
  await agreedTo(app, `document.querySelector('${PAGE} .um-int-tech')`, "u-notedesk-page", tag);
  if (!(await at(PAGE))) failed.push(`u-notedesk-page-${tag}: nothing of its machine's own is said`);
  await shot(app, "u-notedesk-page-uses", null, tag);
  await unfold(app, PAGE, "u-notedesk-page-shut", tag, false);
  await app.run(`window.scrollTo(0, 0)`);
  if (await press(app, PAGE, "Approve")) {
    await shot(app, "u-notedesk-approve", `!!document.querySelector('.u-sheet ${APPROVE}')`, tag);
    const says = await app.run(approveOthers);
    if (!/^Can use it through .+ \/ Triggers not sandboxed$/.test(says ?? "")) failed.push(`u-notedesk-approve-${tag}: Other machines says ${says}`);
    await folded(app, APPROVE, "u-notedesk-approve", tag);
    await unfold(app, APPROVE, "u-notedesk-approve-open", tag);
    if (!(await at(APPROVE))) failed.push(`u-notedesk-approve-${tag}: nothing of its machine's own is said`);
    await shot(app, "u-notedesk-approve-uses", null, tag);
  } else missed.push(`u-notedesk-approve-${tag}: no Approve`);
  await cancel(app);
  for (const gate of ["cannot", "unknown", "offline"]) {
    const name = `u-notedesk-${gate}-approve`, want = [...SHUT[gate]("Studio server"), NOT_HELD];
    // The page offers no Approve for a machine that is away, only until it knows it is: read, not pictured.
    const take = gate !== "offline";
    await reload(app, mode, gate);
    await settings(app, "integrations", "plugins", NOTEDESK);
    await app.until(`!!document.querySelector('${PAGE} ${TRIGGER}')`, 12_000).catch(() => {});
    if (!(await press(app, PAGE, "Approve"))) {
      missed.push(`${name}-${tag}: no Approve`);
      continue;
    }
    const lines = async (k) => {
      for (const w of (await app.run(linesMisread(`document.querySelector('${APPROVE}')`, k, want))) ?? ["not read"]) failed.push(`${name}-${tag}: ${w}`);
    };
    await app.until(`(document.querySelector('.u-sheet ${APPROVE}')?.textContent ?? '').includes(${J(want[1])})`, 12_000).catch(() => {});
    // Measured at rest: the confirm comes in from 0.985 of its size, and a line in it is under 44px until it has.
    await atRest(app);
    await folded(app, APPROVE, name, tag);
    await agreedTo(app, `document.querySelector('${APPROVE}')`, name, tag);
    await lines("Other machines");
    if (take) await shot(app, name, null, tag);
    await unfold(app, APPROVE, `${name}-access`, tag);
    await agreedTo(app, `document.querySelector('${APPROVE}')`, `${name}-access`, tag);
    await lines("Access");
    await app.run(`[...document.querySelectorAll('${APPROVE} .um-int-tech dt')].find((d) => d.textContent === 'Access')?.scrollIntoView({ block: 'center' })`);
    if (take) await shot(app, `${name}-access`, null, tag);
    await cancel(app);
  }
  if (!conn) return void missed.push(`u-notedesk-confirm-${tag}: no connection`);
  // Approved, its machine unable to sandbox: its triggers still run for other machines while the switch is on; off, only
  // threads there use it (itm_01MB1D4SPMNHYZ41DW3ZZCGSWE).
  const no = "Studio server cannot hold calls from other machines in its own sandbox yet.";
  for (const [on, want] of [[true, `${no} Threads elsewhere can use only Notedesk's triggers, which are not sandboxed.`], [false, `${no} Only threads on Studio server can use it.`]]) {
    cmd(app.hub, "integration.update", { connection: conn, proxy_allowed: on });
    await reload(app, mode, "cannot");
    await settings(app, "integrations", "plugins", NOTEDESK_OK);
    await app.until(`!!document.querySelector('#plg-host') && !!${SWITCH}`, 12_000).catch(() => {});
    await scrollTo(app, "#plg-host");
    await shot(app, `u-notedesk-cannot-${on ? "on" : "off"}`, `${on ? "" : "!"}${switchOn} && ${caption} === ${J(want)}`, tag);
  }
  await reload(app, mode, "open");
  await settings(app, "integrations", "plugins", NOTEDESK_OK);
  await app.until(`!!document.querySelector('#plg-host') && !!${SWITCH} && !${switchOn}`, 12_000).catch(() => {});
  await scrollTo(app, "#plg-host");
  await app.run(`${SWITCH}?.click()`);
  await shot(app, "u-notedesk-confirm", `(document.querySelector('.u-sheet')?.textContent ?? '').includes('except for its triggers')`, tag);
  await cancel(app);
  cmd(app.hub, "integration.update", { connection: conn, proxy_allowed: true });
}

/** What a Python package's install says, on its page and in Approve's confirm: the Python it pins on lines of its own, and nothing of it where none is. */
async function installs(app, tag) {
  for (const [id, slug, want] of [[PYDESK, "pinned", PINNED_INSTALLS], [PYDESK_PLAIN, "unpinned", PINNED_INSTALLS.filter((l) => l !== "Python" && l !== "3.13")]]) {
    const says = async (scope, name) => {
      await app.run(`[...document.querySelectorAll('${scope} .um-int-tech dt')].find((d) => d.textContent === 'Installs')?.scrollIntoView({ block: 'center' })`);
      for (const w of await app.run(installsMisread(`document.querySelector('${scope}')`, want))) failed.push(`${name}-${tag}: ${w}`);
      await shot(app, name, null, tag);
    };
    await settings(app, "integrations", "plugins", id);
    await app.until(`!!document.querySelector('${PAGE} ${TRIGGER}')`, 12_000).catch(() => {});
    await folded(app, PAGE, `p-${slug}-page`, tag);
    await unfold(app, PAGE, `p-${slug}-page`, tag);
    await says(PAGE, `p-${slug}-page-installs`);
    await unfold(app, PAGE, `p-${slug}-page-shut`, tag, false);
    await app.run(`window.scrollTo(0, 0)`);
    if (await press(app, PAGE, "Approve")) {
      await app.until(`!!document.querySelector('.u-sheet ${APPROVE}')`, 12_000).catch(() => {});
      await atRest(app);
      await unfold(app, APPROVE, `p-${slug}-approve`, tag);
      await says(APPROVE, `p-${slug}-approve-installs`);
    } else missed.push(`p-${slug}-approve-${tag}: no Approve`);
    await cancel(app);
  }
}

/** Which parts to take, all of them unless `SHOTS_PARTS` names some. */
const PARTS = process.env.SHOTS_PARTS?.split(",");
const part = (name) => !PARTS || PARTS.includes(name);

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    // A machine of the member's own the plugin is on: the first one connected that is no cloud sandbox.
    const nodes = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "node" }), "--data", app.hub]).toString()).result.map((r) => r.row);
    const own = nodes.filter((n) => !n.revoked && !n.sandbox);
    const studio = (own.find((n) => /studio/i.test(String(n.name))) ?? own[0])?.id;
    console.log(`seed: plugin on ${studio}`);
    // The approved plugins' connections, on the real hub, as Approve makes them.
    const connect = (id) => {
      let made = null;
      try {
        made = cmd(app.hub, "integration.connect", { integration_id: id, tier: "custom", default_node: studio });
      } catch (e) {
        missed.push(`${view}: ${id} not connected: ${String(e.stderr ?? e.message ?? e).slice(0, 300)}`);
      }
      const k = made?.output?.row?.id ?? made?.row?.id ?? JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "integration_connection" }), "--data", app.hub]).toString()).result.map((r) => r.row).find((c) => c.integration_id === id)?.id;
      console.log(`seed: ${id} connection ${k}`);
      return k;
    };
    const conn = connect(SHIPYARD);
    const made = Object.fromEntries([DIATOOLS, GONEDESK, RELAYDOCS, NOTEDESK_OK].map((id) => [id, connect(id)]));
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB(studio) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await wait(400);
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      const run = (name, f) => part(name) && f().catch((e) => missed.push(`${name}-${tag}: ${String(e.message ?? e).slice(0, 300)}`));
      await run("walk", () => walk(app, tag));
      await run("shut", () => shutInTest(app, tag, mode));
      if (conn) await run("host", () => host(app, tag, mode, conn));
      else missed.push(`host-${tag}: no connection`);
      await run("signins", () => signIns(app, tag));
      await run("kinds", () => kinds(app, tag, made));
      await run("uses", () => uses(app, tag, mode, made[NOTEDESK_OK]));
      await run("installs", () => installs(app, tag));
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "plugin-manifest.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, failed }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
if (failed.length) console.log(`shots: wrong:\n  ${failed.join("\n  ")}`);
// What was not reached was not checked either.
if (missed.length || failed.length) process.exitCode = 1;
