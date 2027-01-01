// Settings → Integrations, Wave B (INTEGRATIONS_UNIFIED_SPEC; board waves/active #13116): the catalog and the words
// every screen of the area shares, with no page. The eight categories and their shelves, everyday things first; the
// bundled roster read from the shipped manifests and held to them (every shipped manifest built in, Browser Use Cloud shipping on its API-key server);
// the search of B0.6 Rev 2 (words cut at anything that is not a letter or a digit, five tiers of rank, the shelf's own
// name as the tie-break, the other name a result was found by); the state words, worst first; levels held to what a
// manifest offers (#11966); a place's access in words; a sign-in page's address filled only when safe; an address part
// for a name; and the sealed field's contract as Track 5 locked it. The surfaces' own tests are beside this one
// (`integrations-wave-b-*.test.mjs`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const PLUGINS = resolve(here, "../../../plugins/integrations");
// The manifests shipped, counted from their folder: a branch that adds one changes no number here, so two such
// branches never meet in this file. The floor only catches the catalog going missing.
const SHIPPED = readdirSync(PLUGINS, { withFileTypes: true }).filter((d) => d.isDirectory() && existsSync(join(PLUGINS, d.name, "pill-plugin.json"))).length;
const SHIPPED_AT_LEAST = 80;
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");

const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);
const items = CAT.map(C.findableEntry);
const names = (q) => C.search(items, q).map((f) => byId(f.key)?.name);
const first = (q) => C.search(items, q)[0];

// ------------------------------------------------------------------ the catalog

test("the eight categories, everyday things first, each with its shelves as the spec names them", () => {
  assert.deepEqual(C.CATEGORY_IDS, ["everyday_personal", "files_documents", "web_media_design", "projects_tasks", "business_finance", "security_privacy", "research_data", "software_cloud"]);
  assert.equal(C.FIRST_CATEGORY, "everyday_personal");
  assert.deepEqual(
    C.CATEGORIES.map((c) => c.name),
    ["Everyday & Personal", "Files, Notes & Documents", "Web, Media & Design", "Projects & Tasks", "Business, Finance & Sales", "Security & Privacy", "Research & Data", "Software & Cloud"],
  );
  assert.deepEqual(C.categoryOf("projects_tasks").groups, [], "Projects & Tasks is one flat list");
  assert.deepEqual(C.categoryOf("software_cloud").groups.map((g) => g.name), ["Code", "Cloud & Servers", "App Hosting", "Databases", "Monitoring & Testing"]);
  for (const c of C.CATEGORIES) for (const w of [c.name, ...c.groups.map((g) => g.name)]) assert.ok(!/[·•]/.test(w), w);
});

test("the bundled roster is the shipped manifests, trimmed, and up to date with them", () => {
  const folders = readdirSync(PLUGINS, { withFileTypes: true }).filter((d) => d.isDirectory() && existsSync(join(PLUGINS, d.name, "pill-plugin.json"))).map((d) => d.name).sort();
  assert.deepEqual(BUNDLED_MANIFESTS.map((m) => m.folder), folders);
  execFileSync(process.execPath, [resolve(here, "../tools/gen-integrations-roster.mjs"), "--check"], { stdio: "pipe" });
  // A source a way is set up from names the field it copies, which may be called `client_id`: a name, never an id.
  const names = [];
  const text = JSON.stringify(BUNDLED_MANIFESTS, (k, v) => (k === "import_from" ? void names.push(...v.flatMap((s) => [...Object.entries(s.fields).flat(), ...s.secrets])) : v));
  for (const name of names) assert.match(name, /^[a-z][a-z0-9_]*$/, "a field's or a secret's name alone");
  for (const dropped of ["agent_hints", "download_urls", "blocked_subcommands", "command_args", "event_schema", "client_secret", "token_url", "authorize_url", "login_args", "pair_args"]) assert.ok(!text.includes(`"${dropped}":`), `${dropped} is not shipped to the screen`);
  // A client ID is what the sign-in sheet reads to know whose client a hosted server is signed in to with: kept there
  // alone, as its manifest writes it, and never an `oauth_pkce` app's.
  const waysOf = (m) => [m.auth ?? {}, ...(m.auth?.providers ?? [])];
  let kept = 0;
  for (const m of BUNDLED_MANIFESTS) {
    const shipped = JSON.parse(readFileSync(join(PLUGINS, m.folder, "pill-plugin.json"), "utf8"));
    const ids = waysOf(m).map((w) => w.remote_mcp_oauth?.client_id);
    assert.deepEqual(ids, waysOf(shipped).map((w) => w.remote_mcp_oauth?.client_id), m.folder);
    kept += ids.filter(Boolean).length;
  }
  assert.equal(text.split('"client_id":').length - 1, kept, "client_id is shipped nowhere else");
});

test("every shipped manifest is bundled, all but the held-back are built in, and Browser Use Cloud ships on its API-key server (IC-3)", () => {
  assert.ok(SHIPPED >= SHIPPED_AT_LEAST, `${SHIPPED} manifests shipped`);
  assert.equal(BUNDLED_MANIFESTS.length, SHIPPED);
  // The held-back built-ins, each by its catalog id and its manifest's (`integrations-hidden.test.mjs` names them).
  assert.equal(CAT.length, SHIPPED - C.HIDDEN_CATALOG_IDS.size / 2);
  const bu = BUNDLED_MANIFESTS.find((m) => m.folder === "browser-use-cloud");
  assert.ok(bu && bu.id === "dev.pill.browser-use-cloud", "it ships");
  assert.equal(bu.runtime.mode, "remote_mcp");
  assert.equal(bu.auth.flow, "api_key_guided");
  assert.ok(byId("browser-use-cloud"), "in the catalog");
  assert.ok(C.search(items, "browser use cloud").some((f) => f.key === "browser-use-cloud"), "found by its name");
});

test("a vault's word comes from what it hands back: OpenBao's unlock token, Bitwarden's master password", () => {
  const way = (id) => BUNDLED_MANIFESTS.find((m) => m.folder === id).auth.vault;
  assert.equal(way("openbao").session_env, "BAO_TOKEN", "the roster keeps vault.session_env");
  assert.equal(way("bitwarden").session_env, "BW_SESSION");
});

test("one rule for an entry whose every profile keeps its own machine (Rulings 8 and 43)", () => {
  for (const id of ["your-browser", "docker", "tailscale", "imessage"]) assert.equal(C.eachMachine(byId(id)), true, id);
  for (const id of ["github", "notion", "better-stack"]) assert.equal(C.eachMachine(byId(id)), false, id);
  for (const f of ["SetupSheet.tsx", "Detail.tsx"]) assert.doesNotMatch(source(`settings/integrations/${f}`), /e\.perMachine \|\||\(e\.perMachine\b|if \(e\.perMachine/, `${f} reads eachMachine, not perMachine alone`);
});

test("a hosted server is said by where it runs, never by who runs it: not its namesake, not its source's GitHub owner", () => {
  const remote = CAT.filter((e) => e.tier === "remote");
  assert.ok(remote.length > 0);
  for (const e of remote) {
    const vendor = ["jira", "confluence"].includes(e.id) ? "Atlassian" : e.name;
    assert.equal(C.vendorOf(e), vendor);
    // A server the member runs (`allow_custom_host`, Splunk's) is theirs, never the vendor's.
    const on = C.runsOn(e, { id: "k", integration_id: e.id }, [], []);
    if (e.runs.customHost) assert.equal(on, "Your server");
    // Google Workspace's nine servers, or a company's own subdomain before one is typed: no one address yet.
    else if (!e.runs.host || C.pinnedSubdomain(e.runs.host, e.setup)) assert.equal(on, "Hosted server", e.id);
    else assert.match(on, /^[a-z0-9-]+(\.[a-z0-9-]+)+$/, `${e.id}: its address, filled in`);
    assert.equal(C.licenseSays(e), e.runs.customHost ? "Run on your own server" : "Run on a hosted server");
  }
  assert.ok(remote.some((e) => e.runs.customHost), "Splunk: the member's own server");
  assert.deepEqual(remote.filter((e) => !e.runs.customHost && !e.runs.host).map((e) => e.id), ["google-workspace"], "every other one has an address to say");
  assert.doesNotMatch(source("settings/integrations/SetupSheet.tsx"), /cap\(e\.runs\.by\)/);
});

test("Jira and Confluence are Atlassian's hosted server: one sign-in, nothing to type, Read-only or Standard", () => {
  for (const id of ["jira", "confluence"]) {
    const m = BUNDLED_MANIFESTS.find((x) => x.folder === id);
    assert.equal(m.auth.flow, "remote_mcp_oauth", id);
    assert.deepEqual([m.auth.fields ?? [], m.auth.secrets ?? [], m.auth.providers ?? []], [[], [], []], `${id}: no field to fill`);
    assert.equal(m.runtime.execution_locality, "hub_direct", id);
    const e = byId(id);
    assert.equal(e.tier, "remote", id);
    assert.equal(e.runs.host, "mcp.atlassian.com", id);
    assert.deepEqual(e.levels, ["read_only", "standard"], id);
    assert.equal(e.proxyOptIn, false, `${id}: it runs on no machine of ours`);
    assert.equal(C.eachMachine(e), false, id);
  }
  // One search finds both by the name they share.
  const found = C.search(items, "atlassian").map((f) => f.key);
  assert.ok(found.includes("jira") && found.includes("confluence"), found.join(" "));
});

test("counts are computed from the catalog: every entry on one of the eight shelves, the note adds up", () => {
  const visible = BUNDLED_MANIFESTS.filter((m) => !C.HIDDEN_CATALOG_IDS.has(m.folder));
  assert.equal(CAT.length, visible.length);
  const sum = C.CATEGORY_IDS.reduce((n, id) => n + C.inCategory(CAT, id).length, 0);
  assert.equal(sum, CAT.length, "one shelf each (open point 29)");
  assert.equal(C.catalogNote(CAT.length, 2), `${CAT.length} built in, 2 of your own`);
  assert.equal(C.catalogNote(CAT.length, 0), `${CAT.length} built in`);
});

test("an entry reads as a member reads it: display_name first, the tool under What runs, the told-apart pair", () => {
  const ff = byId("ffmpeg");
  assert.equal(ff.name, "Audio & Video Converter");
  assert.equal(ff.runs.name, "FFmpeg");
  assert.deepEqual(C.toolSays(ff), { name: "FFmpeg" }, "the program is the same word");
  assert.deepEqual(C.toolSays(byId("your-browser")), { name: "BrowserSkill", program: "bsk" });
  assert.deepEqual(C.toolSays(byId("github")), { program: "gh" });
  assert.equal(byId("github").name, "GitHub");
  assert.equal(byId("blender").name, "Blender");
  // The two browsers say so of each other (4.1, B0.6b).
  assert.equal(byId("your-browser").instead.id, "agent-browser");
  assert.equal(byId("agent-browser").name, "Web Browser");
  assert.equal(byId("your-browser").auth, "extension_pair");
  assert.equal(byId("your-browser").perMachine, true);
  assert.equal(byId("your-browser").proxyOptIn, true);
  assert.equal(byId("docker").proxyOptIn, true, "Ruling 42: the machine-bound three");
  assert.equal(byId("tailscale").proxyOptIn, true);
  assert.equal(byId("aws").proxyOptIn, true, "on by default, the owner's switch");
  assert.deepEqual([byId("vercel").proxyAllowed, byId("vercel").proxyOptIn], [true, true], "#14665: the owner's switch kept");
  assert.deepEqual([byId("docker").proxyAllowed, byId("openscad").proxyAllowed], [true, true], "#26009: a manifest can no longer shut it");
  assert.equal(byId("notion").proxyOptIn, false, "a vendor's own server has none");
  assert.equal(byId("imessage").perMachine, true);
  assert.deepEqual(byId("imessage").os, ["macOS"]);
  assert.equal(byId("notion").tier, "remote");
  assert.equal(byId("notion").runs.host, "mcp.notion.com");
  assert.equal(C.licenseSays(byId("your-browser")), "Open source, MIT");
  // Several ways in.
  for (const id of ["gitlab", "emails", "vdirsyncer"]) assert.equal(byId(id).auth, "providers", id);
  assert.equal(byId("wp-cli").auth, "none", "WP-CLI reads no password: a folder or SSH, with nothing to sign in to");
  // Every kind the catalog uses is one of the ten, or several ways in.
  const kinds = new Set(CAT.map((e) => e.auth));
  for (const k of kinds) assert.ok(k === "providers" || ["none", "oauth_pkce", "device_code", "api_key_guided", "session_vault", "remote_mcp_oauth", "browser_session", "qr_code", "local_permission", "extension_pair"].includes(k), k);
});

test("the shelf's order is the roster's, not the alphabet's: everyday first, a plugin after the built-ins", () => {
  const ep = C.inCategory(CAT, "everyday_personal").map((e) => e.id);
  assert.ok(ep.indexOf("emails") >= 0 && ep.indexOf("emails") < ep.indexOf("wacli") && ep.indexOf("wacli") < ep.indexOf("imessage"), ep.join(" "));
  const web = C.inCategory(CAT, "web_media_design").filter((e) => e.group === "web").map((e) => e.name);
  assert.deepEqual(web.slice(0, 2), ["Web Browser", "Your Browser"], "read one under the other on the Web shelf");
  const code = C.inCategory(CAT, "software_cloud").filter((e) => e.group === "code").map((e) => e.id);
  // The roster's two first, then everything else on the shelf by name: the CI services (Buildkite, CircleCI), another
  // forge (Forgejo), then the workflow linter (Workflow File Checks).
  assert.deepEqual(code, ["github", "gitlab", "buildkite", "circleci", "forgejo", "actionlint"]);
  const rest = C.inCategory(CAT, "software_cloud").filter((e) => e.group === "code").slice(2).map((e) => e.name);
  assert.deepEqual(rest, [...rest].sort((a, b) => a.localeCompare(b)), "after the roster's own, by name");
});

// ------------------------------------------------------------------ the search (5.1, B0.6 Rev 2)

test("search: a word begins a word or a part of a joined name, and every word must be found", () => {
  const git = names("git");
  assert.deepEqual(git.slice(0, 2).sort(), ["GitHub", "GitLab"]);
  assert.ok(!git.includes("DigitalOcean"), "git does not find DigitalOcean");
  assert.deepEqual(C.search(items, "++"), [], "only marks typed find nothing");
  assert.deepEqual(C.search(items, ""), []);
  assert.equal(C.resultsSay(0), "No results");
  assert.equal(C.resultsSay(1), "1 result");
  assert.equal(C.resultsSay(3), "3 results");
});

test("search: a name written with a hyphen or a stop is found as written, and so is one in capitals", () => {
  assert.equal(byId(first("diff-pdf").key).name, "PDF Comparison");
  assert.equal(byId(first("wp-cli").key).name, "WordPress");
  assert.equal(byId(first("10-K").key).name, "SEC Filings");
  assert.equal(byId(first("cal.com").key).name, "Cal.com");
  assert.equal(first("cal.com").rank, 0);
  assert.equal(byId(first("FFMPEG").key).name, "Audio & Video Converter");
});

test("search: found by another name, it says so as written; where the row's own words answer, nothing is added", () => {
  for (const [q, name, by] of [["ffmpeg", "Audio & Video Converter", "FFmpeg"], ["webdav", "Nextcloud Files", "WebDAV"], ["terraform", "OpenTofu", "Terraform"], ["wp-cli", "WordPress", "WP-CLI"], ["10-K", "SEC Filings", "10-K"]]) {
    const f = first(q);
    assert.equal(byId(f.key).name, name, q);
    assert.equal(f.rank, 3, q);
    assert.equal(f.by, by, q);
  }
  const obsidian = C.search(items, "obsidian").find((f) => f.key === "notesmd");
  assert.equal(obsidian.by, "", "its line already says Obsidian");
});

test("search: five tiers of rank, then the shelf's own name, then the catalog's order", () => {
  assert.equal(first("github").rank, 0);
  // "vault" lists the password vaults before a folder of notes that is also called a vault.
  const vault = names("vault");
  assert.ok(vault.indexOf("Bitwarden") < vault.indexOf("Local Notes") && vault.indexOf("OpenBao") < vault.indexOf("Local Notes"), vault.join(", "));
  // "notebooks" lists marimo before a tool that turns notebooks into reports.
  const nb = names("notebooks");
  assert.ok(nb.indexOf("marimo") < nb.indexOf("Quarto"), nb.join(", "));
  // A job's words stay findable under a tool's own name.
  assert.ok(names("math proof checker").includes("Lean"));
  // The two browsers, read one under the other.
  const browser = names("browser");
  assert.ok(browser.includes("Web Browser") && browser.includes("Your Browser"));
  // A name said whole leads a longer name it begins: Figma before Figma Code Connect, and each by its own name.
  assert.equal(first("figma")?.key, "figma");
  assert.equal(first("figma code connect")?.key, "figma-code-connect");
  // Every name finds its entry, first for its own name.
  for (const e of CAT) assert.equal(first(e.name)?.key, e.id, e.name);
  for (const e of CAT) for (const o of C.others(e)) assert.ok(C.search(items, o).some((f) => f.key === e.id), `${o} finds ${e.name}`);
});

test("search: a member's plugin is found by its name, line, program and other names, and on its shelf", () => {
  // Gogs: a forge with no built-in (Forgejo is one), so its plugin is the only answer to its own name.
  const p = { id: "gogs", name: "Gogs", line: "Repositories on your own forge", cat: "software_cloud", group: "code", aliases: ["Gogs Git"], type: "cli", program: "gogs-cli", state: "test" };
  const all = [...items, C.findablePlugin(p)];
  assert.equal(C.search(all, "gogs")[0].key, "plugin:gogs");
  assert.equal(C.search(all, "gogs git")[0].by, "Gogs Git");
  // The built-in Forgejo, by its name and by its other name.
  assert.equal(C.search(all, "forgejo")[0].key, "forgejo");
  assert.equal(C.search(all, "gitea")[0].by, "Gitea");
  // Found by its tier's word: Custom.
  assert.ok(C.search(all, "custom").some((f) => f.key === "plugin:gogs"));
});

// ------------------------------------------------------------------ state words (4)

const M = (over = {}) => ({ id: "nod_a", name: "Mac Studio", os: "macOS", connected: true, hub: true, sandboxes: false, screen: true, ...over });
const K = (over = {}) => ({ id: "icn_1", integration_id: "github", default_node_id: "nod_a", ...over });
const P = (over = {}) => ({ id: "ipf_1", integration_id: "github", name: "Work", slug: "work", auth_state: "ok", capability_tier: "standard", ...over });

test("states, the worst first, in three words: away hides the rest; signed out; a browser not paired; Locked; Connected", () => {
  const gh = byId("github");
  assert.deepEqual(C.health(gh, undefined, [], [M()]), { word: "", fault: false, why: "" });
  assert.equal(C.health(gh, K(), [P()], [M()]).word, "Connected");
  assert.equal(C.health(byId("ffmpeg"), K({ integration_id: "ffmpeg" }), [], [M()]).word, "Connected", "nothing to sign in to");
  const away = C.health(gh, K(), [P({ auth_state: "expired" })], [M({ connected: false, seen: 1000 })], 1000 + 12 * 60_000);
  assert.deepEqual([away.word, away.fault, away.status], ["Needs attention", true, "Not answering"]);
  assert.equal(away.why, "Mac Studio is not connected. Last seen 12 min ago.");
  const now = new Date(2026, 11, 27, 12).getTime();
  const seen = (at) => C.health(gh, K(), [P()], [M({ connected: false, seen: at })], now);
  assert.equal(seen(now - 5_000).why, "Mac Studio is not connected. Last seen just now.");
  assert.equal(seen(now - 14 * 86_400_000).why, "Mac Studio is not connected. Last seen 13 Dec.", "from a week on, the date");
  assert.deepEqual(seen(now - 14 * 86_400_000).facts.at(-1), { name: "Last seen", value: "13 Dec" });
  for (const none of [undefined, 0, Number.NaN]) {
    assert.equal(seen(none).why, "Mac Studio is not connected.", String(none));
    assert.ok(!seen(none).facts.some((f) => f.name === "Last seen"), String(none));
  }
  const out = C.health(gh, K(), [P({ auth_state: "expired" })], [M()]);
  assert.deepEqual([out.word, out.fault, out.fix, out.status], ["Needs attention", true, "Sign in again", "Signed out"]);
  assert.equal(out.why, "Work is signed out.");
  const yb = byId("your-browser");
  const pair = C.health(yb, K({ integration_id: "your-browser" }), [P({ integration_id: "your-browser", name: "Edge", node_id: "nod_a", auth_state: "expired" })], [M()]);
  assert.deepEqual([pair.word, pair.fix, pair.status], ["Needs attention", "Pair again", "Not paired"]);
  const edge = P({ integration_id: "your-browser", name: "Edge", node_id: "nod_a", fields: { browser_id: "edge-1" } });
  // Whether a browser answers is what its machine's checklist and tests say, handed in: never a field of the row.
  assert.equal(C.health(yb, K({ integration_id: "your-browser" }), [edge], [M()]).word, "Connected", "nothing heard: no fault");
  const mute = C.health(yb, K({ integration_id: "your-browser" }), [edge], [M({ name: "Sam's MacBook Pro" })], Date.now(), (p) => (p.fields?.browser_id === "edge-1" ? false : undefined));
  assert.deepEqual([mute.word, mute.fault, mute.status], ["Needs attention", true, "Not answering"]);
  assert.equal(mute.why, "Edge did not answer on Sam's MacBook Pro. Open it, then test again.");
  const bw = byId("bitwarden");
  const locked = C.health(bw, K({ integration_id: "bitwarden", vault_state: { state: "locked" } }), [P({ integration_id: "bitwarden" })], [M()]);
  // No "Unlock" is offered that cannot unlock: the master password would have to be sent (6.2, P1-5).
  assert.deepEqual([locked.word, locked.fault, locked.fix, locked.status, locked.notYet], ["Disconnected", false, undefined, "Locked", true]);
  assert.equal(locked.why, "Pill cannot unlock it from here yet.", "a hub that does not offer the unlock per lease");
  // NI-W4: where it is offered, it stands locked and unlocks each time in Inbox, said as tokens, never a sentence.
  const vaultAt = (...states) => C.health(bw, K({ integration_id: "bitwarden", vault_state: { state: "locked" } }), states.map((auth_state, i) => P({ integration_id: "bitwarden", id: `ipr_${i}`, name: `Vault ${i + 1}`, auth_state })), [M()], Date.now(), undefined, true);
  assert.deepEqual(vaultAt("locked", "ok"), { word: "Connected", fault: false, why: "Unlocks each time in Inbox", status: "Locked" });
  // A second profile with something of its own to say is never hidden behind a vault at rest.
  for (const [state, word] of [["unreachable", "Unreachable"], ["unchecked", "Unchecked"], ["a_state_from_later", "Unchecked"], ["expired", "Signed out"], ["permission_revoked", "Not allowed"], ["missing_binary", "Not installed"]]) {
    for (const order of [["locked", state], [state, "locked"]]) {
      const h = vaultAt(...order);
      assert.equal(h.status, word, order.join());
      assert.notEqual(h.word, "Connected", order.join());
      assert.ok(h.why.includes(`Vault ${order.indexOf(state) + 1}`), `${order}: named, ${h.why}`);
    }
  }
  assert.deepEqual(C.VAULT_LOCKED, { word: "Locked", how: "Unlocks each time in Inbox" });
  assert.ok(C.isLeaseVault(bw) && C.isLeaseVault(byId("openbao")) && !C.isLeaseVault(byId("github")));
  // A vendor's own server never waits on a machine.
  assert.equal(C.health(byId("notion"), K({ integration_id: "notion", default_node_id: undefined }), [P({ integration_id: "notion" })], []).word, "Connected");
  for (const h of [away, out, pair, mute, locked]) assert.ok(!/[·•]/.test(`${h.word} ${h.why}`));
});

test("a plugin: waiting for approval while in test, away when its machine is; the area's sentence for the sidebar", () => {
  const p = { id: "x", name: "Weatherdesk", line: "", type: "cli", node: "nod_a", state: "test" };
  const says = (h) => [h.word, h.fault, h.status, h.notYet];
  assert.deepEqual(says(C.pluginHealth(p, [M()])), ["Disconnected", false, "Waiting for approval", true]);
  assert.deepEqual(says(C.pluginHealth({ ...p, state: "ok" }, [M()])), ["Connected", false, undefined, undefined]);
  assert.deepEqual(says(C.pluginHealth(p, [M({ connected: false })])), ["Needs attention", true, "Not answering", undefined]);
  assert.deepEqual(says(C.pluginHealth({ ...p, state: "error" }, [M()])), ["Needs attention", true, "Not working", undefined]);
  const ok = { word: "Connected", fault: false, why: "" };
  const bad = { word: "Needs attention", fault: true, why: "" };
  assert.deepEqual(C.areaSays([]), { waits: 0, says: "Nothing connected" });
  assert.deepEqual(C.areaSays([ok, ok]), { waits: 0, says: "2 connected" });
  assert.deepEqual(C.areaSays([bad, ok]), { waits: 1, says: "Needs attention" });
  assert.deepEqual(C.areaSays([bad, bad, ok]), { waits: 2, says: "2 need attention" });
});

test("the reason beside the state: short for a second line, in full for a hover, never on what is connected", () => {
  const gh = byId("github");
  const two = [P({ auth_state: "expired" }), P({ id: "ipf_2", name: "Personal", auth_state: "expired" })];
  const at = (ps) => C.health(gh, K(), ps, [M()]);
  const says = (h) => [C.statusShort(h), C.statusHint(h)];
  assert.deepEqual(says(at([P()])), ["", ""]);
  assert.deepEqual(says(at(two)), ["Signed out", "Work and Personal are signed out."], "a sentence that says it stands alone");
  assert.deepEqual(says(at([P({ auth_state: "missing_binary" })])), ["Not installed", "Not installed: Work"]);
  assert.deepEqual(says(at([])), ["Not signed in", "Not signed in"]);
  assert.deepEqual(says(C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "test" }, [])), ["Waiting for approval", "Waiting for approval"]);
  // Whose it is stands after a colon, however the profile's name ends; a sentence stands on its own.
  assert.equal(C.statusHint(at([P({ name: "Acme Inc.", auth_state: "missing_binary" })])), "Not installed: Acme Inc.");
  assert.equal(C.statusHint(at([P({ name: "Acme Inc.", auth_state: "unchecked" })])), "Unchecked: Acme Inc.");
  assert.equal(C.statusHint(C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "error" }, [])), "Not working. Remove it, then add it again.");
  // A custom connection from before the integrations says its reason as its why.
  assert.deepEqual(says({ word: "Disconnected", why: "Waiting for approval" }), ["Waiting for approval", "Waiting for approval"]);
  assert.equal(C.withReason("Work, on Mac Studio", "Signed out"), "Work, on Mac Studio, signed out");
  assert.equal(C.withReason("On Mac mini", "MCP server didn't answer"), "On Mac mini, MCP server didn't answer", "an acronym keeps its case");
  assert.equal(C.withReason("", "Signed out"), "Signed out");
  assert.equal(C.withReason("Work", undefined), "Work");
  assert.equal(C.withReason("", ""), "");
});

test("where it runs: a hosted server's address, each profile's machine for the per-machine four, the reasons a machine cannot", () => {
  const ms = [M(), M({ id: "nod_b", name: "Build box", os: "Linux", hub: false }), M({ id: "nod_c", name: "Laptop", os: "Windows", hub: false, connected: false })];
  assert.equal(C.runsOn(byId("notion"), K(), [], ms), "mcp.notion.com");
  assert.equal(C.runsOn(byId("frame-io"), K(), [], ms), byId("frame-io").runs.host, "Adobe runs it: its address says no name");
  // A region's or a sandbox's server is the one the profile signed in to, never the default's.
  const pd = (region, id = "ipf_1") => P({ id, integration_id: "pagerduty", ...(region ? { fields: { region } } : {}) });
  assert.equal(C.runsOn(byId("pagerduty"), K(), [pd("")], ms), "mcp.pagerduty.com", "none kept: the way's default");
  assert.equal(C.runsOn(byId("pagerduty"), K(), [pd("eu")], ms), "mcp.eu.pagerduty.com");
  assert.equal(C.runsOn(byId("pagerduty"), K(), [pd("eu"), pd("eu", "ipf_2")], ms), "mcp.eu.pagerduty.com", "said once");
  assert.equal(C.runsOn(byId("pagerduty"), K(), [pd("us"), pd("eu", "ipf_2")], ms), "2 servers", "never two addresses in a column");
  // Its page's own row says the same server, by the same profiles; "Hosted" alone where there is no one address.
  const mix = byId("mixpanel");
  const eu = [P({ integration_id: "mixpanel", fields: { region: "eu" } })];
  assert.equal(C.runsOn(mix, K(), eu, ms), "mcp-eu.mixpanel.com");
  assert.deepEqual(C.serverRow(mix, eu), { says: "mcp-eu.mixpanel.com", address: true }, "never the default region's");
  assert.deepEqual(C.serverRow(mix), { says: "mcp.mixpanel.com", address: true }, "not connected yet: the way's default");
  assert.deepEqual(C.serverRow(mix, []), { says: "mcp.mixpanel.com", address: true });
  assert.deepEqual(C.serverRow(byId("pagerduty"), [pd("us"), pd("eu", "ipf_2")]), { says: "2 servers", address: false });
  assert.deepEqual(C.serverRow(byId("google-workspace")), { says: "Hosted", address: false });
  assert.deepEqual(C.serverRow(byId("splunk"), [P({ fields: { endpoint: "https://acme.splunkcloud.com:8089/services/mcp" } })]), { says: "Your server", address: false });
  assert.equal(C.runsOn(byId("pagerduty"), K(), [pd("gone")], ms), "Hosted server", "an address that cannot be filled is never guessed");
  assert.equal(C.runsOn({ ...byId("notion"), runs: {} }, K(), [], ms), "Hosted server");
  const yb = byId("your-browser");
  assert.equal(C.runsOn(yb, K({ integration_id: "your-browser" }), [P({ node_id: "nod_a" }), P({ id: "ipf_2", node_id: "nod_b" })], ms), "Mac Studio and Build box");
  assert.deepEqual(C.eligible(byId("imessage"), ms).map((e) => e.why), ["", "Needs a Mac", "Needs a Mac"]);
  assert.deepEqual(C.eligible(byId("aws"), ms).map((e) => e.why), ["", "", "Not for Windows"], "the system's reason first");
  assert.deepEqual(C.eligible(byId("github"), ms).map((e) => e.why), ["", "", "Not connected"], "it runs on Windows: only the connection is in the way");
  assert.deepEqual(C.eligible(byId("github"), [M({ os: "Linux", connected: false })]).map((e) => e.why), ["Not connected"]);
  assert.deepEqual(C.eligible(byId("github"), [M({ screen: false })], { screen: true }).map((e) => e.why), ["No screen"]);
  assert.equal(C.eligible(byId("blender"), [M({ id: "w", os: "Windows" })])[0].why, "Not for Windows");
  assert.equal(C.firstHost(byId("github"), ms), "nod_a", "the hub's machine first");
  assert.equal(C.firstHost(byId("github"), ms, { here: "nod_b" }), "nod_b", "where the member is, for what is in their hands");
  assert.deepEqual(["imessage", "aws", "github"].map((id) => C.needs(byId(id))), ["Mac", "Mac or Linux machine", "machine"], "one system, two, any");
});

// ------------------------------------------------------------------ levels (#11966) and access (7.4)

test("a new connection starts at the highest level offered: Admin of three, Standard of two, Read-only of one", () => {
  const three = byId("resend");
  const two = byId("launchdarkly");
  const one = byId("whoop");
  assert.deepEqual([three.levels, two.levels, one.levels], [["read_only", "standard", "admin"], ["read_only", "standard"], ["read_only"]]);
  assert.equal(C.defaultLevel(three), "admin");
  assert.equal(C.defaultLevel(byId("github")), "admin");
  assert.equal(C.defaultLevel(two), "standard");
  assert.equal(C.defaultLevel(one), "read_only");
  assert.equal(C.defaultLevel({ levels: [] }), undefined, "none offered: nothing to pick");
  assert.equal(C.defaultLevel({ levels: ["standard"] }), "standard");
  // The connect sheet's start: nothing asked, the default; asked (a raise, or a second sign-in's own), held to the offer.
  assert.equal(C.startLevel(three, undefined), "admin");
  assert.equal(C.startLevel(two, undefined), "standard");
  assert.equal(C.startLevel(one, undefined), "read_only");
  assert.equal(C.startLevel(three, "read_only"), "read_only", "a kept read-only profile signs in again at read-only, never raised");
  assert.equal(C.startLevel(three, "standard"), "standard");
  assert.equal(C.startLevel(two, "admin"), "standard", "held down to what is offered");
  assert.equal(C.startLevel(one, "standard"), "read_only");
  assert.equal(C.startLevel({ levels: [] }, undefined), undefined);
  const setup = source("settings/integrations/SetupSheet.tsx");
  assert.match(setup, /const keptLevel: Level \| undefined = again \? \(again\.capability_tier \?\? "standard"\) : undefined;/, "a kept profile with no level is standard, never raised");
  assert.match(setup, /createSignal<Level \| undefined>\(raiseTarget \? keptLevel : startLevel\(e, req\.level \?\? keptLevel\), \{ ownedWrite: true \}\)/, "the sheet starts at startLevel; one kept under every level offered stays at its own until the raise is agreed to (#64359)");
  // A second sign-in of a legacy profile that names no level: standard, held to what is offered, never the highest.
  assert.equal(C.startLevel(three, "standard"), "standard");
  assert.equal(C.startLevel(one, "standard"), "read_only");
  assert.match(setup, /const lv = level\(\) \?\? defaultLevel\(e\) \?\? "standard";/, "a project's first access falls back to the default, not Read-only");
  assert.doesNotMatch(setup, /level\(\) \?\? "read_only"/);
  // A kept profile that names no level reads as the hub's own default (standard), never raised to the highest offered.
  assert.equal(C.profileLevel(three, {}), "standard");
  assert.equal(C.profileLevel(one, {}), "read_only");
  assert.equal(C.profileLevel({ levels: [] }, {}), "standard");
  assert.match(source("settings/integrations/Profile.tsx"), /const own = \(\) => profileLevel\(props\.entry, props\.p\);/);
});

test("Linear, Sentry and Supabase sign in on their vendors' own servers: one press, nothing to type, two levels", () => {
  const hosts = { linear: ["mcp.linear.app", "both"], sentry: ["mcp.sentry.dev", "tool_annotations"], supabase: ["mcp.supabase.com", "tool_annotations"] };
  for (const [id, [host, read_only_enforcement]] of Object.entries(hosts)) {
    const m = BUNDLED_MANIFESTS.find((x) => x.folder === id);
    const auth = JSON.parse(readFileSync(join(PLUGINS, id, "pill-plugin.json"), "utf8")).auth;
    // The screen is given the way in, what each level allows in words, that the hub registers the client, and what holds
    // Read-only: no client, address or scope to read or fill.
    assert.deepEqual(m.auth, { flow: "remote_mcp_oauth", permissions: auth.permissions, remote_mcp_oauth: { registration: "dcr", read_only_enforcement } }, id);
    assert.deepEqual(Object.keys(auth.permissions), ["read_only", "standard"], `${id}: words for each level`);
    const shipped = auth.remote_mcp_oauth;
    assert.deepEqual([shipped.registration, shipped.redirect_uri], ["dcr", undefined], `${id}: the hub registers its own client, at its own callback`);
    assert.deepEqual([m.auth.fields ?? [], m.auth.secrets ?? [], m.auth.providers ?? []], [[], [], []], `${id}: no key, token or slug`);
    assert.equal(m.runtime.execution_locality, "hub_direct", id);
    assert.equal(m.binary_name, undefined, `${id}: no program`);
    assert.deepEqual([...new Set((m.triggers ?? []).map((t) => t.kind))], ["mcp_poll"], `${id}: its triggers only poll a tool`);
    const e = C.toEntry(m);
    assert.deepEqual([e.auth, e.tier, e.runs.host], ["remote_mcp_oauth", "remote", host], id);
    assert.deepEqual(e.levels, ["read_only", "standard"], id);
    assert.equal(C.defaultLevel(e), "standard", id);
    // A profile kept from its CLI at Admin signs in again at the highest level offered now.
    assert.equal(C.startLevel(e, "admin"), "standard", id);
    assert.equal(e.proxyOptIn, false, `${id}: a vendor's own server has no other-machines switch`);
    assert.equal(C.runsOn(e, { id: "k", integration_id: id }, [], []), host, id);
  }
  // The manifest names the vendor's published source where there is one; no screen reads it for a hosted server.
  assert.deepEqual(Object.keys(hosts).map((id) => byId(id).runs.source), [undefined, "https://github.com/getsentry/toolkit", "https://github.com/supabase/mcp"]);
});

test("a hosted server's sheet starts from the values its manifest still asks for; a program's from every one kept", () => {
  // Sentry's CLI kept an organization slug: sent back to its hosted server it is refused, and nothing on the sheet shows it.
  assert.deepEqual(C.keptValues(byId("sentry"), { org: "northfield" }), {});
  assert.deepEqual(C.keptValues(byId("posthog"), { host: "https://eu.posthog.com", project_id: "1" }), {}, "PostHog's CLI kept its region and project");
  assert.deepEqual(C.keptValues(byId("intercom"), { region: "eu", org: "northfield" }), { region: "eu" });
  // A site its manifest no longer offers is let go, so the field starts at its default; one still offered stays.
  assert.deepEqual(C.keptValues(byId("datadog"), { site: "ddog-gov.com" }), {});
  assert.deepEqual(C.keptValues(byId("datadog"), { site: "datadoghq.eu" }), { site: "datadoghq.eu" });
  assert.deepEqual(C.keptValues(byId("your-browser"), { browser_id: "b1", browser_app: "chrome" }), { browser_id: "b1", browser_app: "chrome" }, "what a profile is bound to stays");
  assert.deepEqual([C.keptValues(byId("sentry"), undefined), C.keptValues(byId("github"), undefined)], [{}, {}]);
  assert.match(source("settings/integrations/SetupSheet.tsx"), /createSignal<Record<string, string>>\(keptValues\(e, again\?\.fields\), /);
});

test("levels are the manifest's own: a level a manifest does not offer is never offered or kept", () => {
  assert.deepEqual(C.offeredLevels(byId("your-browser")), ["read_only", "standard"]);
  assert.deepEqual(C.offeredLevels(byId("tailscale")), ["read_only"]);
  assert.equal(C.clampLevel(byId("tailscale"), "admin"), "read_only");
  assert.equal(C.clampLevel(byId("your-browser"), "admin"), "standard");
  assert.equal(C.defaultLevel(byId("github")), "admin");
  assert.equal(C.defaultLevel(byId("whoop")), "read_only");
  assert.equal(C.raisingNeedsSignIn("read_only", "standard"), true, "raising signs in again");
  assert.equal(C.raisingNeedsSignIn("admin", "standard"), false, "lowering is at once");
  assert.deepEqual(["read_only", "standard", "admin"].map(C.levelWord), ["Read-only", "Standard", "Admin"]);
});

test("a place's access in words: every profile, named profiles at their level, or none", () => {
  const profiles = [P(), P({ id: "ipf_2", name: "Personal", slug: "personal", capability_tier: "admin" })];
  const atlas = { kind: "project", project: "prj_atlas" };
  assert.equal(C.accessSays(undefined, profiles), "No access");
  assert.equal(C.accessSays({ place: atlas, integration_id: "github", all_profiles: true, max_capability_tier: "read_only" }, profiles), "Every profile, read-only");
  assert.equal(C.accessSays({ place: atlas, integration_id: "github", profiles: [{ profile: "ipf_1", max_capability_tier: "read_only" }] }, profiles), "Work, read-only");
  assert.equal(C.accessSays({ place: atlas, integration_id: "github", profiles: [{ profile: "ipf_1", max_capability_tier: "standard" }, { profile: "ipf_2", max_capability_tier: "read_only" }] }, profiles), "2 profiles");
  assert.equal(C.placeKey({ kind: "home" }), "home");
  assert.equal(C.placeKey(atlas), "prj_atlas");
  assert.equal(C.policyFor([{ place: atlas, integration_id: "github" }], atlas, "github").integration_id, "github");
});

test("places fold together by what each may do, never by its words: two that both say \"2 profiles\" stay apart", async () => {
  const { accessGroups } = await load("settings/integrations/AccessRows", { "../../ui": "", "../DetailParts": "", "../Form": "" });
  const profiles = [P(), P({ id: "ipf_2", name: "Side", slug: "side" })];
  const grants = (work, side) => [{ profile: "ipf_1", max_capability_tier: work }, { profile: "ipf_2", max_capability_tier: side }];
  const at = (i, policy) => ({ pl: { place: { kind: "project", project: `prj_${i}` }, key: `prj_${i}`, name: `Project ${i}` }, says: C.accessSays(policy, profiles), alike: C.accessKey(policy, profiles) });
  const keys = (list) => list.map((x) => x.pl.key);
  const named = (work, side) => ({ integration_id: "github", profiles: grants(work, side) });

  // Four of one and four of the other: the same words, never the same row.
  const mixed = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => at(i, i % 2 ? named("standard", "read_only") : named("read_only", "standard")));
  assert.deepEqual([...new Set(mixed.map((x) => x.says))], ["2 profiles"]);
  const half = accessGroups(mixed);
  assert.deepEqual([keys(half.same), keys(half.apart), half.says], [["prj_0", "prj_2", "prj_4", "prj_6"], ["prj_1", "prj_3", "prj_5", "prj_7"], "2 profiles"]);

  // The same grants in another order, or held to the profile's own level, are the same access.
  const alike = [0, 1, 2, 3, 4, 5, 6].map((i) => at(i, i % 2 ? { integration_id: "github", profiles: grants("admin", "read_only").reverse() } : named("standard", "read_only")));
  assert.deepEqual([keys(accessGroups(alike).same).length, accessGroups(alike).apart], [7, []]);

  // Every profile takes in the ones added later: never folded with the same two by name. A grant to a profile that is
  // gone gives nothing, as no access does.
  assert.notEqual(C.accessKey({ all_profiles: true, max_capability_tier: "standard" }, profiles), C.accessKey(named("standard", "standard"), profiles));
  assert.notEqual(C.accessKey({ all_profiles: true, max_capability_tier: "standard" }, profiles), C.accessKey({ all_profiles: true, max_capability_tier: "read_only" }, profiles));
  assert.equal(C.accessKey({ profiles: [{ profile: "ipf_gone", max_capability_tier: "standard" }] }, profiles), C.accessKey(undefined, profiles));
  // Something with no levels is allowed or not, whatever level its policy holds.
  assert.equal(C.accessKey({ all_profiles: true, max_capability_tier: "admin" }, [], false), C.accessKey({ all_profiles: true }, [], false));
});

// ------------------------------------------------------------------ addresses and sign-in pages

test("an address part for a name: never a taken word, never one in use", () => {
  assert.equal(C.slug("Client A"), "client-a");
  assert.equal(C.slug("Work", ["work"]), "work-2");
  for (const w of ["all", "plugins", "add", "inbox", "settings"]) assert.notEqual(C.slug(w), w, w);
  assert.equal(C.slug("!!!"), "profile");
});

test("a sign-in page's address is filled only when it is https and every part is there, with nothing else put in", () => {
  assert.equal(C.fillUrl("https://{site.app}/organization-settings/api-keys", {}, { site: { app: "app.datadoghq.eu" } }), "https://app.datadoghq.eu/organization-settings/api-keys");
  assert.equal(C.fillUrl("https://{host}/-/user_settings/personal_access_tokens", { host: "https://gitlab.example.com/" }), "https://gitlab.example.com/-/user_settings/personal_access_tokens");
  assert.equal(C.fillUrl("https://{host}/x", {}), "", "a part missing: no link");
  assert.equal(C.fillUrl("http://{host}/x", { host: "a.example" }), "", "never http");
  assert.equal(C.fillUrl("https://{host}/x", { host: "evil.example@good.example" }), "", "never a user");
  assert.equal(C.fillUrl("https://{host}/x", { host: "a.example?x=1" }), "https://a.example/x", "never a query");
  assert.equal(C.fillUrl("javascript:alert(1)", {}), "");
});

test("words: never a mid-dot, said lists, and counts", () => {
  assert.equal(C.said(["Atlas"]), "Atlas");
  assert.equal(C.said(["Atlas", "Northwind"]), "Atlas and Northwind");
  assert.equal(C.said(["A", "B", "C"], "projects"), "3 projects");
  assert.equal(C.said(["A", "B", "C", "D"]), "A, B and 2 more");
  assert.equal(C.howSays({ how: "stream" }), "Live");
  assert.equal(C.howSays({ how: "poll", every: 30 }), "Checked every 30 seconds");
  const words = source("settings/integrations/catalog.ts");
  assert.ok(!/[·]/.test(words), "no mid-dot in the area's words");
});

// ------------------------------------------------------------------ the sealed field (Track 5's contract, #12926)

test("the sealed field is the kit's own (Secret ask Track 5, #14869): a covered textarea, never a password field or a form", () => {
  // The area's sheets import it through one line, from the kit, and draw none of their own.
  const s = source("settings/integrations/secretField.tsx");
  assert.match(s, /export \{ SealedSecretField, SECRET_TOO_BIG, MAX_SECRET_BYTES, cleanSecretValue, countSecret, tooBigLine \} from "\.\.\/\.\.\/kit";/);
  assert.match(s, /export type \{ SealedSecretFieldHandle, SealedSecretFieldProps \} from "\.\.\/\.\.\/kit";/);
  assert.doesNotMatch(s, /<textarea|function SealedSecretField/, "no stand-in left");
  const kit = source("kit/SealedSecretField.tsx");
  for (const k of ["read(): string;", "clear(focus?: boolean): void;", "focus(): void;", "cover(): void;", "setValueFromMove(raw: string): boolean;"]) assert.ok(kit.includes(k), k);
  assert.match(kit, /<textarea/);
  assert.doesNotMatch(kit, /type="password"|type=\{"password"\}|<form/);
  // Its styles are the kit's alone: the area keeps no copy of them, and the sheet is a panel, so the field shows on it.
  const css = source("design/integrations.css");
  assert.doesNotMatch(css, /^\.um-secret-(new|box|b|btns|n|tell)\b/m, "no copy of the kit's field styles");
  assert.match(source("design/secret.css"), /-webkit-text-security: disc/);
  assert.match(source("kit/Sheet.tsx"), /"u-sheet u-sheet-in u-kit u-on-panel"/);
  // The kit's field sheet comes with the first screen, whose composer guards a secret typed in it; the area's with every
  // later screen. Which stands first is `chunks.ts`'s to say (the area's, as the app is built), and settles nothing: the
  // area's sheet has no rule for the field (above).
  assert.match(source("main.tsx"), /import "\.\/design\/secret\.css";/);
  assert.match(source("design/late.ts"), /import "\.\/integrations\.css";/);
  assert.ok(!kitTouched(), "the kit's own part is Track 5's");
});

function kitTouched() {
  try {
    const out = execFileSync("git", ["status", "--porcelain", "--", "pill/client/app/src/kit/SealedSecretField.tsx", "pill/client/app/src/kit/index.ts"], { cwd: resolve(here, "../../../.."), stdio: ["ignore", "pipe", "ignore"] }).toString();
    return out.trim().length > 0;
  } catch {
    return false;
  }
}

test("api.ts is the one door: no screen of the area names a command or a row kind itself", () => {
  const dir = resolve(SRC, "settings/integrations");
  for (const f of readdirSync(dir).filter((n) => /\.tsx?$/.test(n) && n !== "api.ts" && n !== "roster.gen.ts")) {
    const s = readFileSync(join(dir, f), "utf8");
    assert.doesNotMatch(s, /from "\.\.\/\.\.\/sync"[^;]*\b(send|read)\b/, `${f} calls the hub itself`);
    assert.doesNotMatch(s, /"integration\.[a-z_]+"/, `${f} names a command`);
  }
  const api = source("settings/integrations/api.ts");
  for (const c of ["integration.catalog", "integration.install", "integration.profile_secret_set", "integration.profile_secret_clear", "integration.profile_secrets_status", "integration.profile_test", "integration.owner_step", "integration.extension_pair", "integration.connect", "integration.update", "integration.disconnect", "integration.profile_add", "integration.profile_update", "integration.profile_remove", "integration.set_access", "integration.revoke_once", "integration.resolve_access_request"])
    assert.ok(api.includes(`"${c}"`), c);
  // A pairing link is never handed to a screen: it is copied and let go.
  assert.match(api, /export async function copyPairLink\(\): Promise<boolean>/);
  assert.doesNotMatch(api, /console\./);
});

test("api.ts speaks Track 1's locked wire (waves/active #13134): the catalog's entries and the owner-only calls' arguments", () => {
  const api = source("settings/integrations/api.ts");
  // The catalog: `{ entries, node_capabilities }`, each entry's names put where a manifest has them.
  assert.match(api, /o\.entries \?\?/);
  for (const k of ["manifest_id", "summary_line", "display_name", "official_remote_mcp", "is_builtin", "local_host_only", "sandboxes_integrations", "profiles_v2"]) assert.ok(api.includes(k), k);
  // The owner-only calls name the integration and the profile as the wire does, and read `ok` from `done.output`.
  assert.match(api, /"integration\.install", \{ integration_id: integration, node_id: node \}/);
  assert.match(api, /const args = \{ integration_id: a\.integration, profile_id: a\.profile, \.\.\.\(a\.node \? \{ node_id: a\.node \} : \{\}\), secrets: a\.secrets \};/);
  assert.match(api, /return owned\("integration\.profile_secret_set", args\);/);
  assert.match(api, /"integration\.profile_secrets_status", \{ integration_id: integration, profile_id: profile/);
  assert.match(api, /"integration\.profile_test", \{ integration_id: integration, profile_id: profile/);
  assert.match(api, /step: "login" \| "probe"/);
  assert.match(api, /a\.output\.ok === false \? \{ ok: false, reason: str\(a\.output\.error\) \}/);
});

test("Settings lists what a routine can wait on: none kept for live subscriptions, none that needs a chat or a flight named, and one that polls an MCP tool only where the hub runs those", () => {
  const shipped = (id) => JSON.parse(readFileSync(join(PLUGINS, id, "pill-plugin.json"), "utf8")).triggers;
  const listed = (id) => C.listedTriggers(byId(id)).map((t) => [t.id, t.how, t.every, t.tool ?? false]);
  assert.deepEqual(listed("telegram"), [], "one chat, named");
  assert.deepEqual(listed("flighty"), [["flights.changed", "poll", 600, true]]);
  assert.deepEqual(listed("better-stack"), [], "one incident or one monitor, each named");
  assert.ok(listed("github").length > 0 && listed("github").every(([, , , tool]) => !tool), "a command's poll is no tool's");
  // The hub's own answer, which gives the parameters whole, reads the same as the roster.
  for (const id of ["telegram", "flighty", "better-stack"]) {
    const raw = { ...BUNDLED_MANIFESTS.find((m) => m.folder === id), triggers: shipped(id) };
    assert.deepEqual(C.toEntry(raw).triggers, byId(id).triggers, id);
  }
  const detail = source("settings/integrations/Detail.tsx");
  assert.match(detail, /const triggersHere = \(e: Entry\): Trigger\[\] => listedTriggers\(e\)\.filter\(\(t\) => !t\.tool \|\| hasFeature\("integration_mcp_triggers"\)\);/);
  assert.doesNotMatch(detail, /each=\{(e\(\)\.triggers|listedTriggers\(e\(\)\))\}/, "every list goes through it");
});
