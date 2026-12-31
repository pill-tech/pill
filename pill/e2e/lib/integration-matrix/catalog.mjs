// The built-in integration catalog as the connect matrix reads it: every
// `plugins/integrations/<id>/pill-plugin.json`, what each needs to be tried
// on one OS (install strategy, runtime, way in, secrets, fields, its check),
// and a static audit of its words and shape (§3 of the Wave 1A brief) that
// needs no hub: jargon in what the member reads, manual steps, prose where a
// status belongs, missing health signals, and manifest/platform anomalies.
// Pure: no process, no network.

import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

/** The OS names manifests use, and the platform keys of their downloads. */
export const OS_PLATFORM_KEYS = { linux: ["linux_x86_64", "linux_arm64"], macos: ["darwin_arm64", "darwin_x86_64"], windows: ["windows_x86_64", "windows_arm64"] };

/** Flows that need nothing signed in: a probe that passes is the truth. */
export const KEYLESS_FLOWS = new Set(["none"]);
/** Flows that sign in in a browser or app, so nothing fake can be given: a probe must not pass unsigned. */
export const INTERACTIVE_FLOWS = new Set(["device_code", "qr_code", "oauth_pkce", "remote_mcp_oauth", "browser_session", "extension_pair", "session_vault"]);

/** The hub's integrations source, which names the built-ins it holds back. */
const HUB_SOURCE = fileURLToPath(new URL("../../../crates/hub/src/integrations.rs", import.meta.url));

/** The product feature a hub offers the hosting CLIs signed in through the browser by (the hub's `DEV_CLIS_SIGN_IN`). */
export const DEV_CLIS = "integration_dev_clis_native_login";
/** The one it offers Calendar & Contacts by (the hub's `VDIRSYNCER_SIGN_IN`). */
export const VDIRSYNCER = "integration_vdirsyncer";

/**
 * The built-ins a hub that offers `features` holds back from every member and agent, by catalog id: its
 * `HIDDEN_BUILT_IN_INTEGRATIONS`, and each of its `STAGED_BUILT_IN_INTEGRATIONS` whose own feature it does not offer.
 * The matrix tries none of them. Read from the hub's source, so one offered again is tried again with no change here;
 * throws where either list, or any entry of the staged one, cannot be read, so a rename never quietly tries (or skips)
 * the wrong ones.
 */
export function heldBack(features = trackOf().features, source = readFileSync(HUB_SOURCE, "utf8")) {
  const list = (name, type) => {
    const at = `pub const ${name}: &[${type}] = &[`;
    const from = source.indexOf(at);
    const to = source.indexOf("];", from + at.length);
    if (from < 0 || to < 0) throw new Error(`no ${name} in crates/hub/src/integrations.rs`);
    return source.slice(from + at.length, to).replace(/\/\/.*/g, "");
  };
  const hidden = [...list("HIDDEN_BUILT_IN_INTEGRATIONS", "&str").matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  const staged = [];
  const rest = list("STAGED_BUILT_IN_INTEGRATIONS", "(&str, &str)").replace(/\(\s*"([^"]+)",\s*(?:"([^"]+)"|([A-Z_]+)),?\s*\)\s*,?/g, (_, id, said, name) => {
    const feature = said ?? new RegExp(`pub const ${name}: &str = "([^"]+)";`).exec(source)?.[1];
    if (!feature) throw new Error(`no ${name} in crates/hub/src/integrations.rs, which ${id} is staged by`);
    staged.push([id, feature]);
    return "";
  });
  if (rest.trim()) throw new Error(`an entry of STAGED_BUILT_IN_INTEGRATIONS in crates/hub/src/integrations.rs is not read: ${rest.trim().slice(0, 160)}`);
  return new Set([...hidden, ...staged.filter(([, feature]) => !features.includes(feature)).map(([id]) => id)]);
}

/** The app's integrations catalog, which names the built-ins it shows under another's entry. */
const APP_CATALOG_SOURCE = fileURLToPath(new URL("../../../client/app/src/settings/integrations/catalog.ts", import.meta.url));

/**
 * The built-ins the app shows under another's entry, child id to parent id: its `UNIFIED_UNDER` (Dia, a browser chosen
 * from Your Browser). A child's own page opens its parent's, whose sheet sets either up. Read from the app's source, so
 * one folded or let go is tried that way with no change here; throws where the map, or any entry of it, cannot be read,
 * so a rename never quietly tries a child as if it had a page of its own.
 */
export function unifiedUnder(source = readFileSync(APP_CATALOG_SOURCE, "utf8")) {
  const body = /^export const UNIFIED_UNDER\b[^=\n]*= \{([^}]*)\};/m.exec(source)?.[1];
  if (body == null) throw new Error("no UNIFIED_UNDER in client/app/src/settings/integrations/catalog.ts");
  const entries = body.replace(/\/\/.*/g, "").split(",").map((e) => e.trim());
  // The comma after the last entry.
  if (entries.at(-1) === "") entries.pop();
  return Object.fromEntries(
    entries.map((e) => {
      const [, quoted, bare, parent] = /^(?:"([^"]+)"|([A-Za-z_]\w*))\s*:\s*"([^"]+)"$/.exec(e) ?? [];
      if (!parent) throw new Error(`an entry of UNIFIED_UNDER in client/app/src/settings/integrations/catalog.ts is not read: ${e || "(empty)"}`);
      return [quoted ?? bare, parent];
    }),
  );
}

/** The hub's table of the gated parts of the app, each with the stage it has reached. */
const FEATURES_SOURCE = fileURLToPath(new URL("../../../crates/proto/src/features.rs", import.meta.url));

/**
 * The table's Rust, read by sticky match: an entry in either way of writing one, and the table's end. Between any two
 * tokens, blanks and comments (`GAP`): each comment whole, so nothing inside one is ever read as an entry.
 */
const GAP = String.raw`(?:\s|//[^\n]*\n|/\*(?:[^*]|\*(?!/))*\*/)*`;
const TEXT = String.raw`"(?:[^"\\]|\\[\s\S])*"`;
const rust = (...parts) => new RegExp(parts.join(GAP), "y");
const SHORT_ENTRY = rust("", "(?<stage>hidden|redpill|stable)", String.raw`\(`, '"(?<id>[a-z0-9_]+)"', ",", TEXT, ",?", String.raw`\)`, "(?<more>,?)");
const FULL_ENTRY = rust("", "ProductFeature", String.raw`\{`, "id", ":", '"(?<id>[a-z0-9_]+)"', ",", "stage", ":", "FeatureStage::(?<stage>Hidden|Redpill|Stable)", `(?:,${GAP}summary${GAP}:${GAP}${TEXT})?`, ",?", String.raw`\}`, "(?<more>,?)");
const TABLE_END = rust("", String.raw`\]`, ";");

/**
 * What a hub on each release track offers with nothing told, by feature id in the table's order: `stable` the Stable
 * ones, `redpill` those and the Redpill ones, neither the Hidden ones (`ReleaseChannel::offers`). Read from
 * `PRODUCT_FEATURES` in the hub's own source, so a feature that moves on is tried on its new track with no change here;
 * throws where the table, or any entry of it, cannot be read, so a rename or a new way of writing one never quietly
 * leaves a feature out.
 */
export function trackFeatures(source = readFileSync(FEATURES_SOURCE, "utf8")) {
  const head = /^pub const PRODUCT_FEATURES: &\[ProductFeature\] = &\[/m.exec(source);
  if (!head) throw new Error("no PRODUCT_FEATURES in crates/proto/src/features.rs");
  const out = { redpill: [], stable: [] };
  let at = head.index + head[0].length;
  const take = (re) => {
    re.lastIndex = at;
    const m = re.exec(source);
    if (m) at = re.lastIndex;
    return m;
  };
  for (let more = true; !take(TABLE_END); ) {
    const entry = more ? (take(SHORT_ENTRY) ?? take(FULL_ENTRY))?.groups : null;
    if (!entry) throw new Error(`an entry of PRODUCT_FEATURES in crates/proto/src/features.rs is not read: ${source.slice(at, at + 160).trim()}`);
    more = entry.more === ",";
    const stage = entry.stage.toLowerCase();
    if (stage !== "hidden") out.redpill.push(entry.id);
    if (stage === "stable") out.stable.push(entry.id);
  }
  return out;
}

/** Loads every manifest under `dir`, sorted by id, as a hub that offers `features` offers it. */
export function loadCatalog(dir, features = trackOf().features) {
  const out = [];
  for (const id of readdirSync(dir).sort()) {
    const file = join(dir, id, "pill-plugin.json");
    if (!existsSync(file)) continue;
    const raw = JSON.parse(readFileSync(file, "utf8"));
    out.push(describe(id, raw, features));
  }
  return out;
}

/**
 * What a hub on each release track offers with nothing told (`trackFeatures`), and what puts a hub made here on that
 * track. A release goes out on Redpill first, so that is what the matrix tries unless told `--track stable`.
 */
const OFFERED = trackFeatures();
export const TRACKS = {
  redpill: { features: OFFERED.redpill, env: { PILL_HUB_REDPILL: "1" } },
  stable: { features: OFFERED.stable, env: {} },
};
export const DEFAULT_TRACK = "redpill";

/** The track `name` is, or a bad call. */
export function trackOf(name = DEFAULT_TRACK) {
  if (!Object.hasOwn(TRACKS, name)) throw new Error(`--track is redpill or stable, not ${name}`);
  return TRACKS[name];
}

/**
 * What of a manifest's sign-in its sheet offers on a hub that offers `features`: where Telegram's sign-in in the app is
 * not among them, its page is drawn with the one way in from before it, as the hub serves it
 * (`crates/hub/src/integrations/owner_setup.rs` `before_in_app_login`).
 */
export function offeredAuth(auth, features = trackOf().features) {
  const ways = Array.isArray(auth?.providers) ? auth.providers : [];
  if (features.includes("telegram_in_app_login") || !ways.some((w) => w.telegram_auth)) return auth;
  return ways.find((w) => w.id === auth.legacy_provider) ?? auth;
}

/** The way in the matrix tries: the manifest's own, else its first provider's (as the setup sheet offers it first). */
export function wayOf(raw) {
  const auth = raw.auth ?? {};
  const providers = Array.isArray(auth.providers) ? auth.providers : [];
  if (providers.length) {
    const p = providers[0];
    return { provider: p.id ?? null, flow: p.flow ?? null, secrets: [...(p.secrets ?? []), ...(auth.secrets ?? [])], fields: p.fields ?? [], test_args: p.test_args ?? [], test_mcp_tool: p.test_mcp_tool ?? null, providers: providers.map((x) => ({ id: x.id, flow: x.flow })) };
  }
  return { provider: null, flow: auth.flow ?? null, secrets: auth.secrets ?? [], fields: auth.fields ?? [], test_args: auth.test_args ?? [], test_mcp_tool: auth.test_mcp_tool ?? null, providers: [] };
}

/**
 * A hosted server's URL with its `{field}` / `{field.var}` placeholders filled from the way in's fields: a field's
 * default (else its first option) and that option's `vars`. `{ url, templated, resolved }`; `url` null when a
 * placeholder has nothing to fill it with (a field the member types, like Splunk's `{endpoint}`).
 */
export function resolveRemoteUrl(url, rawFields = []) {
  if (!/\{[^}]+\}/.test(url)) return { url, templated: false, resolved: true };
  let ok = true;
  const out = url.replace(/\{([^}.]+)(?:\.([^}]+))?\}/g, (_, name, v) => {
    const f = rawFields.find((x) => x.name === name);
    if (!f) return ((ok = false), "");
    const opts = Array.isArray(f.options) ? f.options : [];
    const opt = opts.find((o) => o?.value === f.default) ?? opts[0];
    const val = v ? opt?.vars?.[v] : (f.default ?? opt?.value);
    if (typeof val !== "string" || !val) return ((ok = false), "");
    return val;
  });
  return { url: ok ? out : null, templated: true, resolved: ok, template: url };
}

/** Test arguments that only print help or a version: they run with any key, so they cannot tell a good sign-in from a bad one. */
export const NON_VALIDATING_TEST = /^(--?version|-V|version|--?help|-h|help)$/;

/** One manifest as the matrix plans it. */
export function describe(id, raw, features = trackOf().features) {
  const runtime = raw.runtime ?? {};
  const install = raw.install ?? null;
  const way = wayOf({ ...raw, auth: offeredAuth(raw.auth, features) });
  const remoteUrls = [runtime.remote_mcp_url, ...(runtime.remote_mcp_servers ?? []).map((s) => s?.url)].filter(Boolean);
  return {
    id,
    manifest_id: raw.id,
    name: raw.display_name ?? raw.name ?? id,
    mode: runtime.mode ?? null,
    strategy: install?.strategy ?? "none",
    install_declared: !!install,
    // An audited built-in that asks for its own release caps: its download or what it unpacks to is past a machine's usual ones.
    large_install: install?.max_download_bytes != null || install?.max_unpacked_bytes != null,
    os: Array.isArray(runtime.os_support) ? runtime.os_support : [],
    locality: runtime.execution_locality ?? null,
    per_machine: runtime.per_machine === true,
    program: raw.binary_name ?? runtime.command ?? null,
    flow: way.flow,
    provider: way.provider,
    providers: way.providers,
    secrets: way.secrets.map((s) => ({ name: s.name, env: s.env, pattern: s.pattern ?? null, placeholder: s.placeholder ?? null, optional: s.optional === true || s.required === false })),
    // A field is required unless it says otherwise (the hub refuses a profile without one: "server is required").
    fields: way.fields.map((f) => ({ name: f.name, type: f.type ?? null, required: f.required !== false && f.optional !== true, default: f.default ?? null, placeholder: f.placeholder ?? null, pattern: f.pattern ?? null, options: (f.options ?? []).map((o) => o?.value).filter((v) => typeof v === "string") })),
    test_args: way.test_args,
    test_mcp_tool: way.test_mcp_tool,
    has_test: way.test_args.length > 0 || !!way.test_mcp_tool,
    remote_urls: remoteUrls,
    remote_resolved: remoteUrls.map((u) => resolveRemoteUrl(u, way.fields)),
    remote_api_key: !!raw.auth?.remote_mcp_api_key,
    raw,
  };
}

/** Whether a manifest runs on `os`. */
export const runsOn = (m, os) => m.os.includes(os);

/** Splits the catalog for one OS run: the ones tried, and the ones only checked for a clean "not on this OS". */
export function planFor(catalog, { os = "linux", only = null } = {}) {
  const chosen = only?.length ? catalog.filter((m) => only.includes(m.id)) : catalog;
  return { eligible: chosen.filter((m) => runsOn(m, os)), other: chosen.filter((m) => !runsOn(m, os)) };
}

/** Counts by a key, sorted by count. */
export function tally(list, key) {
  const c = {};
  for (const x of list) {
    const k = typeof key === "function" ? key(x) : x[key];
    c[k] = (c[k] ?? 0) + 1;
  }
  return Object.fromEntries(Object.entries(c).sort((a, b) => b[1] - a[1] || String(a[0]).localeCompare(String(b[0]))));
}

// ------------------------------------------------------------ static audit

/** Words a member should not have to know, as they appear in what Settings shows. */
export const JARGON = [
  ["api key", /\bAPI key\b/i],
  ["token", /\btokens?\b/i],
  ["OAuth", /\bOAuth\b/i],
  ["PKCE", /\bPKCE\b/],
  ["CLI", /\bCLI\b/],
  ["MCP", /\bMCP\b/],
  ["stdio", /\bstdio\b/i],
  ["env var", /\b(env(ironment)? var(iable)?s?|\$[A-Z_]{3,})\b/],
  ["JSON", /\bJSON\b/],
  ["endpoint", /\bendpoints?\b/i],
  ["scope", /\bscopes?\b/i],
  ["redirect URI", /\bredirect (URI|URL)\b/i],
  ["localhost/port", /\b(localhost|127\.0\.0\.1)(:\d+)?\b/],
  ["ssh tunnel", /\bssh -L\b/],
  ["shell command", /(^|\s)`[a-z][\w-]* [\w-]+/],
  ["sudo/apt/brew", /\b(sudo|apt(-get)?|brew install|pip install|npm i(nstall)?)\b/],
  ["headless", /\bheadless\b/i],
  ["client id/secret", /\bclient (id|secret)\b/i],
  ["webhook", /\bwebhooks?\b/i],
];

/** Status words in prose ("Not used yet", "Used by …") where a structured status belongs (design-system rule). */
const PROSE_STATUS = /\b(is (now )?(connected|signed in|ready)|will (be|show) (connected|ready)|used by|not used yet|status (is|will))\b/i;

/** Hints a manual copy-paste could be one click: a local config or keychain the tool already keeps, or an OAuth way. */
const ONE_CLICK_HINTS = [
  ["reads an existing local config/login", /\b(~\/\.|config file|credentials file|already (signed|logged) in|keychain|\.netrc|kubeconfig|profile file)\b/i],
  ["vendor offers browser sign-in/OAuth", /\b(sign in (with|in) (your|a) browser|oauth|authorize in (the|your) browser|device (code|login))\b/i],
  ["copy a key from a settings page", /\b(copy|paste|create) (an? |your )?(api |personal |access )?(key|token)\b/i],
];

/** Words a manifest shows a member: its summary, about, setup link, note and steps, and every secret's and field's label and note. */
export function memberText(raw) {
  const parts = [];
  const push = (where, s) => typeof s === "string" && s.trim() && parts.push({ where, text: s });
  push("summary", raw.summary);
  push("about", raw.about);
  push("setup_label", raw.setup_label);
  push("setup_note", raw.setup_note);
  for (const [i, s] of (raw.setup_steps ?? []).entries()) push(`setup_steps[${i}]`, typeof s === "string" ? s : (s?.text ?? s?.title ?? s?.body));
  const ways = raw.auth?.providers?.length ? raw.auth.providers : [raw.auth ?? {}];
  for (const w of ways) {
    for (const s of [...(w.secrets ?? []), ...(raw.auth?.secrets ?? [])]) {
      push(`secret ${s.name} label`, s.label);
      push(`secret ${s.name} create_note`, s.create_note);
    }
    for (const f of w.fields ?? []) {
      push(`field ${f.name} label`, f.label);
      push(`field ${f.name} hint`, f.hint);
    }
    push(`provider ${w.id ?? "-"} note`, w.note);
  }
  return parts;
}

/**
 * A manifest's static notes (no hub): each `{ kind, severity, note }`, with
 * `severity` P1 / P2 / Minor as the matrix files them.
 */
export function staticAudit(m) {
  const notes = [];
  const add = (kind, severity, note) => notes.push({ kind, severity, note });
  const raw = m.raw;
  // Words a member reads.
  const jargon = new Map();
  for (const { where, text } of memberText(raw)) {
    for (const [word, re] of JARGON) if (re.test(text)) jargon.set(word, [...(jargon.get(word) ?? []), where]);
  }
  if (jargon.size) add("copy_jargon", "Minor", `jargon in member-facing copy: ${[...jargon].map(([w, at]) => `${w} (${[...new Set(at)].slice(0, 3).join(", ")})`).join("; ")}`);
  const note = String(raw.setup_note ?? "");
  if (note.length > 220) add("copy_long_setup_note", "Minor", `setup_note is ${note.length} characters: long prose where a short line plus steps would read faster`);
  if (/\bssh -L\b|127\.0\.0\.1:\d+/.test(note)) add("copy_terminal_step", "P2", "setup_note asks for a terminal port forward (ssh -L / localhost callback): a manual, expert-only step");
  for (const { where, text } of memberText(raw)) if (PROSE_STATUS.test(text)) add("prose_status", "Minor", `${where} states a status in prose: "${text.slice(0, 90)}"`);
  // Manual steps that could be one click.
  if (m.flow === "api_key_guided") {
    const all = memberText(raw).map((p) => p.text).join(" \n ");
    const hints = ONE_CLICK_HINTS.filter(([, re]) => re.test(all)).map(([h]) => h);
    add("manual_key_paste", "Minor", `sign-in is a copied key (${m.secrets.length} secret${m.secrets.length === 1 ? "" : "s"}${m.fields.length ? `, ${m.fields.length} field${m.fields.length === 1 ? "" : "s"}` : ""})${hints.length ? `; hints: ${hints.join(", ")}` : ""}`);
    if (m.remote_urls.length) add("manual_key_with_remote_oauth", "P2", "a hosted MCP server is declared yet sign-in is a pasted key: check whether the server offers OAuth");
  }
  // Missing health signals.
  const needsCreds = !KEYLESS_FLOWS.has(m.flow) && m.flow !== "local_permission";
  if (needsCreds && m.test_args.length && m.test_args.every((a) => NON_VALIDATING_TEST.test(a) || a.startsWith("-")) && m.test_args.some((a) => NON_VALIDATING_TEST.test(a)) && !m.test_mcp_tool) {
    add("test_args_cannot_validate", "P1", `way in \`${m.flow}\` keeps a sign-in but its test is \`${m.test_args.join(" ")}\`, which passes with any key: Test connection and the health check say Connected for a wrong or expired one`);
  }
  if (m.mode !== "remote_mcp" && !m.has_test) {
    if (needsCreds) add("no_health_probe_credentialed", "P2", `way in \`${m.flow}\` keeps a sign-in but has no test_args/test_mcp_tool: Test connection cannot tell a wrong or expired sign-in from a good one`);
    else add("no_health_probe_keyless", "Minor", "keyless local tool with no test_args: only found/not-found is checked (fine for a utility; consider `--version`)");
  }
  // Manifest/platform anomalies.
  if (!m.install_declared) add("anomaly_no_install_block", m.mode === "remote_mcp" ? "Minor" : "P1", `no \`install\` block (strategy absent) while every other ${m.mode} manifest declares one${m.mode === "remote_mcp" ? " (`remote_mcp`)" : ""}`);
  if (m.mode === "remote_mcp" && m.strategy !== "remote_mcp" && m.install_declared) add("anomaly_remote_strategy", "P2", `remote_mcp runtime with install strategy \`${m.strategy}\``);
  if (m.strategy === "remote_mcp" && m.mode !== "remote_mcp") add("anomaly_remote_strategy", "P2", `install strategy remote_mcp with runtime ${m.mode}`);
  if (m.mode === "remote_mcp" && !m.remote_urls.length) add("anomaly_remote_no_url", "P1", "remote_mcp runtime with no remote_mcp_url");
  if (m.strategy === "github_release") {
    const urls = raw.install?.download_urls ?? {};
    const sums = raw.install?.sha256 ?? {};
    for (const os of m.os) {
      const keys = OS_PLATFORM_KEYS[os] ?? [];
      const have = keys.filter((k) => urls[k]);
      if (keys.length && !have.length && !raw.install?.asset_pattern && !raw.install?.asset_patterns) add("anomaly_os_without_download", "P1", `os_support lists ${os} but download_urls has none of ${keys.join("/")}`);
      else if (have.length && have.length < keys.length && os !== "windows") add("anomaly_partial_arch", "Minor", `${os}: only ${have.join(", ")} (no ${keys.filter((k) => !urls[k]).join(", ")})`);
    }
    for (const k of Object.keys(urls)) if (!sums[k]) add("anomaly_missing_sha", "P1", `download_urls.${k} has no sha256`);
    for (const k of Object.keys(sums)) if (!urls[k]) add("anomaly_orphan_sha", "Minor", `sha256.${k} has no download url`);
    const extra = Object.keys(urls).filter((k) => !m.os.some((os) => (OS_PLATFORM_KEYS[os] ?? []).includes(k)));
    if (extra.length) add("anomaly_download_outside_os", "Minor", `download_urls for ${extra.join(", ")} not in os_support (${m.os.join("+")})`);
  }
  if (m.os.length === 1 && m.os[0] === "linux") add("anomaly_linux_only", "Minor", "linux-only os_support: a macOS owner never sees it run locally (by design per its AUDIT.md: shared HOME/Keychain on macOS); say so in plain words on the card");
  if (m.strategy === "brew_fallback") add("linux_brew_fallback", "P2", "brew_fallback: on Linux without Homebrew the install can only succeed if the program is already on PATH; the setup copy should say what to install and how");
  if (m.strategy === "system_binary") add("linux_system_binary", "Minor", "system_binary: Pill cannot install it; the card must say plainly what to install when it is absent");
  return notes;
}
