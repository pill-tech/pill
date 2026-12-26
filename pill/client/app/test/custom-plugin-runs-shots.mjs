// Pictures of a custom plugin's execution details (itm_01M9YQ9F83S8M278M478X1R6JT, N1 and M1): Add custom plugin's
// check with "What it runs", the plugin's page in test with the same section, Approve's confirm, and a plugin whose
// connection outlived the hub's plugins file (Review 2 m3); and an approved, connected plugin's "Other machines and
// sandboxes" switch (waves/active #25724, default on since #26009): on by default with its machine's sandbox gate open,
// off as its owner turns it, Allow's confirm to turn it on again, on while its machine cannot hold a call from elsewhere
// (g-host-on-shut-cannot: the caption says why, the switch can still be turned off), and off with the gate shut either
// way. Then a plugin kept to its machine (an MCP server, `local_host_only`: on, its "not sandboxed" fact, and its
// machine gone, m4), plugins in test whose browser sign-ins are the ones to look at (`i-`: hosted, two ways in, an address
// with a setup choice in it, the longest a manifest may write), each page and Approve's confirm, with what a call from
// another machine is allowed brought into view (`-ports`, itm_01MAQ6RNZBWMRJPTDRY3C134K0), and a hosted one
// (`remote_mcp`: "Hosted server, all machines", no switch, r1). For the UI quality gate's screenshot pack: desktop
// (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink and Paper, each
// `plugin-<state>-<viewport>-<theme>.png` in one folder (by default test/shots-out/26009, beside
// integrations-proxy-default-shots.mjs's). Not a test: it says what it could not reach and goes on. It exits 1 at
// its end if there was any, if the facts on calls from other machines are not as they should be, or if Approve opens with
// an extra port under its fade.
//
//   CHROME=… node test/custom-plugin-runs-shots.mjs [folder]
//
// The demo's stand-in node reads no plugin files, so `integration.plugin_check`, `.plugin_add` and `.plugin_approve`
// are answered in the page, as the hub answers them for the template plugin (`plugins/template-integration`), and the
// hub's own `integration.catalog` answer is given the plugins the owner would see, and its machine's word on its sandbox
// as the pass asks (`sessionStorage.__cpGate`: open, cannot, unknown). The approved plugin's connection, and the switch's
// write, are the real hub's, as is everything else.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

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
/** The same, on a machine that is gone (m4): shut, never "Can call it through a machine that is gone". */
const GONEDESK = "com.example.gonedesk";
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
/** Signed in with a device code by its machine: it opens no address of the manifest's, and calls three. */
const DEVICEDECK = "com.example.devicedeck";
const graph = (...names) => names.map((n) => (n === "offline_access" ? n : `https://graph.microsoft.com/${n}`));
const cliWith = (command, sign_ins) => ({ ...EXECUTION, command, setup: [{ step: "test", args: ["auth", "status", "--json"] }], triggers: [], seed_files: [], extra_envs: ["EXAMPLE_CONFIG_DIR"], sign_ins });
const IN_TEST = [
  [RELAYNOTES, "Relay Notes", "Team notes, for agents.", "mcp", { ...HOSTED_MCP, remote_mcp_url: "https://mcp.relaynotes.example/mcp", sign_ins: [{ ...HOSTED_MCP.sign_ins[0], scopes: [...HOSTED_MCP.sign_ins[0].scopes, { level: "admin", scopes: [] }] }] }],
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
    { id: ${J(RELAYDOCS)}, name: "Relay Docs", line: "Team docs, for agents.", cat: "files_documents", group: "docs_knowledge", aliases: [], type: "mcp", file: "/Users/sam/relay-docs/pill-plugin.json", node, state: "ok", from: "file", levels: ["read_only", "standard"], level: "read_only", manifest_sha256: ${J(HASH)}, execution: hostedMcp },
    ...${J(IN_TEST)}.map(([id, name, line, type, execution]) => ({ id, name, line, cat: "software_cloud", group: "app_hosting", aliases: [], type, ...(type === "cli" ? { program: execution.command } : {}), file: "/Users/sam/" + (execution.command || "relay-notes") + "/pill-plugin.json", node, state: "test", from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: ${J(HASH)}, execution })),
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
            else v.node_capabilities[node] = { ...(v.node_capabilities[node] || {}), sandboxes_integrations: g === "open", online: true };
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

/**
 * What a call from another machine is allowed, under `scope` (the page's section, or Approve's confirm): Other machines
 * saying `others`, Helper programs, Network (where `network`) and Extra ports, one after another. The group is brought to
 * the middle and taken (unless `take` is false), then measured. Fails where a fact is not there, is out of its order or
 * says something else, a part runs past its column or over another, or a tag's tone is the one it sits on.
 */
async function declared(app, scope, name, tag, { others, network = false, take = true }) {
  const seen = await app.run(`(() => {
    const dts = [...document.querySelectorAll(${J(`${scope} dt`)})], keys = dts.map((d) => d.textContent);
    const from = keys.indexOf("Other machines"), group = ${J(["Other machines", "Helper programs", ...(network ? ["Network"] : []), "Extra ports"])};
    const wrong = [];
    if (from < 0 || group.some((k, i) => keys[from + i] !== k) || (!${network} && keys.includes("Network"))) return { wrong: ["facts are " + keys.join(", ")] };
    const dd = (k) => dts[keys.indexOf(k)].nextElementSibling;
    const helpers = dd("Helper programs"), ports = dd("Extra ports");
    const words = (e) => e.innerText.replace(/\\s+/g, " ").trim();
    // The middle of the group in the middle of what scrolls it: the confirm's body, the page's own column, else the window.
    const first = dts[from];
    let box = first.parentElement;
    while (box && !(box.scrollHeight > box.clientHeight + 8 && /auto|scroll/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
    const last = ports.nextElementSibling?.matches(".u-facts-h") ? ports.nextElementSibling : ports;
    const mid = (first.getBoundingClientRect().top + last.getBoundingClientRect().bottom) / 2;
    const seenIn = box && box !== document.scrollingElement && box !== document.body ? box.getBoundingClientRect() : { top: 0, bottom: innerHeight };
    (box ?? window).scrollBy({ top: mid - (seenIn.top + seenIn.bottom) / 2, behavior: "instant" });
    const top = first.getBoundingClientRect().top, bottom = last.getBoundingClientRect().bottom;
    if (${take} && (top < seenIn.top || bottom > seenIn.bottom)) wrong.push("the group is not all on the screen: " + Math.round(top) + " to " + Math.round(bottom));
    const other = words(dd("Other machines"));
    if (!(${J(others)}.endsWith(" ") ? other.startsWith(${J(others)}) : other === ${J(others)})) wrong.push("Other machines says " + other);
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

/** Approve's confirm as it opens, not scrolled: its last extra port is clear of the fade over what is still below. */
async function clearOfFade(app, name, tag) {
  const said = await app.run(`(() => {
    const e = document.querySelector('.u-confirm > .u-sheet-b'), last = [...(e?.querySelectorAll('.um-int-runs-port') ?? [])].at(-1);
    if (!last) return 'no extra ports';
    if (e.scrollTop !== 0) return 'scrolled by ' + e.scrollTop;
    const fade = e.getBoundingClientRect().bottom - parseFloat(getComputedStyle(e).getPropertyValue('--um-cf-more')), end = last.getBoundingClientRect().bottom;
    return end <= fade ? { room: Math.round(fade - end) } : 'the last extra port ends at ' + Math.round(end) + ', under the fade from ' + Math.round(fade);
  })()`);
  if (typeof said?.room === "number") console.log(`shots: ${name}-${tag}: the last extra port is ${said.room}px above the fade`);
  else failed.push(`${name}-${tag}: ${said ?? "not read"}`);
}

async function walk(app, tag) {
  const page = `!!document.querySelector('.us-page #us-t')?.textContent`;
  // Add custom plugin: a file checked, what it adds and what it runs, Add plugin under them.
  await settings(app, "integrations", "plugins", "add");
  await app.until(`${page} && !!document.querySelector('.um-int-add input, .um-int-add textarea')`, 12_000).catch(() => {});
  await app.run(`(() => { const i = document.querySelector('.um-int-add input, .um-int-add textarea'); if (!i) return false; i.focus(); i.value = '~/weatherdesk/pill-plugin.json'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await press(app, ".um-int-add", "Check file");
  await shot(app, "a-add-plugin-checked", `!!document.querySelector('.um-int-runs-sec')`, tag);
  if (await scrollTo(app, ".um-int-runs-sec")) await shot(app, "a-add-plugin-runs", null, tag);
  await app.run(`(() => { const b = [...document.querySelectorAll('.um-int-add-out .us-acts button')].at(-1); b?.scrollIntoView({ block: 'end' }); return !!b; })()`);
  await shot(app, "a-add-plugin-runs-end", null, tag);
  await declared(app, ".um-int-runs-sec", "a-add-plugin", tag, { others: "Can call it through ", network: true });
  // The file changed on its machine after the check: Add is refused, the check cleared, Check file the primary again.
  await app.run(`globalThis.__cpAddChanged = true`);
  await press(app, ".um-int-add-out", "Add plugin");
  await app.run(`window.scrollTo(0, 0)`);
  await shot(app, "a-add-plugin-changed", `document.body.textContent.includes('The file changed after it was checked') && !document.querySelector('.um-int-runs-sec')`, tag);
  await app.run(`globalThis.__cpAddChanged = false`);

  // The plugin's page, in test: Approve, What it runs; then Approve's confirm.
  await settings(app, "integrations", "plugins", "com.example.weatherdesk");
  await shot(app, "c-plugin-page", `${page} && !!document.querySelector('#plg-runs')`, tag);
  if (await scrollTo(app, "#plg-runs")) await shot(app, "c-plugin-runs", null, tag);
  await declared(app, ".um-int-runs-sec", "c-plugin", tag, { others: "Cannot call it until approved", network: true });
  await app.run(`window.scrollTo(0, 0)`);
  if (await press(app, ".us-page", "Approve")) {
    await shot(app, "c-plugin-approve", `!!document.querySelector('.u-sheet .um-int-runs-cf')`, tag);
    await clearOfFade(app, "c-plugin-approve", tag);
    await declared(app, ".um-int-runs-cf", "c-plugin-approve", tag, { others: "Can call it through " });
  } else missed.push(`c-plugin-approve-${tag}: no Approve`);
  await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet button')].find((b) => b.textContent.trim() === 'Cancel'); b?.click(); return !!b; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});

  // m3: a connection whose plugin the hub no longer keeps: an error, removable.
  await settings(app, "integrations", "plugins", "com.example.lost");
  await shot(app, "c-plugin-orphan", page, tag);
  await settings(app, "integrations");
  await shot(app, "a-root-with-plugins", `${page} && document.body.textContent.includes('Weatherdesk')`, tag);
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
  // Approved and off: the ports and helper programs stay, to read before it is turned on again; the hosts go.
  await declared(app, ".um-int-runs-sec", "g-host-off", tag, { others: "Cannot call it", take: false });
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
  await declared(app, ".um-int-runs-sec", "g-host-on", tag, { others: "Can call it through ", network: true, take: false });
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
  // `#plg-runs` is the section's heading (LSection): the facts are in the section it labels.
  const runs = `(document.querySelector('#plg-runs')?.closest('section')?.textContent ?? '')`;
  if (made[DIATOOLS]) {
    await settings(app, "integrations", "plugins", DIATOOLS);
    await app.until(`!!document.querySelector('#plg-host')`, 12_000).catch(() => {});
    await scrollTo(app, "#plg-host");
    await shot(app, "h-local-mcp-on", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);
    await scrollTo(app, "#plg-runs");
    await shot(app, "h-local-mcp-runs", `${runs}.includes('not sandboxed')`, tag);
  } else missed.push(`h-local-mcp-${tag}: no connection`);
  if (made[GONEDESK]) {
    await settings(app, "integrations", "plugins", GONEDESK);
    await app.until(`!!document.querySelector('#plg-host')`, 12_000).catch(() => {});
    await scrollTo(app, "#plg-host");
    await shot(app, "h-local-mcp-gone", `${caption}.includes('is gone') && ${runs}.includes('Cannot call it') && !${runs}.includes('Can call it through')`, tag);
  } else missed.push(`h-local-mcp-gone-${tag}: no connection`);
  if (made[RELAYDOCS]) {
    await settings(app, "integrations", "plugins", RELAYDOCS);
    await app.until(`!!document.querySelector('#plg-runs')`, 12_000).catch(() => {});
    // A hosted server has no Runs on section and no switch: the hub calls it for every machine.
    await shot(app, "h-remote-mcp", `!document.querySelector('#plg-host') && !document.querySelector('${HOST}') && !${SWITCH} && ${runs}.includes('Hosted server, all machines')`, tag);
    await scrollTo(app, "#plg-runs");
    await shot(app, "h-remote-mcp-runs", `${runs}.includes('Hosted server, all machines') && ${runs}.includes('token_access_type=offline')`, tag);
    // Its end: past the phone's dock, whose tokens it accepts.
    if (!(await factAt(app, "Accepts tokens for"))) missed.push(`h-remote-mcp-runs-end-${tag}: no Accepts tokens for`);
    await shot(app, "h-remote-mcp-runs-end", null, tag);
  } else missed.push(`h-remote-mcp-${tag}: no connection`);
}

/** The end of a page: the fact named `k` brought to the middle of the screen, clear of the phone's dock. */
const factAt = (app, k) => app.run(`(() => { const e = [...document.querySelectorAll('.um-int-runs-sec dt')].find((d) => d.textContent === ${J(k)}); e?.scrollIntoView({ block: 'center' }); return !!e; })()`);

/** Each plugin in test, its page's What it runs and Approve's confirm; a long confirm scrolled to its end, its buttons where they were. */
async function signIns(app, tag) {
  for (const [id, name, , , execution] of IN_TEST) {
    const slug = name.toLowerCase().replace(" ", "-");
    await settings(app, "integrations", "plugins", id);
    await app.until(`!!document.querySelector('#plg-runs') && document.querySelector('.us-page #us-t')?.textContent.includes(${J(name)})`, 12_000).catch(() => {});
    if (!(await factAt(app, execution.mode === "remote_mcp" ? "Sign-in parameters" : "Sign-in addresses"))) missed.push(`i-${slug}-${tag}: no sign-in facts`);
    await scrollTo(app, "#plg-runs");
    await shot(app, `i-${slug}-runs`, null, tag);
    await factAt(app, "Scopes");
    await shot(app, `i-${slug}-scopes`, null, tag);
    if (execution.mode !== "remote_mcp") await declared(app, ".um-int-runs-sec", `i-${slug}`, tag, { others: "Cannot call it until approved", network: true });
    await app.run(`window.scrollTo(0, 0)`);
    if (!(await press(app, ".us-page", "Approve"))) {
      missed.push(`i-${slug}-approve-${tag}: no Approve`);
      continue;
    }
    await shot(app, `i-${slug}-approve`, `!!document.querySelector('.u-sheet .um-int-runs-cf')`, tag);
    if (execution.mode !== "remote_mcp") await clearOfFade(app, `i-${slug}-approve`, tag);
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
    }
    const after = await app.run(at);
    if (execution.mode !== "remote_mcp") await declared(app, ".um-int-runs-cf", `i-${slug}-approve`, tag, { others: "Can call it through " });
    if (!before?.[1] || J(before) !== J(after)) missed.push(`i-${slug}-approve-${tag}: the buttons moved or are off the screen (${J(before)} then ${J(after)})`);
    if (id === LONGFORM && tag.startsWith("phone") && !scrolls) missed.push(`i-${slug}-approve-${tag}: the longest confirm does not scroll`);
    await press(app, ".u-sheet", "Cancel");
    await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  }
}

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
    const made = Object.fromEntries([DIATOOLS, GONEDESK, RELAYDOCS].map((id) => [id, connect(id)]));
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB(studio) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await wait(400);
      await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`);
      if (conn) await host(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode, conn).catch((e) => missed.push(`g-host-${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
      else missed.push(`g-host-${view}-${mode}: no connection`);
      await signIns(app, `${view}-${mode === "ink" ? "dark" : "light"}`).catch((e) => missed.push(`i-${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
      await kinds(app, `${view}-${mode === "ink" ? "dark" : "light"}`, made).catch((e) => missed.push(`h-${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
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
