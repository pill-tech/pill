#!/usr/bin/env node
// Writes `src/settings/integrations/roster.gen.ts`: the built-in integrations' manifests (`pill/plugins/integrations/
// */pill-plugin.json`), trimmed to what Settings → Integrations draws. It is the catalog the screens read until the
// hub answers `integration.catalog` (Wave B-API), and the one they fall back to when it cannot. Nothing secret is in a
// manifest; what is dropped here is what no screen reads (install URLs and checksums, blocked subcommands, agent hints but the one
// flag Settings reads from them, `agent_managed_node`, a trigger's command and schema, an OAuth app's endpoints).
//
// It also writes `src/settings/integrations/icons.gen.ts`: each integration's `icon.svg`, read as data (its shapes and
// their attributes), so `<IntegrationIcon>` draws it declaratively and nothing is ever set as HTML. An icon is held to
// a strict allowlist: the root `<svg viewBox="0 0 24 24">`, `<g>` (its attributes folded into its children), and the
// geometric shapes alone (path, rect, circle, line, polyline, polygon, ellipse), each attribute named and its value
// checked; anything else (a script, a foreignObject, a style, an event handler, a link, text) stops the run.
//
// And `src/views/brandIcons.gen.ts`: the marks of the brands a View may wear that no integration carries
// (`client/app/brand-icons/<slug>.svg`), the same way and to the same allowlist. A slug an integration has already is
// refused: a brand has one mark. The hub's list of them is `PAGE_ICON_BRAND_EXTRAS` (`crates/proto/src/page_icon.rs`),
// held to the same files by its tests.
//
// One manifest (and one icon) to a line, so two branches that each add or change an integration touch different lines
// and merge without a conflict (`pill/.gitattributes` merges both files as a union; a line both changed is the next
// run's to rewrite, and `--check` refuses it until that is committed).
//
//   node pill/client/app/tools/gen-integrations-roster.mjs             write all three (each left alone when up to date)
//   node pill/client/app/tools/gen-integrations-roster.mjs --check     exit 1 when any is not what its files say
//   node pill/client/app/tools/gen-integrations-roster.mjs --prebuild  `npm run build`'s step: under CI (`CI` set, not
//                                                                      `0` or `false`) `--check`, else write. CI and the
//                                                                      merge train never build a stale roster unseen;
//                                                                      a member's build brings theirs up to date.

import { readFileSync, readdirSync, writeFileSync, existsSync, realpathSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const PLUGINS = resolve(here, "../../../plugins/integrations");
const OUT = resolve(here, "../src/settings/integrations/roster.gen.ts");
const ICONS_OUT = resolve(here, "../src/settings/integrations/icons.gen.ts");
const BRANDS = resolve(here, "../brand-icons");
const BRANDS_OUT = resolve(here, "../src/views/brandIcons.gen.ts");

// ------------------------------------------------------------------ icons: a strict allowlist, read as data

/** The shapes an icon may draw. */
export const ICON_SHAPES = ["path", "rect", "circle", "line", "polyline", "polygon", "ellipse"];
const NUM = /^-?(?:\d+\.?\d*|\.\d+)$/;
// A paint: none, the text's colour, or a brand's own colour as hex (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`) or numeric
// `rgb()` / `rgba()`. Never a `url(...)`, a `var(...)`, a keyword that reaches outside the icon, or anything else. Kept
// byte for byte the same as `scripts/audit-integrations.mjs` SVG_PAINT and the client's `iconParse.ts` PAINT (and, but
// for its hex class's order, the plugin tests' `safe_paint`): test/integration-icons.test.mjs holds them together.
export const PAINT = /^(?:none|currentColor|#[0-9a-fA-F]{3,4}|#[0-9a-fA-F]{6}|#[0-9a-fA-F]{8}|rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*(?:,\s*(?:0|1|0?\.\d+)\s*)?\))$/;
const TRANSFORM = /^(?:\s*(?:rotate|translate|scale|matrix)\(\s*-?[\d.]+(?:[\s,]+-?[\d.]+){0,5}\s*\)\s*)+$/;
/** Presentation attributes: on the root, on a `<g>` (folded into its shapes) and on a shape. */
const PRESENT = {
  fill: PAINT,
  stroke: PAINT,
  "stroke-width": NUM,
  "stroke-linecap": /^(?:butt|round|square)$/,
  "stroke-linejoin": /^(?:miter|round|bevel)$/,
  "stroke-miterlimit": NUM,
  "fill-rule": /^(?:nonzero|evenodd)$/,
  "clip-rule": /^(?:nonzero|evenodd)$/,
  opacity: NUM,
  "fill-opacity": NUM,
  "stroke-opacity": NUM,
};
const POINTS = /^[\d\s.,eE+-]+$/;
/** Each shape's geometry, and what its value may hold. */
const GEOMETRY = {
  path: { d: /^[\d\s.,eE+\-MmLlHhVvCcSsQqTtAaZz]+$/ },
  rect: { x: NUM, y: NUM, width: NUM, height: NUM, rx: NUM, ry: NUM },
  circle: { cx: NUM, cy: NUM, r: NUM },
  ellipse: { cx: NUM, cy: NUM, rx: NUM, ry: NUM },
  line: { x1: NUM, y1: NUM, x2: NUM, y2: NUM },
  polyline: { points: POINTS },
  polygon: { points: POINTS },
};
const ROOT = { xmlns: /^http:\/\/www\.w3\.org\/2000\/svg$/, viewBox: /^0 0 24 24$/, ...PRESENT };
// A group's presentation attributes are folded into each of its shapes. That is exact for an inherited paint, never for
// a group's opacity (it fades the group as one picture; folded, each shape fades alone and overlaps show through), so a
// group carries none of the three opacities: `opacity`, `fill-opacity`, `stroke-opacity`.
const { opacity: _o, "fill-opacity": _fo, "stroke-opacity": _so, ...FOLDABLE } = PRESENT;
const GROUP = { ...FOLDABLE, transform: TRANSFORM };
/** Every attribute a shape in `icons.gen.ts` may carry: its geometry, presentation and transform. */
export const ICON_ATTRS = [...new Set([...Object.keys(PRESENT), "transform", ...Object.values(GEOMETRY).flatMap((g) => Object.keys(g))])].sort();
/** What the root's attributes may be in `icons.gen.ts` (`xmlns` and `viewBox` are dropped). */
export const ICON_ROOT_ATTRS = Object.keys(PRESENT).sort();

/**
 * One `icon.svg` as data: the root's presentation attributes and each shape with its own (a `<g>`'s folded in, its
 * transform before the shape's). Throws, naming what it refused, on anything outside the allowlist.
 */
export function parseIcon(text, name = "icon.svg") {
  const fail = (why) => {
    throw new Error(`${name}: ${why}`);
  };
  const src = text.replace(/^\uFEFF/, "").replace(/^\s*<\?xml[^?]*\?>/, "").replace(/<!--[\s\S]*?-->/g, "");
  if (/<!|<\?|&/.test(src)) fail("a doctype, a processing instruction or an entity");
  const TAG = /<(\/?)([A-Za-z][\w:.-]*)((?:\s+[^\s=/>]+\s*=\s*"[^"<>]*")*)\s*(\/?)>/y;
  const ATTR = /\s+([^\s=/>]+)\s*=\s*"([^"<>]*)"/g;
  const attrsOf = (raw, allowed, tag) => {
    const out = {};
    for (const [, k, v] of raw.matchAll(ATTR)) {
      // Own keys alone: `constructor`, `__proto__` and the like are names an icon may not use, never rules.
      const rule = Object.hasOwn(allowed, k) ? allowed[k] : null;
      if (!rule) fail(`<${tag}> may not carry ${k}`);
      if (k in out) fail(`<${tag}> carries ${k} twice`);
      const val = v.trim();
      if (!rule.test(val)) fail(`<${tag} ${k}="${val.slice(0, 40)}"> is not a value it may hold`);
      out[k] = val;
    }
    return out;
  };
  let at = 0;
  let root = null;
  let closed = false;
  const groups = [];
  const nodes = [];
  while (at < src.length) {
    const ws = /\s*/y;
    ws.lastIndex = at;
    ws.exec(src);
    at = ws.lastIndex;
    if (at >= src.length) break;
    if (closed) fail("something after </svg>");
    if (src[at] !== "<") fail(`text in an icon: "${src.slice(at, at + 20)}"`);
    TAG.lastIndex = at;
    const m = TAG.exec(src);
    if (!m) fail(`a tag it cannot read at "${src.slice(at, at + 30)}"`);
    at = TAG.lastIndex;
    const [, end, tag, raw, self] = m;
    if (end) {
      if (raw.trim() || self) fail(`</${tag}> with attributes`);
      // A shape's own close is read with the shape; anything else closing here closes nothing that is open.
      if (tag === "g" && groups.length) groups.pop();
      else if (tag === "svg" && root && !groups.length) closed = true;
      else fail(`</${tag}> closes nothing it opened`);
      continue;
    }
    if (tag === "svg") {
      if (root) fail("an <svg> inside the icon");
      root = attrsOf(raw, ROOT, tag);
      if (root.viewBox !== "0 0 24 24") fail('the root needs viewBox="0 0 24 24"');
      if (self) closed = true;
      continue;
    }
    if (!root) fail(`<${tag}> before <svg>`);
    if (tag === "g") {
      const own = attrsOf(raw, GROUP, tag);
      const up = groups.at(-1) ?? {};
      const merged = { ...up, ...own };
      if (up.transform && own.transform) merged.transform = `${up.transform} ${own.transform}`;
      if (!self) groups.push(merged);
      continue;
    }
    if (!ICON_SHAPES.includes(tag)) fail(`<${tag}> is not a shape an icon may draw`);
    const own = attrsOf(raw, { ...PRESENT, ...GEOMETRY[tag], transform: TRANSFORM }, tag);
    const up = groups.at(-1) ?? {};
    const merged = { ...up, ...own };
    if (up.transform && own.transform) merged.transform = `${up.transform} ${own.transform}`;
    nodes.push([tag, merged]);
    // A shape is empty: one that holds anything (its own `</path>` aside) is refused at that thing.
    if (!self) {
      const close = new RegExp(`\\s*</${tag}\\s*>`, "y");
      close.lastIndex = at;
      if (!close.exec(src)) fail(`<${tag}> holds something`);
      at = close.lastIndex;
    }
  }
  if (!root) fail("no <svg>");
  if (!closed || groups.length) fail("an element left open");
  if (!nodes.length) fail("no shape");
  const { xmlns: _ns, viewBox: _vb, ...attrs } = root;
  return { attrs, nodes };
}

/** `icons.gen.ts` from each folder's icon (by folder, which is the catalog id). */
export function iconsText(icons) {
  const lines = Object.entries(icons).map(([id, icon]) => `  ${JSON.stringify(id)}: ${JSON.stringify(icon)},`);
  return `// Written by tools/gen-integrations-roster.mjs from pill/plugins/integrations/*/icon.svg. Do not edit.
// Each built-in integration's icon as data, by its catalog id (its folder): the root's presentation attributes and its
// shapes, checked against the generator's allowlist. <IntegrationIcon> (parts.tsx) draws them; nothing is set as HTML.

export type IconShape = "path" | "rect" | "circle" | "line" | "polyline" | "polygon" | "ellipse";
export type IconNode = readonly [IconShape, Readonly<Record<string, string>>];
export interface IconDef {
  readonly attrs: Readonly<Record<string, string>>;
  readonly nodes: readonly IconNode[];
}

export const INTEGRATION_ICONS: Readonly<Record<string, IconDef>> = {
${lines.join("\n")}
};
`;
}

/** `brandIcons.gen.ts` from the marks of `brand-icons/` (by file, which is the brand's slug). */
export function brandsText(icons) {
  const lines = Object.entries(icons).map(([id, icon]) => `  ${JSON.stringify(id)}: ${JSON.stringify(icon)},`);
  return `// Written by tools/gen-integrations-roster.mjs from pill/client/app/brand-icons/*.svg. Do not edit.
// The marks of the brands a View may wear that no built-in integration carries, by slug, as data (see icons.gen.ts).

import type { IconDef } from "../settings/integrations/icons.gen";

export const EXTRA_BRAND_ICONS: Readonly<Record<string, IconDef>> = {
${lines.join("\n")}
};
`;
}

const pick = (o, keys) => {
  const out = {};
  for (const k of keys) if (o && o[k] !== undefined && o[k] !== null) out[k] = o[k];
  return out;
};
const INPUT = ["name", "label", "type", "default", "placeholder", "hint", "pattern", "required", "code", "options", "none", "port", "create_url", "create_label", "create_note", "permissions", "min"];
const input = (f) => pick(f, INPUT);
const PAIR = ["extension_name", "stores_label", "stores", "enable_instructions", "pair_instructions", "pair_note", "pair_ttl_secs", "verify_poll_ms", "test_note", "trust_disclosure"];

function way(a) {
  const w = pick(a, ["id", "name", "note", "flow", "preset", "os_permissions", "requires_integrations", "account_from", "local_secret_import", "telegram_auth", "os_support", "scan_hint", "permissions", "login_url_only", "login_same_network", "instead"]);
  if (Array.isArray(a.fields)) w.fields = a.fields.map(input);
  if (Array.isArray(a.secrets)) w.secrets = a.secrets.map(input);
  // The hub signs it in itself (`AuthWay::hub_pkce`): the sheet runs the hub's sign-in, then the program's test.
  if (a.flow === "oauth_pkce" && (a.oauth?.authorize_url || a.oauth?.discovery_url) && a.oauth?.token_env && !(a.login_args ?? []).length) {
    w.hub_signin = true;
    // Where its browser comes back, pinned (`auth.oauth.redirect`): the sheet shows the one address sent.
    if (a.oauth.redirect) w.oauth_redirect = a.oauth.redirect;
    if (a.oauth.fallback_redirect_uri) w.oauth_fallback = a.oauth.fallback_redirect_uri;
    // Pill's broker keeps its client (`auth.oauth.broker_url`): the member allows no address anywhere.
    if (a.oauth.broker_url) w.oauth_redirect = "broker";
  }
  // The program signs itself in with a code its page shows, pasted back (`AuthWay::pastes_code`): the sheet's own field.
  if (a.login_stdin_code === true) w.login_stdin_code = true;
  if (a.login_complete_args?.length) w.login_complete_args = a.login_complete_args;
  // It signs in to IAM Identity Center (`auth.aws_sso`): the hub moves no profile to or from it (`provider_switch_ok`).
  if (a.aws_sso) w.aws_sso = true;
  // `session_env` names what the vault hands back (`BW_SESSION`, a token for `BAO_TOKEN`): the sheet's word for it.
  if (a.vault) w.vault = pick(a.vault, ["unlock_ttl_secs", "session_env"]);
  if (a.extension_pair) w.extension_pair = pick(a.extension_pair, PAIR);
  // A hosted server signed in to with the member's own client: that it is one, and the redirect address its app must
  // allow, which the sheet shows to copy; and of any hosted server, what holds its Read-only to reading. Never its
  // endpoints, scopes or secret.
  const oauth = pick(a.remote_mcp_oauth, ["registration", "client_id", "redirect_uri", "fallback_redirect_uri", "read_only_enforcement"]);
  if (Object.keys(oauth).length) w.remote_mcp_oauth = oauth;
  // A hosted server at the member's own address (`allow_custom_host`): its page says "Your server", never a host.
  if (a.remote_mcp_api_key?.allow_custom_host === true) w.remote_mcp_api_key = { allow_custom_host: true };
  // Its own steps at the vendor's, in place of the integration's.
  if (a.setup_steps?.length) w.setup_steps = a.setup_steps.map((s) => pick(s, ["text", "copy", "url"]));
  // The other built-ins' profiles it is set up from in one click: which values the sheet copies, and only the names of
  // the secrets the machine or the hub copies (never the variables they are kept in).
  if (a.import_from?.length) w.import_from = a.import_from.map((s) => ({ ...pick(s, ["integration_id", "provider_id"]), fields: s.fields ?? {}, secrets: Object.keys(s.secrets), ...pick(s, ["scope_mismatch_hint"]) }));
  return w;
}

/**
 * The fields whose values say whose account a profile's own files were written for, by way in ("" where there is one):
 * those a template seed file (`profiles.seed_files`) is written with that are required, or an address. The hub's own
 * rule (`account_fields`, held 1:1 by its `the_rosters_account_fields_are_the_hubs`), which never changes one in place. Undefined where no file is written with any.
 */
export function accountFields(m) {
  const seeds = (m.profiles?.seed_files ?? []).filter((s) => s.mode === "template");
  const out = {};
  for (const w of m.auth?.providers ?? [m.auth ?? {}]) {
    const id = w.id ?? "";
    const written = new Set(seeds.filter((s) => !s.providers?.length || s.providers.includes(id)).flatMap((s) => [...s.content.matchAll(/\{\{field\.([A-Za-z0-9_]+)/g)].map((x) => x[1])));
    const names = (w.fields ?? []).filter((f) => written.has(f.name) && (f.required !== false || f.type === "url" || f.type === "email")).map((f) => f.name);
    if (names.length) out[id] = names;
  }
  return Object.keys(out).length ? out : undefined;
}

function trim(m, folder) {
  const rt = m.runtime ?? {};
  const out = pick(m, ["id", "name", "display_name", "summary", "about", "instead", "aliases", "tags", "category", "subcategory", "tier", "license", "upstream_repo", "binary_name", "setup_note", "setup_url", "setup_label", "setup_steps", "tips"]);
  out.folder = folder;
  out.runtime = pick(rt, ["mode", "command", "remote_mcp_url", "os_support", "execution_locality", "capability_tiers", "per_machine", "proxy_allowed", "proxy_opt_in", "proxy_max_tier"]);
  // Whether its machine's sandbox holds it, by the hub's own rule (`unconfined`, crates/hub/src/integrations/mcp_bridge.rs).
  const may = m.permissions ?? {};
  if (rt.mode !== "remote_mcp" && (["local_host_only", "macos_node_only"].includes(rt.execution_locality) || may.files?.length || may.os_permissions?.length)) out.runtime.unconfined = true;
  // How the program gets onto a machine, by its strategy alone: what "Version" says of it (`versionSays`).
  if (m.install?.strategy) out.install = { strategy: m.install.strategy };
  if (Array.isArray(m.triggers))
    out.triggers = m.triggers.map((t) => {
      // Whether a check may read its events: said only where not, since left out means yes (`RawTrigger`).
      // Of its parameters, those it cannot run without, by name: Settings asks for none (`listedTriggers`).
      const needs = Object.entries(t.params ?? {}).filter(([, p]) => p.required === true);
      return { ...pick(t, ["id", "name", "kind", "poll_interval_secs", "description", "subscription_only"]), ...(t.filter_script_supported === false ? { filter_script_supported: false } : {}), ...(needs.length ? { params: Object.fromEntries(needs.map(([name]) => [name, { required: true }])) } : {}) };
    });
  const a = m.auth ?? {};
  out.auth = way(a);
  if (Array.isArray(a.providers)) {
    out.auth.providers_label = a.providers_label;
    out.auth.providers = a.providers.map(way);
    // The way a profile from before the providers were given signs in with: it names none.
    if (a.legacy_provider) out.auth.legacy_provider = a.legacy_provider;
  }
  if (m.profiles) out.profiles = pick(m.profiles, ["multi_profile", "config_dir_scope"]);
  const account = accountFields(m);
  if (account) out.profiles.account_fields = account;
  // A Cloud/VPS integration whose agents may make and attach servers as Agent-Managed sandboxes (its profile's
  // "Agent-managed sandboxes" choice): said only where its manifest says it outright.
  if (m.agent_hints?.agent_managed_node?.supported === true) out.agent_managed_node = true;
  return out;
}

// Run as a program (by any path to it: a symlinked folder, another case), never when imported for its parts.
const realOf = (p) => {
  try {
    return realpathSync(p);
  } catch {
    return resolve(p);
  }
};
const isMain = !!process.argv[1] && realOf(process.argv[1]) === realOf(fileURLToPath(import.meta.url));
if (isMain) main();

function main() {
const folders = readdirSync(PLUGINS, { withFileTypes: true })
  .filter((d) => d.isDirectory() && existsSync(join(PLUGINS, d.name, "pill-plugin.json")))
  .map((d) => d.name)
  .sort();
const all = folders.map((f) => trim(JSON.parse(readFileSync(join(PLUGINS, f, "pill-plugin.json"), "utf8")), f));

const text = `// Written by tools/gen-integrations-roster.mjs from pill/plugins/integrations/*/pill-plugin.json. Do not edit.
// The built-in catalog the screens read until the hub answers \`integration.catalog\`, trimmed to what they draw.

import type { RawManifest } from "./types";

export const BUNDLED_MANIFESTS: RawManifest[] = [
${all.map((m) => `  ${JSON.stringify(m)},\n`).join("")}];
`;

// Every built-in has its icon (the catalog draws one on every row); one that is missing or refused stops the run.
const icons = {};
const refused = [];
for (const f of folders) {
  const file = join(PLUGINS, f, "icon.svg");
  if (!existsSync(file)) {
    refused.push(`${f}/icon.svg: missing`);
    continue;
  }
  try {
    icons[f] = parseIcon(readFileSync(file, "utf8"), `${f}/icon.svg`);
  } catch (e) {
    refused.push(e.message);
  }
}
const brands = {};
const brandFiles = existsSync(BRANDS) ? readdirSync(BRANDS).filter((f) => f.endsWith(".svg")).sort() : [];
for (const f of brandFiles) {
  const slug = f.slice(0, -".svg".length);
  if (!/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(slug)) refused.push(`brand-icons/${f}: not a slug`);
  else if (folders.includes(slug)) refused.push(`brand-icons/${f}: the ${slug} integration has this brand's mark already`);
  else {
    try {
      brands[slug] = parseIcon(readFileSync(join(BRANDS, f), "utf8"), `brand-icons/${f}`);
    } catch (e) {
      refused.push(e.message);
    }
  }
}
if (refused.length) {
  console.error(`icons refused:\n  ${refused.join("\n  ")}`);
  process.exit(1);
}
const iconText = iconsText(icons);

const ci = !!process.env.CI && !["0", "false"].includes(process.env.CI.toLowerCase());
const check = process.argv.includes("--check") || (process.argv.includes("--prebuild") && ci);
const outputs = [
  [OUT, text, "roster.gen.ts", `${all.length} manifests`],
  [ICONS_OUT, iconText, "icons.gen.ts", `${Object.keys(icons).length} icons`],
  [BRANDS_OUT, brandsText(brands), "brandIcons.gen.ts", `${Object.keys(brands).length} brands`],
];
const upToDate = (file, want) => existsSync(file) && readFileSync(file, "utf8") === want;

if (check) {
  let stale = false;
  for (const [file, want, what] of outputs) {
    if (!upToDate(file, want)) {
      console.error(`${what} is out of date: run node pill/client/app/tools/gen-integrations-roster.mjs`);
      stale = true;
    }
  }
  if (stale) process.exit(1);
  console.log(outputs.map(([, , what, n]) => `${what}: ${n}, up to date`).join("; "));
} else {
  for (const [file, want, what, n] of outputs) {
    if (upToDate(file, want)) {
      console.log(`${what}: ${n}, up to date`);
    } else {
      writeFileSync(file, want);
      console.log(`wrote ${file}: ${n}, ${want.length} bytes`);
    }
  }
}
}
