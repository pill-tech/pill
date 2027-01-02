#!/usr/bin/env node
// Audits every built-in integration under pill/plugins/integrations/.
//
//   node pill/scripts/audit-integrations.mjs --offline [--require-icons]
//   node pill/scripts/audit-integrations.mjs [--json out.json] [--markdown out.md]
//                                            [--fail-on-advisory] [--report-issue]
//                                            [--version-override folder=version ...]
//   node pill/scripts/audit-integrations.mjs --only folder --require-provenance
//   node pill/scripts/audit-integrations.mjs --self-test
//
// Offline (pull requests, sandboxes): each pill-plugin.json is checked
// against pill/docs/plugins/pill-plugin.schema.json (JSON Schema Draft
// 2020-12, by the small validator below: no dependencies), then against the
// repository's own packaging rules: its folder and id agree, its AUDIT.md is
// there, every download is pinned with a SHA-256 the AUDIT.md repeats, no
// variable it names is one pill refuses (the same lists as the Rust
// validator), and the per-tool rules the catalog was approved with hold
// (Stripe never `listen`s, Uber never runs bare `status`, Bitwarden ships
// only `bw-oss-*` builds, Your Browser never updates itself, and so on), as
// do the catalog's naming rules the schema cannot say (an alias never
// repeats the name; an entry named by its job never names its tool in its
// line; no two entries read the same name; a dropped entry stays dropped).
// AUDIT.md is public, so it never names pill's own process (steps, reviews,
// waves, sandboxes, roles, record ids, internal wiki pages, people or
// machines): AUDIT_JARGON, with upstream's look-alikes exempted phrase by
// phrase in AUDIT_JARGON_ALLOWED. No manifest string names a telemetry SDK's
// package or call (TELEMETRY_SDK_WORDS).
// A download comes from a GitHub release of its upstream, or from the vendor's
// release host or mirror this integration was audited with
// (OFFICIAL_DOWNLOADS). An icon that is there is held to a
// strict SVG allowlist; a missing one is a warning unless --require-icons
// (icons for some catalog slices land in a later wave). The same manifests
// are read by the Rust validator
// (pill_plugin::integration::IntegrationManifest::check); this script is the
// check that needs no build.
//
// Online (the daily workflow): it also asks each upstream for its newest
// release (GitHub Releases, npm, PyPI, crates.io), and for advisories against
// the pinned version it asks both OSV (https://api.osv.dev: npm, PyPI,
// crates.io and Go records) and the upstream repository's own GitHub
// security advisories (GET /repos/{owner}/{repo}/security-advisories), which
// carry fixes OSV does not always map onto a package (OpenBao's /v2 module,
// for one). A lookup that fails is never read as "no advisory": the
// integration shows "unknown", the tracking issue stays open, and the run
// exits 4. The one exception is a repository PRIVATE_UPSTREAMS names, which
// its AUDIT.md says is not public: its 404 is reported as such, and OSV
// answers alone. An organization's IP allow list may refuse the workflow's
// token on a public repository, which GitHub still answers without one: that
// read is asked again anonymously (retryAnonymously).
// It reports; it never changes a manifest. A new upstream version
// is a reviewed pull request that re-pins the version and every SHA-256 by
// hand.
//
// It also reports each pinned version's provenance: GitHub artifact
// attestations and Sigstore/SLSA files on the release, npm provenance, PyPI's
// PEP 740 attestations. That is what upstream publishes, not a signature
// check. A failed lookup is "unknown", never "none"; neither fails the run
// nor opens the tracking issue, and all of them share a time budget
// (PROVENANCE_BUDGET_MS), so the reports are always written. For a pin bump,
// --require-provenance (with --only and one folder) exits 6 when there is
// none, or 4 when it is unknown.
//
// --version-override folder=version checks advisories as if that version
// were pinned (regression tests: an old OpenBao must be flagged). --schema
// checks against another copy of the schema (a branch's, for example).
//
// Exit codes: 0 all good (updates available are reported, not failures);
// 1 a manifest is invalid; 2 an advisory affects a pinned version and
// --fail-on-advisory was given; 3 bad usage; 4 an advisory lookup failed, so
// the result is unknown; 5 --self-test failed; 6 --require-provenance found
// none.

import { readFileSync, readdirSync, existsSync, statSync, writeFileSync, appendFileSync, mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { X509Certificate } from 'node:crypto';
import { isIPv6 } from 'node:net';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const PILL = resolve(here, '..');
const SCHEMA_PATH = join(PILL, 'docs/plugins/pill-plugin.schema.json');
const ROOT = join(PILL, 'plugins/integrations');

// ---------------------------------------------------------------- arguments

const argv = process.argv.slice(2);
const opts = { offline: false, json: null, markdown: null, failOnAdvisory: false, reportIssue: false, requireIcons: false, requireProvenance: false, selfTest: false, printContracts: false, root: ROOT, schema: SCHEMA_PATH, only: null, overrides: new Map() };
for (let i = 0; i < argv.length; i++) {
  const a = argv[i];
  const value = () => {
    if (i + 1 >= argv.length) usage(`${a} needs a value`);
    return argv[++i];
  };
  if (a === '--offline') opts.offline = true;
  else if (a === '--json') opts.json = value();
  else if (a === '--markdown') opts.markdown = value();
  else if (a === '--fail-on-advisory') opts.failOnAdvisory = true;
  else if (a === '--report-issue') opts.reportIssue = true;
  else if (a === '--require-icons') opts.requireIcons = true;
  else if (a === '--require-provenance') opts.requireProvenance = true;
  else if (a === '--self-test') opts.selfTest = true;
  // Hidden: STARTER_CONTRACTS as canonical JSON, for the Rust test that
  // pins this copy to pill_proto::view_contracts (schema_validation.rs).
  else if (a === '--print-contracts') opts.printContracts = true;
  else if (a === '--root') opts.root = resolve(value());
  else if (a === '--schema') opts.schema = resolve(value());
  else if (a === '--only') opts.only = new Set(value().split(','));
  else if (a === '--version-override') {
    const [folder, version] = value().split('=');
    if (!folder || !version) usage('--version-override takes folder=version');
    opts.overrides.set(folder, version);
  } else if (a === '-h' || a === '--help') usage(null, 0);
  else usage(`unknown argument ${a}`);
}
if (opts.reportIssue && opts.overrides.size) usage('--report-issue and --version-override do not mix: an override is a test, not the pinned state');
if (opts.requireProvenance && (opts.offline || opts.only?.size !== 1)) usage('--require-provenance needs --only with one folder, and the network');
if (opts.requireProvenance && opts.overrides.size) usage('--require-provenance and --version-override do not mix: provenance is of the pinned files');
function usage(why, code = 3) {
  if (why) console.error(`audit-integrations: ${why}`);
  console.error('usage: audit-integrations.mjs [--offline] [--require-icons] [--json FILE] [--markdown FILE] [--fail-on-advisory] [--report-issue] [--version-override folder=version] [--root DIR] [--schema FILE] [--only a,b] [--require-provenance] | --self-test');
  process.exit(code);
}

// ------------------------------------------------- JSON Schema (2020-12 subset)

// Every keyword the schema may use. An unknown one fails the run, so a
// schema change can never be silently skipped by this validator.
const ANNOTATIONS = new Set(['$schema', '$id', '$comment', 'title', 'description', 'default', 'deprecated', 'examples', 'readOnly', 'writeOnly', '$defs']);
const KEYWORDS = new Set([
  '$ref', 'type', 'enum', 'const', 'properties', 'patternProperties', 'additionalProperties', 'propertyNames', 'required',
  'minProperties', 'maxProperties', 'items', 'contains', 'minContains', 'maxContains', 'minItems', 'maxItems', 'uniqueItems', 'minLength', 'maxLength',
  'pattern', 'minimum', 'maximum', 'exclusiveMinimum', 'exclusiveMaximum', 'allOf', 'anyOf', 'oneOf', 'not', 'if', 'then', 'else',
]);

const regexCache = new Map();
function re(pattern) {
  if (!regexCache.has(pattern)) regexCache.set(pattern, new RegExp(pattern, 'u'));
  return regexCache.get(pattern);
}

function typeOf(v) {
  if (v === null) return 'null';
  if (Array.isArray(v)) return 'array';
  if (Number.isInteger(v)) return 'integer';
  return typeof v;
}

function deepEqual(a, b) {
  if (a === b) return true;
  if (typeOf(a) !== typeOf(b) || typeof a !== 'object' || a === null) return false;
  if (Array.isArray(a)) return a.length === b.length && a.every((x, i) => deepEqual(x, b[i]));
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => Object.hasOwn(b, k) && deepEqual(a[k], b[k]));
}

function resolveRef(root, ref) {
  if (!ref.startsWith('#/')) throw new Error(`schema $ref ${ref} is not local`);
  return ref.slice(2).split('/').reduce((node, part) => {
    const key = part.replace(/~1/g, '/').replace(/~0/g, '~');
    if (!node || !Object.hasOwn(node, key)) throw new Error(`schema $ref ${ref} does not resolve`);
    return node[key];
  }, root);
}

// Returns a list of "path: why" strings; empty when `value` is valid.
function validate(root, schema, value, path = '$') {
  if (schema === true) return [];
  if (schema === false) return [`${path}: is not allowed here`];
  const errs = [];
  for (const k of Object.keys(schema)) {
    if (!KEYWORDS.has(k) && !ANNOTATIONS.has(k)) throw new Error(`schema keyword ${k} (at ${path}) is not supported by audit-integrations.mjs: teach it before using it`);
  }
  const t = typeOf(value);
  if (schema.$ref) errs.push(...validate(root, resolveRef(root, schema.$ref), value, path));
  if (schema.type !== undefined) {
    const types = [].concat(schema.type);
    const ok = types.some((ty) => ty === t || (ty === 'number' && (t === 'integer' || t === 'number')));
    if (!ok) return [...errs, `${path}: is ${t}, not ${types.join(' or ')}`];
  }
  if (schema.enum && !schema.enum.some((e) => deepEqual(e, value))) errs.push(`${path}: ${JSON.stringify(value)} is not one of ${JSON.stringify(schema.enum)}`);
  if (Object.hasOwn(schema, 'const') && !deepEqual(schema.const, value)) errs.push(`${path}: must be ${JSON.stringify(schema.const)}`);
  if (t === 'string') {
    const len = [...value].length;
    if (schema.minLength !== undefined && len < schema.minLength) errs.push(`${path}: shorter than ${schema.minLength}`);
    if (schema.maxLength !== undefined && len > schema.maxLength) errs.push(`${path}: longer than ${schema.maxLength}`);
    if (schema.pattern !== undefined && !re(schema.pattern).test(value)) errs.push(`${path}: ${JSON.stringify(value)} does not match ${schema.pattern}`);
  }
  if (t === 'integer' || t === 'number') {
    if (schema.minimum !== undefined && value < schema.minimum) errs.push(`${path}: under ${schema.minimum}`);
    if (schema.maximum !== undefined && value > schema.maximum) errs.push(`${path}: over ${schema.maximum}`);
    if (schema.exclusiveMinimum !== undefined && value <= schema.exclusiveMinimum) errs.push(`${path}: not over ${schema.exclusiveMinimum}`);
    if (schema.exclusiveMaximum !== undefined && value >= schema.exclusiveMaximum) errs.push(`${path}: not under ${schema.exclusiveMaximum}`);
  }
  if (t === 'array') {
    if (schema.minItems !== undefined && value.length < schema.minItems) errs.push(`${path}: fewer than ${schema.minItems} items`);
    if (schema.maxItems !== undefined && value.length > schema.maxItems) errs.push(`${path}: more than ${schema.maxItems} items`);
    if (schema.uniqueItems && value.some((x, i) => value.findIndex((y) => deepEqual(x, y)) !== i)) errs.push(`${path}: lists an item twice`);
    if (schema.items !== undefined) value.forEach((item, i) => errs.push(...validate(root, schema.items, item, `${path}[${i}]`)));
    if (schema.contains !== undefined) {
      const held = value.filter((item, i) => validate(root, schema.contains, item, `${path}[${i}]`).length === 0).length;
      const least = schema.minContains ?? 1;
      if (held < least) errs.push(least === 1 ? `${path}: holds no item it must contain` : `${path}: holds ${held} of the items it must contain, fewer than ${least}`);
      if (schema.maxContains !== undefined && held > schema.maxContains) errs.push(`${path}: holds ${held} of the items it must contain, more than ${schema.maxContains}`);
    }
  }
  if (t === 'object') {
    const keys = Object.keys(value);
    if (schema.required) for (const k of schema.required) if (!Object.hasOwn(value, k)) errs.push(`${path}: ${k} is required`);
    if (schema.minProperties !== undefined && keys.length < schema.minProperties) errs.push(`${path}: fewer than ${schema.minProperties} keys`);
    if (schema.maxProperties !== undefined && keys.length > schema.maxProperties) errs.push(`${path}: more than ${schema.maxProperties} keys`);
    if (schema.propertyNames !== undefined) for (const k of keys) errs.push(...validate(root, schema.propertyNames, k, `${path}{${k}}`));
    for (const k of keys) {
      let matched = false;
      if (schema.properties && Object.hasOwn(schema.properties, k)) {
        matched = true;
        errs.push(...validate(root, schema.properties[k], value[k], `${path}.${k}`));
      }
      for (const [p, sub] of Object.entries(schema.patternProperties ?? {})) {
        if (re(p).test(k)) {
          matched = true;
          errs.push(...validate(root, sub, value[k], `${path}.${k}`));
        }
      }
      if (!matched && schema.additionalProperties !== undefined) errs.push(...validate(root, schema.additionalProperties, value[k], `${path}.${k}`));
    }
  }
  if (schema.allOf) schema.allOf.forEach((sub) => errs.push(...validate(root, sub, value, path)));
  if (schema.anyOf && !schema.anyOf.some((sub) => validate(root, sub, value, path).length === 0)) {
    const why = schema.anyOf.map((sub) => validate(root, sub, value, path)[0]).filter(Boolean);
    errs.push(`${path}: matches none of anyOf (${why.join('; ')})`);
  }
  if (schema.oneOf) {
    const n = schema.oneOf.filter((sub) => validate(root, sub, value, path).length === 0).length;
    if (n !== 1) errs.push(`${path}: matches ${n} of oneOf, not exactly 1`);
  }
  if (schema.not !== undefined && validate(root, schema.not, value, path).length === 0) errs.push(`${path}: matches a shape it must not`);
  if (schema.if !== undefined) {
    const branch = validate(root, schema.if, value, path).length === 0 ? schema.then : schema.else;
    if (branch !== undefined) errs.push(...validate(root, branch, value, path));
  }
  return errs;
}


// ------------------------------------------------------- repository rules

// The lists `pill_proto::integrations_exec::DANGEROUS_ENV`,
// `DANGEROUS_ENV_PREFIXES` and `DANGEROUS_ENV_WORDS` hold, name for name, in
// order (the validator's and the node's one list; `pill-plugin`'s
// `the_audit_script_and_schema_list_the_dangerous_env_as_the_node_does`
// holds this script and the schema to them): a variable a manifest names
// anywhere (an override, a secret's `env`, a profile variable, the vault's
// session variable) may not change what program runs or loads, where its
// traffic goes, which certificates it trusts or whether it checks them, or
// where a profile lives.
const DANGEROUS_ENV = new Set([
  'PATH', 'PATHEXT', 'COMSPEC', 'PSMODULEPATH', 'IFS', 'BASH_ENV', 'ENV', 'ZDOTDIR', 'PS4', 'PROMPT_COMMAND', 'HOME', 'SHELL', 'NODE_OPTIONS', 'NODE_PATH', 'NODE_EXTRA_CA_CERTS', 'PYTHONSTARTUP', 'PYTHONPATH', 'PYTHONHOME',
  'PYTHONUSERBASE', 'PERL5OPT', 'PERL5LIB', 'PERLLIB', 'RUBYOPT', 'RUBYLIB', 'JAVA_TOOL_OPTIONS', '_JAVA_OPTIONS', 'JDK_JAVA_OPTIONS', 'DOTNET_STARTUP_HOOKS', 'LUA_INIT', 'LUA_PATH', 'LUA_CPATH', 'GCONV_PATH',
  'GIT_SSH', 'GIT_SSH_COMMAND', 'GIT_ASKPASS', 'SSH_ASKPASS', 'GIT_EXEC_PATH', 'GIT_CONFIG_GLOBAL', 'GIT_CONFIG_SYSTEM', 'GIT_CONFIG_COUNT', 'GIT_CONFIG_PARAMETERS', 'GIT_EXTERNAL_DIFF', 'GIT_PROXY_COMMAND',
  'GIT_TEMPLATE_DIR', 'BROWSER', 'GH_BROWSER', 'LESS', 'LESSOPEN', 'LESSCLOSE', 'HTTPS_PROXY', 'HTTP_PROXY', 'ALL_PROXY', 'NO_PROXY', 'SSL_CERT_FILE', 'SSL_CERT_DIR', 'REQUESTS_CA_BUNDLE', 'CURL_CA_BUNDLE',
  'LOCALDOMAIN', 'HOSTALIASES', 'RES_OPTIONS', 'PYTHONSAFEPATH', 'PYTHONNOUSERSITE', 'GOSUMDB',
  'NODE_TLS_REJECT_UNAUTHORIZED', 'GIT_SSL_NO_VERIFY', 'VAULT_SKIP_VERIFY', 'BAO_SKIP_VERIFY', 'CLOUDSDK_AUTH_DISABLE_SSL_VALIDATION', 'AZURE_CLI_DISABLE_CONNECTION_VERIFICATION', 'PYTHONHTTPSVERIFY',
  'ELECTRON_RUN_AS_NODE',
  // Turn any Bun-compiled standalone CLI into a full `bun`, feed it flags, or
  // open its debugger (`BUN_INSPECT_*` below: preload, connect-to, notify).
  'BUN_BE_BUN', 'BUN_OPTIONS', 'BUN_INSPECT',
  // Where a runtime keeps the packages and compiled code it runs later, and
  // where Bun puts what it installs (`BUN_CONFIG_*` below): the node's to say.
  'DENO_DIR', 'BUN_INSTALL', 'BUN_INSTALL_CACHE_DIR', 'BUN_INSTALL_GLOBAL_DIR', 'BUN_INSTALL_BIN', 'BUN_RUNTIME_TRANSPILER_CACHE_PATH', 'NODE_COMPILE_CACHE', 'PYTHONPYCACHEPREFIX',
  // A JVM's classes, startup options, the `java` macOS's stub runs and its
  // native libraries (a pinned `java -jar ./tool.jar`'s escape hatches).
  'CLASSPATH', 'IBM_JAVA_OPTIONS', 'OPENJ9_JAVA_OPTIONS', 'JAVA_HOME', 'JAVA_LIBRARY_PATH',
  // ImageMagick's configuration and coder folders, and the install folder it
  // reads both from (the node's own strict `policy.xml` on a proxied run).
  'MAGICK_CONFIGURE_PATH', 'MAGICK_CODER_MODULE_PATH', 'MAGICK_CODER_FILTER_PATH', 'MAGICK_HOME',
  // OpenSSL's configuration and native modules, the roots Git and gRPC trust,
  // and whether Node's own `fetch` reads the proxy variables.
  'OPENSSL_CONF', 'OPENSSL_MODULES', 'OPENSSL_ENGINES', 'GIT_SSL_CAINFO', 'GIT_SSL_CAPATH', 'NODE_USE_ENV_PROXY', 'GRPC_DEFAULT_SSL_ROOTS_FILE_PATH',
  // Where Shopify CLI's own HTTP agent sends its traffic, and what it exempts.
  // Never a `SHOPIFY_` prefix: a profile's store is `SHOPIFY_FLAG_STORE`.
  'SHOPIFY_HTTP_PROXY', 'SHOPIFY_HTTPS_PROXY', 'SHOPIFY_NO_PROXY',
  // A GHC program's runtime options: `GHCRTS=-S<file>` writes a file even
  // behind a pinned `--RTS` (hledger, pandoc).
  'GHCRTS',
]);
const DANGEROUS_ENV_PREFIXES = ['LD_', 'DYLD_', 'XDG_', 'GIT_CONFIG_KEY_', 'GIT_CONFIG_VALUE_', 'NPM_CONFIG_', 'LUA_INIT_', 'LUA_PATH_', 'LUA_CPATH_', 'BASH_FUNC_', 'BUN_INSPECT_', 'BUN_CONFIG_', 'TELEGRAM_PROXY_'];
const DANGEROUS_ENV_WORDS = ['SKIP_VERIFY', 'NO_VERIFY', 'TLS_REJECT_UNAUTHORIZED', 'DISABLE_SSL', 'INSECURE', 'SKIP_TLS_VERIFY', 'SSL_VERIFY', 'TLS_VERIFY', 'VERIFY_SSL', 'STRICT_SSL', 'CHECK_CERTIFICATE', 'SSLKEYLOG'];

// Where, in a profile's folder, a program loads code on its own (pill-proto's
// PROFILE_AUTOLOADS): no manifest names a folder or file there, nor inside
// one, any case (profile_subdir_check). One list with Rust, in its order
// (`pill-plugin`'s test holds this one to it).
const PROFILE_AUTOLOADS = [
  'home/.node_modules', 'home/.node_libraries', 'home/.bunfig.toml', 'config/.bunfig.toml',
  'home/.gem/ruby', 'home/.gem/jruby', 'home/.gem/truffleruby', 'data/gem/ruby', 'data/gem/jruby', 'data/gem/truffleruby',
  'home/.zshenv', 'config/zsh', 'home/.config/zsh', 'config/fish', 'data/fish/vendor_conf.d', 'data/fish/vendor_functions.d',
  'home/.profile', 'home/.bash_profile', 'home/.bash_login', 'home/.bash_logout', 'home/.bashrc',
];

function autoloadNamed(path) {
  const lower = String(path).toLowerCase();
  return PROFILE_AUTOLOADS.find((a) => lower === a || lower.startsWith(`${a}/`)) ?? null;
}

function profilePaths(m) {
  const p = m.profiles ?? {};
  return [
    ...Object.entries(p.extra_dir_envs ?? {}).map(([name, path]) => [`profiles.extra_dir_envs.${name}`, path]),
    ...Object.entries(p.file_envs ?? {}).map(([name, path]) => [`profiles.file_envs.${name}`, path]),
    ...(p.seed_files ?? []).map((seed, i) => [`profiles.seed_files[${i}].path`, seed?.path]),
  ].filter(([, path]) => typeof path === 'string');
}

function dangerousEnv(name) {
  const upper = name.toUpperCase();
  return DANGEROUS_ENV.has(upper) || DANGEROUS_ENV_PREFIXES.some((p) => upper.startsWith(p)) || DANGEROUS_ENV_WORDS.some((w) => upper.includes(w));
}

// pill-node's own backstop (`pill_proto::integrations_exec::env_reserved`)
// refuses more than the dangerous list at every run: what it keeps as the
// person's own or loads code from (`NODE_RESERVED_ENV`), every `GIT_CONFIG*`
// and `BUN_INSPECT*` (`NODE_RESERVED_ENV_PREFIXES`),
// what it sets itself (`PILL_THREAD_ID`), the folders it isolates and its
// zero-telemetry baseline. A manifest naming
// one never connects (Apple Notes shipped `EDITOR: ""`). The baseline is
// still an override's to say its tool's own way (`DISABLE_TELEMETRY:
// "true"`), and a profile's config folder may be one the node isolates
// itself (Blender's `BAKU_RUNTIME_DIR`).
const ENV_RESERVED_EXTRA = new Set(['GEM_HOME', 'GEM_PATH', 'CLASSPATH', 'EDITOR', 'VISUAL', 'PAGER', 'USER', 'LOGNAME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'HOMEDRIVE', 'HOMEPATH', 'TEMP', 'TMP', 'SYSTEMROOT', 'WINDIR', 'SYSTEMDRIVE', 'PROGRAMDATA', 'PROGRAMFILES']);
// What the node sets itself on every run (`HOST_SET_ENV`): the thread a run
// belongs to, which a manifest must never forge.
const HOST_SET_ENV = new Set(['PILL_THREAD_ID']);
const ENV_RESERVED_PREFIXES = ['GIT_CONFIG', 'BUN_INSPECT'];
const ISOLATED_ENV = new Set(['XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_CACHE_HOME', 'XDG_STATE_HOME', 'TMPDIR', 'BAKU_RUNTIME_DIR']);
const TELEMETRY_BASELINE = new Set(['DO_NOT_TRACK', 'NO_UPDATE_NOTIFIER', 'OTEL_SDK_DISABLED', 'DISABLE_TELEMETRY']);

function envReserved(name) {
  const upper = name.toUpperCase();
  return dangerousEnv(upper) || ENV_RESERVED_EXTRA.has(upper) || HOST_SET_ENV.has(upper) || ENV_RESERVED_PREFIXES.some((p) => upper.startsWith(p)) || ISOLATED_ENV.has(upper) || upper === 'HOME' || TELEMETRY_BASELINE.has(upper);
}

// Whether `name`, given at `where`, is one the node refuses from a manifest.
function reservedAt(where, name) {
  const upper = name.toUpperCase();
  if (where === 'runtime.env_overrides' && TELEMETRY_BASELINE.has(upper)) return false;
  if (where === 'profiles.config_dir_env' && ISOLATED_ENV.has(upper) && !dangerousEnv(upper)) return false;
  return envReserved(upper);
}

// Programs that are never an integration's own program (same lists as Rust).
const SHELLS = new Set(['sh', 'bash', 'zsh', 'dash', 'ksh', 'mksh', 'fish', 'csh', 'tcsh', 'ash', 'cmd', 'powershell', 'pwsh', 'wsl', 'nu', 'xonsh', 'elvish']);
// `LAUNCHERS` is `crates/plugin/src/integration.rs`'s, name for name, in order.
const LAUNCHERS = new Set([
  'npx', 'pnpx', 'bunx', 'uvx', 'pipx', 'xargs', 'nohup', 'timeout', 'nice', 'ionice', 'sudo', 'doas', 'su', 'runuser', 'script', 'open', 'launchctl', 'setsid', 'stdbuf', 'chroot', 'nsenter', 'unshare', 'exec',
  'command', 'start', 'cscript', 'wscript', 'mshta', 'rundll32', 'osascript', 'busybox', 'toybox', 'coreutils', 'env', 'watch', 'flock', 'strace', 'ltrace', 'gdb', 'lldb', 'time', 'caffeinate', 'systemd-run',
  'tsx', 'ts-node', 'ts-node-esm', 'ts-node-script', 'ts-node-cwd', 'ts-node-transpile-only', 'ts-script', 'esno', 'esmo', 'babel-node', 'ts-node-dev', 'tsnd', 'vite-node',
  'r', 'erl', 'jshell', 'kotlin', 'kotlinr', 'scala', 'scala-cli',
  'javaw', 'jrunscript', 'jjs', 'jdb',
  'npm', 'pnpm', 'yarn',
  'uv', 'pip', 'corepack', 'yarnpkg', 'gem', 'go',
]);

// A program's names to check: its file name, lower case, without `.exe` or
// `.com` (Windows runs either for a bare name), and that name without a
// trailing version (`python3.12` is `python`). A version after a hyphen goes
// with it when it starts with a digit (`bash-5.2`, `node-20`,
// `ts-node-20`), never otherwise (`scala-cli`, `node-`, `node-.`). Both, as
// `pill_proto::integrations_exec::program_names` reads them, so `rundll32`
// is caught as itself.
function programNames(command) {
  let base = command.split(/[/\\]/).pop().toLowerCase();
  if (base.endsWith('.exe') || base.endsWith('.com')) base = base.slice(0, -4);
  const stem = base.replace(/(?:-\d[\d.]*|[\d.]+)$/, '');
  return stem && stem !== base ? [base, stem] : [base];
}

// Every variable name a manifest gives, with where it is.
function envNames(m) {
  const out = [];
  for (const k of Object.keys(m.runtime?.env_overrides ?? {})) out.push(['runtime.env_overrides', k]);
  for (const s of m.auth?.secrets ?? []) if (s.env) out.push([`auth.secrets ${s.name}`, s.env]);
  if (m.profiles?.config_dir_env) out.push(['profiles.config_dir_env', m.profiles.config_dir_env]);
  if (m.profiles?.profile_env_var) out.push(['profiles.profile_env_var', m.profiles.profile_env_var]);
  if (m.profiles?.session_scope_env) out.push(['profiles.session_scope_env', m.profiles.session_scope_env]);
  if (m.auth?.vault?.session_env) out.push(['auth.vault.session_env', m.auth.vault.session_env]);
  // Every way in: its fields', vault's and OAuth token's variables.
  for (const [at, way] of [['auth', m.auth], ...(m.auth?.providers ?? []).map((p) => [`auth.providers[${p.id}]`, p])]) {
    for (const f of way?.fields ?? []) if (f.env) out.push([`${at}.fields ${f.name}`, f.env]);
    if (way?.oauth?.token_env) out.push([`${at}.oauth.token_env`, way.oauth.token_env]);
    if (at !== 'auth') {
      for (const k of Object.keys(way?.env_overrides ?? {})) out.push([`${at}.env_overrides`, k]);
      for (const s of way?.secrets ?? []) if (s.env) out.push([`${at}.secrets ${s.name}`, s.env]);
      if (way?.vault?.session_env) out.push([`${at}.vault.session_env`, way.vault.session_env]);
    }
  }
  return out;
}

// Whether `host` is one `allowed` names: itself, or a name under a `*.`
// wildcard (pill_proto::integrations_exec::network_host_covered).
const hostCovered = (allowed, host) => (allowed ?? []).some((name) => {
  const n = String(name).trim().toLowerCase();
  return n.startsWith('*.') ? host.endsWith(n.slice(1)) && host.length > n.length - 1 : n === host;
});

// An OAuth device sign-in the profile's machine runs itself
// (pill_plugin::integration::AuthWay::oauth_device): what the schema cannot
// say of it, as IntegrationManifest::check_oauth_device does. Its addresses
// are on hosts `permissions.network` names, and it is a `cli`'s.
function deviceSignInProblems(m) {
  const out = [];
  for (const [at, w] of [['auth', m.auth], ...(m.auth?.providers ?? []).map((p) => [`auth.providers[${p.id}]`, p])]) {
    const o = w?.oauth;
    if (w?.flow !== 'device_code' || (w.login_args ?? []).length || !(o?.device_url && o.token_url && o.client_id && o.token_env)) continue;
    if (m.runtime?.mode !== 'cli') out.push(`${at}.oauth: a device sign-in the hosting machine runs is for runtime.mode cli`);
    for (const k of ['device_url', 'token_url', 'revoke_url']) {
      if (!o[k]) continue;
      const host = hostOf(o[k]).toLowerCase();
      if (!hostCovered(m.permissions?.network, host)) out.push(`${at}.oauth.${k} is at ${host}, which permissions.network does not name`);
    }
  }
  return out;
}

// The name a package is published under: a uv package_spec's PEP 508
// extras left off (`edgartools[ai]` is `edgartools` on PyPI, OSV and
// GitHub advisories); every other strategy's spec as written.
function packageBaseName(install) {
  const spec = install?.package_spec;
  if (typeof spec !== 'string') return spec;
  return install.strategy === 'uv' ? spec.replace(/\[.*$/, '') : spec;
}

// A Python name as PEP 503 compares it: lower case, runs of - _ . one -.
function normalizePython(name) {
  return name.toLowerCase().replace(/[-_.]+/g, '-');
}

// Whether `install.constraints` holds `name` (PEP 503) to at least `floor`:
// its entry has a `>=`, `==`, `~=` or `>` comparator of `floor` or higher.
function constraintFloorHeld(install, name, floor) {
  for (const entry of install?.constraints ?? []) {
    const head = /^([A-Za-z0-9][A-Za-z0-9._-]*)(.*)$/.exec(String(entry));
    if (!head || normalizePython(head[1]) !== normalizePython(name)) continue;
    for (const [, , version] of head[2].matchAll(/(>=|==|~=|>)\s*([0-9][0-9A-Za-z.+-]*)/g)) {
      if (parseVersion(version) && cmpVersion(version, floor) >= 0) return true;
    }
  }
  return false;
}

// An icon is one drawing in these elements and attributes only. Its paint is
// `none`, `currentColor` (follows Dark and Light) or a literal colour (a
// brand's own: `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, numeric `rgb()` or
// `rgba()`), never a reference or keyword (`url(...)`, `var(...)`, `red`).
// No entities, comments, doctypes, processing instructions (but the XML
// declaration), links or `url(...)` anywhere.
const SVG_ELEMENTS = new Set(['svg', 'g', 'path', 'circle', 'ellipse', 'rect', 'line', 'polyline', 'polygon', 'title', 'desc']);
const SVG_TEXT_ELEMENTS = new Set(['title', 'desc']);
const SVG_ATTRIBUTES = new Set([
  'xmlns', 'viewBox', 'width', 'height', 'version', 'role', 'aria-hidden', 'aria-label', 'focusable',
  'fill', 'stroke', 'stroke-width', 'stroke-linecap', 'stroke-linejoin', 'stroke-miterlimit', 'stroke-dasharray', 'stroke-dashoffset', 'fill-rule', 'clip-rule', 'opacity', 'fill-opacity', 'stroke-opacity',
  'd', 'cx', 'cy', 'r', 'rx', 'ry', 'x', 'y', 'x1', 'y1', 'x2', 'y2', 'points', 'transform',
]);
const SVG_PAINT = /^(?:none|currentColor|#[0-9a-fA-F]{3,4}|#[0-9a-fA-F]{6}|#[0-9a-fA-F]{8}|rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*(?:,\s*(?:0|1|0?\.\d+)\s*)?\))$/;

function checkSvg(svg) {
  const errs = [];
  let body = svg.replace(/^\uFEFF?\s*<\?xml\s[^?]*\?>/, '');
  if (/<[!?]/.test(body)) errs.push('holds a doctype, entity declaration, comment, CDATA or processing instruction');
  if (/&(?!(?:amp|lt|gt|quot|apos);)/.test(body)) errs.push('holds a character or entity reference other than &amp; &lt; &gt; &quot; &apos;');
  const stack = [];
  let sawRoot = false;
  let covered = 0;
  for (const [token] of body.matchAll(/<[^>]*>|[^<]+/g)) {
    covered += token.length;
    if (!token.startsWith('<')) {
      if (token.trim() && !SVG_TEXT_ELEMENTS.has(stack.at(-1))) errs.push(`holds text outside <title>/<desc>: ${JSON.stringify(token.trim().slice(0, 40))}`);
      continue;
    }
    if (/^<[!?]/.test(token)) continue; // reported above
    const close = /^<\/([A-Za-z][\w:.-]*)\s*>$/.exec(token);
    if (close) {
      if (stack.pop() !== close[1]) errs.push(`closes <${close[1]}> out of order`);
      continue;
    }
    const open = /^<([A-Za-z][\w:.-]*)([\s\S]*?)(\/?)>$/.exec(token);
    if (!open) {
      errs.push(`has a malformed tag ${JSON.stringify(token.slice(0, 40))}`);
      continue;
    }
    const [, name, attrText, selfClose] = open;
    if (!sawRoot && name !== 'svg') errs.push(`starts with <${name}>, not <svg>`);
    sawRoot = true;
    if (!SVG_ELEMENTS.has(name)) errs.push(`uses <${name}>, which icons may not`);
    const leftover = attrText.replace(/\s+([^\s=]+)\s*=\s*("[^"]*"|'[^']*')/g, (_, attr, quoted) => {
      const value = quoted.slice(1, -1);
      if (!SVG_ATTRIBUTES.has(attr)) errs.push(`<${name}> uses the attribute ${attr}`);
      if (attr === 'xmlns' && value !== 'http://www.w3.org/2000/svg') errs.push(`xmlns is ${JSON.stringify(value)}`);
      if ((attr === 'fill' || attr === 'stroke') && !SVG_PAINT.test(value.trim())) errs.push(`<${name}> ${attr}=${JSON.stringify(value)}: paint with none, currentColor or a literal colour`);
      if (/url\s*\(|javascript:|data:|expression\s*\(|@import/i.test(value)) errs.push(`<${name}> ${attr} holds a link or url()`);
      return '';
    });
    if (leftover.trim()) errs.push(`<${name}> has attributes that are not name="value": ${JSON.stringify(leftover.trim().slice(0, 40))}`);
    if (!selfClose) stack.push(name);
  }
  if (covered !== body.length) errs.push('has a tag that never closes');
  if (!sawRoot) errs.push('has no <svg> element');
  if (stack.length) errs.push(`leaves <${stack.join('>, <')}> open`);
  return [...new Set(errs)];
}

// The tools of Microsoft 365's server no agent is given (its sign-in, this
// machine's files, change notices sent to any web address, and `graph-batch`,
// which can make any of those requests itself), and the `--enabled-tools` pattern that leaves them out (tested any case, against
// each whole name).
const M365_NEVER = ['login', 'logout', 'select-account', 'remove-account', 'download-bytes-to-file', 'upload-attachment-from-file', 'create-subscription', 'update-subscription', 'reauthorize-subscription', 'graph-batch'];
const M365_TOOLS = `^(?!(?:${M365_NEVER.join('|')})$).+`;
const M365_HOSTS = ['login.microsoftonline.com', 'graph.microsoft.com', '*.sharepoint.com', '*.svc.ms', '*.1drv.com', '*.livefilestore.com', '*.microsoftpersonalcontent.com'];

const has = (list, words) => (list ?? []).some((entry) => entry.length === words.length && entry.every((w, i) => w.toLowerCase() === words[i]));

// A CLI whose browser sign-in lands in a file under HOME (`where`): HOME is
// each profile's own on every system, and agents never sign it in or out.
function ownHome(m, err, name, where, blocked) {
  if (m.profiles?.isolate_home !== true) err(`${name} keeps its sign-in in ${where}: profiles.isolate_home true, so it is each profile's own on macOS too`);
  for (const words of blocked) if (!has(m.runtime?.blocked_subcommands, words)) err(`${name} must block ${JSON.stringify(words)} for agents`);
}

// Shopify's blocklist as audited (AUDIT.md, Commands; waves/active #13344):
// every spelling found of an upgrade, a plugin, a scaffold, a listener, a
// sign-in or a store change, spaced, colon and spaced-then-colon.
const SHOPIFY_BLOCKED = [
  ['upgrade'], ['config', 'autoupgrade', 'on'], ['config:autoupgrade:on'], ['config', 'autoupgrade:on'], ['config', 'autocorrect', 'on'], ['config:autocorrect:on'],
  ['config', 'autocorrect:on'], ['plugins'], ['plugins', 'install'], ['plugins', 'add'], ['plugins', 'link'], ['plugins', 'update'],
  ['plugins:install'], ['plugins:add'], ['plugins:link'], ['plugins:update'], ['plugins:reset'], ['plugins:uninstall'],
  ['plugins:unlink'], ['plugins:remove'], ['plugins:inspect'], ['app', 'init'], ['app:init'], ['app', 'dev'],
  ['app:dev'], ['app', 'graphiql'], ['app:graphiql'], ['app', 'webhook', 'trigger'], ['app:webhook:trigger'], ['app', 'webhook:trigger'],
  ['theme', 'init'], ['theme:init'], ['theme', 'dev'], ['theme:dev'], ['theme', 'console'], ['theme:console'],
  ['theme', 'language-server'], ['theme:language-server'], ['store', 'graphiql'], ['store:graphiql'], ['store', 'open'], ['store:open'],
  ['hydrogen', 'init'], ['hydrogen:init'], ['hydrogen', 'upgrade'], ['hydrogen:upgrade'], ['hydrogen', 'login'], ['hydrogen:login'],
  ['hydrogen', 'logout'], ['hydrogen:logout'], ['hydrogen', 'dev'], ['hydrogen:dev'], ['hydrogen', 'preview'], ['hydrogen:preview'],
  ['hydrogen', 'debug', 'cpu'], ['hydrogen:debug:cpu'], ['hydrogen', 'debug:cpu'], ['auth'], ['auth:login'], ['auth:logout'],
  ['store', 'auth'], ['store:auth'], ['store:auth:list'], ['store', 'auth:list'], ['store', 'stripe-auth'], ['store:stripe-auth'],
  ['store', 'create'], ['store:create:dev'], ['store:create:preview'], ['store', 'create:dev'], ['store', 'create:preview'], ['store', 'delete'],
  ['store:delete'], ['send-analytics'],
];
// CircleCI (dev.pill.circleci) as audited: AUDIT.md, Blocked flags and subcommands.
const CIRCLECI_FLAGS = ['--jq', '--config', '-c'];
const CIRCLECI_BLOCKED = [['env'], ['setting'], ['mcp'], ['extension'], ['auth', 'login']];
const FIGMA_BLOCKED = [['connect', 'migrate'], ['connect', 'unpublish']];
const SHOPIFY_FLAGS = ['--store', '-s', '--allow-mutations', '--output-file'];

// ElevenLabs (dev.pill.elevenlabs) as audited: elevenlabs/AUDIT.md. Each
// region is a server of its own; the scopes are the server's own names.
const ELEVENLABS_REGIONS = {
  global: 'api.elevenlabs.io', eu: 'api.eu.residency.elevenlabs.io', in: 'api.in.residency.elevenlabs.io', sg: 'api.sg.residency.elevenlabs.io',
};
const ELEVENLABS_HOSTS = [
  'api.elevenlabs.io', 'api.us.elevenlabs.io', 'elevenlabs.io', 'api.eu.residency.elevenlabs.io', 'eu.residency.elevenlabs.io',
  'api.in.residency.elevenlabs.io', 'in.residency.elevenlabs.io', 'api.sg.residency.elevenlabs.io', 'sg.residency.elevenlabs.io',
];
const ELEVENLABS_READS = ['user_read', 'speech_history_read', 'convai_read', 'pronunciation_dictionaries_read', 'ads_read'];
// Generations spend credits; the rest change the workspace: Standard only.
const ELEVENLABS_WRITES = ['text_to_speech', 'voice_generation', 'image_video_generation', 'flows', 'convai_write', 'pronunciation_dictionaries_write', 'ads_write'];

// Drata (dev.pill.drata) as audited: drata/AUDIT.md. Each region is a server
// of its own, and its tokens name that region's own audience and Auth0 issuer.
const DRATA_REGIONS = { us: 'mcp.drata.com', eu: 'mcp-euc1.drata.com', apac: 'mcp-apse2.drata.com' };
const DRATA_SIBLINGS = [
  { resource: 'https://mcp.drata.com', audience: 'https://mcp-us.drata.com', issuer: 'https://drata-prod.us.auth0.com/' },
  { resource: 'https://mcp-euc1.drata.com', audience: 'https://mcp-eu.drata.com', issuer: 'https://drata-prod.eu.auth0.com/' },
  { resource: 'https://mcp-apse2.drata.com', audience: 'https://mcp-apac.drata.com', issuer: 'https://drata-prod.au.auth0.com/' },
];
// Written out whole: anyone can have a tenant under auth0.com.
const DRATA_HOSTS = [
  'mcp.drata.com', 'mcp-us.drata.com', 'drata-prod.us.auth0.com', 'mcp-euc1.drata.com', 'mcp-eu.drata.com', 'drata-prod.eu.auth0.com',
  'mcp-apse2.drata.com', 'mcp-apac.drata.com', 'drata-prod.au.auth0.com',
];

// What AppDrop is never suggested for: developers' flows, store releases,
// simulator QA and web tools.
const APPDROP_EXCLUDED = [
  'fastlane', 'eas build', 'testflight upload', 'play store release', 'app store submission', 'simulator', 'emulator', 'pwa', 'web app',
  // A developer's TestFlight, Play Console or build tooling (owner addendum
  // #1, #32221), each directional: "without TestFlight", "without Play
  // Console" and "without App Store Connect" from a person sharing their app
  // stay (Review 2, #33799).
  'to testflight', 'through testflight', 'on testflight', 'onto testflight', 'testflight build', 'testflight beta',
  'to play console', 'in play console', 'on play console', 'via play console', 'through play console', 'play console upload', 'play console track', 'play console release',
  'to app store connect', 'in app store connect', 'app store connect upload',
  // `ci` alone vetoes "ci pipeline" and "ci cd" too (a one-word term
  // matches the word wherever said).
  'internal testing', 'xcodebuild', 'gradle', 'ci', 'beta testers',
];
// Bare vetoes that would also refuse a person's "without Play Console" or
// "without App Store Connect": never in exclude_terms.
const APPDROP_UNDIRECTED = ['play console', 'app store connect', 'testflight'];
// One-word platform and file tags: each weighs a tag (3, FIT_LEAST), so a
// developer's task that only names a platform would be offered AppDrop.
const APPDROP_PLATFORM_TAGS = ['ios', 'android', 'macos', 'ipa', 'apk'];
// What AppDrop's positive words (what it fits, its summary, about, summary
// line, display name, aliases and tags) never say: `Entry::words` matches
// them, so a developer's task would find it. A build, version, update,
// distribution or devices beside a platform word ("speed up the Mac build",
// "update WhatsApp on my iPhone") weighs 4, past FIT_LEAST (Review 3,
// #34084); the same-link update story lives in setup_note, never matched.
// Each is matched by its stems, as `Entry::words` matches (`stem`): "device",
// "versions", "updated", "building" or "distributions" is caught as surely
// as the form written here (#34223 M6).
const APPDROP_DEVELOPER_WORDS = ['testflight', 'play console', 'technical'];
const APPDROP_BUILD_WORDS = ['build', 'builds', 'version', 'update', 'updates', 'distribution', 'devices'];
APPDROP_DEVELOPER_WORDS.push(...APPDROP_BUILD_WORDS);

// `crates/hub/src/integrations/suggest.rs` `stem`, step for step: suffixes
// (`STEM_SUFFIXES`, longest first) stripped while a stem keeps three
// letters, a doubled last letter undone (never `ll`, `ss`, `zz`), a last
// `y` of a word with a vowel an `i`, a last `ll` of a longer word one `l`.
// A word under four letters is its own stem, as is one that is no plural
// (`STEM_NO_PLURAL`).
const STEM_SUFFIXES = ['ings', 'ies', 'ing', 'ers', 'es', 'ed', 'er', 's', 'e'];
const STEM_NO_PLURAL = ['canvas', 'news'];
function stem(word) {
  if (STEM_NO_PLURAL.includes(word)) return word;
  const once = (w) => {
    if ([...w].length < 4) return null;
    for (const suffix of STEM_SUFFIXES) {
      if (!w.endsWith(suffix)) continue;
      const rest = w.slice(0, w.length - suffix.length);
      if ([...rest].length < 3) continue;
      if (suffix === 'ies') return `${rest}i`;
      const chars = [...rest];
      const [last, before] = [chars[chars.length - 1], chars[chars.length - 2]];
      const doubled = ['ing', 'ings', 'ed', 'er', 'ers'].includes(suffix) && last === before && /\p{L}/u.test(last) && !['l', 's', 'z'].includes(last);
      return doubled && chars.length > 3 ? chars.slice(0, -1).join('') : rest;
    }
    if (w.endsWith('y')) {
      const rest = w.slice(0, -1);
      if (/[aeiou]/.test(rest)) return `${rest}i`;
    }
    return null;
  };
  let out = word;
  for (let i = 0; i < 6; i++) {
    const shorter = once(out);
    if (shorter === null || STEM_NO_PLURAL.includes(out)) break;
    out = shorter;
  }
  if (out.endsWith('ll') && [...out].length >= 5) out = out.slice(0, -1);
  return out;
}

// Where a text says `phrase` by its stems, word for word: the words as said
// ("Builds"), or null.
function saysByStem(text, phrase) {
  const said = String(text).toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
  const want = phrase.split(' ').map(stem);
  for (let at = 0; at + want.length <= said.length; at++) {
    if (want.every((w, i) => stem(said[at + i]) === w)) return said.slice(at, at + want.length).join(' ');
  }
  return null;
}
// The clauses of a recommend-when note as `fits_when` / `not_for` split them
// (crates/hub/src/integrations/catalog.rs): at ". " and "; ", a clause starting
// "Not " or "Never " being what it is not for.
function noteClauses(note) {
  return String(note ?? '').split('. ').flatMap((s) => s.split('; '));
}
function negativeClause(clause) {
  const lower = clause.trimStart().toLowerCase();
  return lower.startsWith('not ') || lower.startsWith('never ');
}

// AppDrop (dev.pill.appdrop) as audited: AUDIT.md, Blocked subcommands,
// Blocked flags, Output redaction.
const APPDROP_VERSION = '0.14.1';
const APPDROP_BLOCKED = [['chat'], ['login'], ['logout'], ['links']];
const APPDROP_FLAGS = ['--origin', '--chat', '--key', '--token'];
// What a run may print, and what must be gone from it once every pattern
// has scrubbed it: the key itself, and for a JSON field its name too.
const APPDROP_REDACTED = [
  ['manageKey', '{"id":"abcdefghij","manageKey":"k3y_ABC-def"}', ['k3y', '"manageKey"']],
  ['manageUrl', '{"manageUrl": "https://appdrop.app/d/abcdefghij/manage#k3y"}', ['k3y', '"manageUrl"']],
  ['claimUrl', '{"claimUrl":"https://appdrop.app/claim#id=abcdefghij&key=k3y"}', ['k3y', '"claimUrl"']],
  ['a /manage# fragment', 'update link: https://appdrop.app/d/abcdefghij/manage#k3y_ABC-def', ['k3y']],
  ['a /claim# fragment', 'claim: https://appdrop.app/claim#id=abcdefghij&key=k3y%2Bx', ['k3y']],
];
// AppDrop's own upload output asks the reader to run `npx -y appdrop@latest
// chat`, and its USAGE text (on --help, a bare run or an unknown option)
// `npx appdrop chat ...` without -y (an outside wake path into an agent's
// shell): each scrubbed from every run, as [sample, what must be gone].
const APPDROP_CHAT_PROMPTS = [
  ['Questions? Run npx -y appdrop@latest chat --drop abcdefghij', 'npx -y appdrop'],
  ['  npx appdrop chat connect <share link> | chat instructions', 'npx appdrop'],
  ['See "npx appdrop chat instructions" for wake setup', 'npx appdrop'],
];
function appdropScrubbed(patterns, sample) {
  let out = sample;
  for (const p of patterns) {
    try { out = out.replace(new RegExp(p, 'g'), '[redacted]'); } catch { /* a pattern that does not compile scrubs nothing */ }
  }
  return out;
}

// A hosted server whose Read-only grant must never write: its documented
// address, read_only and standard offered (read_only first), Read-only held
// by `enforcement`, and, where scopes hold it, exactly `readOnlyScopes` at
// Read-only with none of `writeScopes`. Its triggers, if any, only ever poll
// one of its tools that reads (`mcp_poll`).
function hostedReadOnly(m, err, name, url, enforcement, readOnlyScopes, writeScopes) {
  if (m.tier !== 'official_remote_mcp' || m.install?.strategy !== 'remote_mcp' || m.runtime?.mode !== 'remote_mcp') err(`${name} is its own hosted MCP: tier official_remote_mcp, install.strategy and runtime.mode remote_mcp`);
  if (m.runtime?.remote_mcp_url !== url) err(`${name} runs at ${url}, the address its documentation names and its metadata's resource`);
  if (m.auth?.flow !== 'remote_mcp_oauth' || m.auth?.secrets?.length) err(`${name} signs in with OAuth and keeps no key: auth.flow remote_mcp_oauth, no secrets`);
  if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err(`${name} offers Read-only first, then Standard: capability_tiers ["read_only", "standard"]`);
  const oauth = m.auth?.remote_mcp_oauth ?? {};
  if (oauth.read_only_enforcement !== enforcement) err(`${name}'s Read-only is held by ${enforcement}: auth.remote_mcp_oauth.read_only_enforcement ${JSON.stringify(enforcement)}`);
  const scopes = oauth.scopes;
  const atReadOnly = Array.isArray(scopes) ? scopes : scopes?.read_only;
  if (readOnlyScopes && !deepEqual(atReadOnly, readOnlyScopes)) err(`${name}'s Read-only asks for ${JSON.stringify(readOnlyScopes)} alone: auth.remote_mcp_oauth.scopes.read_only`);
  for (const scope of writeScopes) if ((atReadOnly ?? []).includes(scope)) err(`${name}'s Read-only never asks for ${scope}`);
  for (const t of m.triggers ?? []) if (t.kind !== 'mcp_poll') err(`${name} runs no program and takes no webhook: trigger ${t.id} is of kind mcp_poll, never ${t.kind}`);
  for (const why of toolTriggerProblems(m)) err(`${name}: ${why}`);
}

// Recruiting and HR hosted servers (workable/AUDIT.md, deel/AUDIT.md):
// scopes no level ever asks for.
const WORKABLE_NEVER = ['w_offers', 'w_members', 'w_departments', 'w_reviews', 'w_surveys', 'w_requisitions', 'w_employees', 'w_jobs'];
// Quarto's Standard allowlist and its blocked subcommands (quarto/AUDIT.md).
const QUARTO_STANDARD = [['render'], ['convert'], ['create'], ['remove'], ['inspect'], ['check'], ['list'], ['tools'], ['help']];
// The two-word entries are tool lifecycle under words Standard allows: `tools install|update|uninstall`
// and `remove tool|tinytex|chromium|chrome-headless-shell|verapdf` download or delete global tools.
const QUARTO_BLOCKED = [['preview'], ['serve'], ['install'], ['uninstall'], ['update'], ['pandoc'], ['typst'], ['run'], ['add'], ['use'], ['call'], ['tools', 'install'], ['tools', 'update'], ['tools', 'uninstall'], ['remove', 'tool'], ['remove', 'tinytex'], ['remove', 'chromium'], ['remove', 'chrome-headless-shell'], ['remove', 'verapdf']];
// Python `argparse` built-ins with a blocked one-letter flag: CPython before
// 3.11.9 and 3.12.0 to 3.12.2 read the text after `=` in a single-dash
// word of a flag that takes no value as more flags (`-m=b` is `-m -b`), past
// the runner's cluster match, which reads before `=` alone. A uv install runs
// on the machine's default Python, so each reads them as `argparse` does
// (runtime.argparse_clusters). Click CLIs refuse `-m=b` themselves.
const ARGPARSE_CLUSTER_BUILTINS = ['dev.pill.adeu', 'dev.pill.burp-suite', 'dev.pill.citeurl', 'dev.pill.opentimelineio', 'dev.pill.prowler'];
// The one-letter flags runtime.argparse_clusters reads after `=`: runtime.blocked_flags'
// own, and those pill passes itself and refuses a caller (profiles.profile_flag and
// config_dir_flag, a secret config file's flag, every runtime.tier_runtime pin), each by
// its name before `=`.
function argparseOneLetterFlags(manifest) {
  const p = manifest.profiles ?? {};
  const words = [
    ...(manifest.runtime?.blocked_flags ?? []).map((f) => f.flag),
    p.profile_flag, p.config_dir_flag, p.secret_config_file?.flag,
    ...Object.values(manifest.runtime?.tier_runtime ?? {}).flatMap((pins) => pins?.args ?? []),
  ];
  return words.filter((w) => typeof w === 'string').map((w) => w.split('=')[0]).filter((name) => /^-[^-]$/u.test(name));
}
function argparseClusterProblems(manifest, audit) {
  const out = [];
  const on = manifest.runtime?.argparse_clusters === true;
  if (ARGPARSE_CLUSTER_BUILTINS.includes(manifest.id) && !on) out.push('a Python argparse CLI with a blocked one-letter flag reads `-m=b` as `-m -b` on CPython before 3.11.9 and 3.12.0-3.12.2: runtime.argparse_clusters true');
  if (on && argparseOneLetterFlags(manifest).length === 0) out.push('runtime.argparse_clusters reads one-letter blocked flags after `=`, and runtime.blocked_flags lists none (nor do the profile, secret config file or level flags pill passes itself): leave it out');
  if (on && typeof audit === 'string' && !audit.includes('argparse_clusters')) out.push('AUDIT.md does not say why runtime.argparse_clusters is set (the Python versions whose argparse reads `-m=b` as `-m -b`)');
  return out;
}
// Every spelling pandoc 3.14 takes for its writer (sha256-verified release probe): -t, -w,
// --to, and --write's unique GetOpt prefixes; --t, --w and --wr are ambiguous (rc=6).
const PANDOC_WRITER_FLAGS = ['-t', '-w', '--to', '--wri', '--writ', '--write'];
// -D and the unique GetOpt prefixes of --print-default-template (--print-default-t on;
// shorter ones are ambiguous with --print-default-data-file, rc=6).
const PANDOC_PRINT_TEMPLATE_FLAGS = ['-D', ...Array.from({ length: 'template'.length }, (_, i) => `--print-default-${'template'.slice(0, i + 1)}`)];
const DEEL_NEVER = /^(payments|global-payroll|on-demand-payroll|off-cycle-payments|invoice|invoice-adjustments|withdrawals|treasury-vendorbill|adjustments|payslips|accounting|webhooks|tokens|public-token|immigration|i-9|ic-payment-items|pay-and-bill|payment-statements)(:|$)|^(contracts|timesheets|time-tracking|milestones):write$/;

// Kubernetes (dev.pill.kubectl): its AUDIT.md, Levels. Read-only lists
// `get` and `describe` by kind, word for word, so a Secret is never named
// there: not as `secret`, `secrets`, `Secret` or `secret.v1.`, and never
// through a comma list (`pods,secrets`), a `TYPE/NAME` word, `all` (which
// takes in custom resources of that category) or `--raw`. `diff` (which
// prints a Secret's last-applied annotation as context, and echoes a file
// or URL body in its decode error) and `config view` (which prints OIDC
// and exec credentials) stay above it, with shells, tunnels and changes.
const KUBECTL_READ_ONLY_NEVER = ['exec', 'port-forward', 'proxy', 'attach', 'cp', 'debug', 'run', 'apply', 'create', 'patch', 'replace', 'delete', 'edit', 'scale', 'rollout', 'label', 'annotate', 'set', 'drain', 'cordon', 'uncordon', 'taint', 'certificate', 'plugin', 'kustomize', 'cluster-info', 'diff'];
const KUBECTL_ADMIN_ONLY = ['exec', 'port-forward', 'proxy', 'attach', 'cp', 'debug', 'run'];
// Every spelling kubectl reads as a flag: it folds each `_` in a flag's name
// into `-`, so `--client_key` is `--client-key` and `--insecure-skip-tls-verify`
// has eight spellings. Each must be blocked by name.
const kubectlSpellings = (flag) => {
  if (!flag.startsWith('--')) return [flag];
  let out = [''];
  flag.slice(2).split('-').forEach((part, i) => { out = i === 0 ? [part] : out.flatMap((s) => [`${s}-${part}`, `${s}_${part}`]); });
  return out.map((s) => `--${s}`);
};
// Connection (a proxy among them), credential, TLS, profiling and cache flags:
// refused at every level.
const KUBECTL_FLAGS = ['--kubeconfig', '--kuberc', '--server', '-s', '--token', '--username', '--password', '--certificate-authority', '--client-certificate', '--client-key', '--insecure-skip-tls-verify', '--tls-server-name', '--insecure-skip-tls-verify-backend', '--profile', '--profile-output', '--cache-dir', '--proxy-url'].flatMap(kubectlSpellings);
const KUBECTL_IMPERSONATION = ['--as', '--as-group', '--as-uid', '--as-user-extra'].flatMap(kubectlSpellings);
const KUBECTL_READ_ONLY_FLAGS = [[['get'], '-f'], [['get'], '--filename'], [['get'], '-k'], [['get'], '--kustomize'], [['describe'], '-f'], [['describe'], '--filename'], [['describe'], '-k'], [['describe'], '--kustomize'], [[], '-v'], [[], '--v'], [[], '--vmodule']];
const KUBECTL_TEMPLATE_FILES = ['go-template-file', 'jsonpath-file', 'templatefile', 'custom-columns-file'];

// The per-tool rules the catalog was approved with (wiki
// architecture/integrations, waves/active #10077, #10303). Each runs only
// when that integration is in the tree.
// Splunk MCP Server's reads (splunk/AUDIT.md): discovery, alert visibility,
// the AI Assistant's SPL help and Observability reads.
const SPLUNK_READ_ONLY_TOOLS = [
  'splunk_get_info', 'splunk_get_indexes', 'splunk_get_index_info', 'splunk_get_metadata', 'splunk_get_sourcetypes', 'splunk_get_user_info', 'splunk_get_user_list',
  'splunk_get_kv_store_collections', 'splunk_get_knowledge_objects', 'splunk_get_query_results', 'splunk_list_alerts', 'splunk_get_alert_details', 'splunk_list_fired_alerts',
  'splunk_get_fired_alert_details', 'splunk_get_fired_alert_results', 'splunk_get_alert_action_status', 'splunk_get_alert_throttle', 'splunk_list_active_throttles', 'splunk_find_silent_alerts',
  'saia_generate_spl', 'saia_explain_spl', 'saia_optimize_spl', 'saia_ask_splunk_question', 'saia_find_data_source',
  'o11y_get_apm_environments', 'o11y_get_apm_services', 'o11y_get_apm_service_errors_and_requests', 'o11y_get_apm_service_latency', 'o11y_get_apm_service_dependencies',
  'o11y_get_apm_trace_tool', 'o11y_get_apm_exemplar_traces', 'o11y_get_apm_profiling_data', 'o11y_search_alerts_or_incidents',
];

// Azure's flags whose value is part of a host's name, held to a plain name:
// [subcommand, flag, the shortest spelling az takes, what is refused in it
// where that is not AZURE_NOT_IN_A_NAME].
const AZURE_NOT_IN_A_NAME = ['/', '?', '#', '%', '\\', '@', ':'];
const AZURE_HOST_NAMES = [
  [['keyvault'], '--vault-name', '--va'],
  [['keyvault'], '--hsm-name', '--hs'],
  [['synapse'], '--workspace-name', '--w'],
  [['dls'], '--account', '--a'],
  [['dls'], '-n', null],
  // A name or a resource ID, so `/` stays.
  [['vm', 'secret'], '--keyvault', '--k', ['?', '#', '%', '\\', '..', '@', ':']],
];
const AZURE_STORAGE_HOSTS = ['*.core.windows.net', '*.storage.azure.net'];
// Azure's flags whose value is a whole address az sends the member's token,
// or a request signed with the account's key, to:
// [subcommand, flag, the shortest spelling az takes, its hosts].
const AZURE_HOST_FLAGS = [
  ...['secret', 'key', 'certificate', 'role', 'backup', 'restore', 'security-domain', 'ekm-connection', 'setting'].map((group) => [['keyvault', group], '--id', '--i', ['*.vault.azure.net', '*.managedhsm.azure.net']]),
  [['storage'], '--blob-endpoint', '--b', AZURE_STORAGE_HOSTS],
  [['storage'], '--queue-endpoint', '--queu', AZURE_STORAGE_HOSTS],
  [['storage'], '--table-endpoint', '--t', AZURE_STORAGE_HOSTS],
  [['storage'], '--blob-url', '--blob-u', AZURE_STORAGE_HOSTS],
  ...['account', 'directory', 'file', 'share'].map((group) => [['storage', group], '--file-endpoint', '--f', AZURE_STORAGE_HOSTS]),
  [['storage', 'file'], '--file-url', '--file-u', AZURE_STORAGE_HOSTS],
  ...['logging', 'metrics', 'cors'].map((group) => [['storage', group], '--service-endpoint', '--service-', AZURE_STORAGE_HOSTS]),
  ...['database', 'collection'].map((group) => [['cosmosdb', group], '--url-connection', '--u', ['*.documents.azure.com']]),
  [['storage', 'account', 'encryption-scope', 'list'], '--marker', '--mar', ['management.azure.com']],
  [['batch'], '--account-endpoint', '--account-e', ['*.batch.azure.com']],
  [['appconfig'], '--endpoint', '--e', ['*.azconfig.io']],
  [['appconfig'], '--src-endpoint', '--src-e', ['*.azconfig.io']],
  [['appconfig'], '--dest-endpoint', '--dest-e', ['*.azconfig.io']],
];
// The Read-only commands that write a value into the address as typed, and
// which (azure-cli 2.94.1, run with every request caught).
const AZURE_TYPED_VALUES = [
  [['ad', 'user', 'show'], ['--id']],
  ...['assignment', 'definition'].map((kind) => [['role', kind, 'list'], ['--scope', '-g', '--resource-group']]),
  [['tag', 'list'], ['--resource-id']],
  [['lock', 'list'], ['--parent', '--resource-type', '--resource', '--resource-name']],
  ...['list', 'list-definitions'].map((verb) => [['monitor', 'metrics', verb], ['--resource', '--resource-type', '--resource-parent', '--resource-namespace', '-g', '--resource-group']]),
  ...['list', 'summarize'].map((verb) => [['policy', 'state', verb], ['--resource', '--resource-type', '--parent', '--namespace']]),
  [['webapp', 'log', 'deployment', 'list'], ['-n', '--name', '-g', '--resource-group']],
  [['webapp', 'log', 'deployment', 'show'], ['-n', '--name', '-g', '--resource-group', '--deployment-id']],
  ...['show', 'show-tags', 'show-manifests'].map((verb) => [['acr', 'repository', verb], verb === 'show' ? ['--repository', '--image', '-t'] : ['--repository']]),
  [['appservice', 'plan', 'show'], ['-n', '--name', '-g', '--resource-group', '--ids']],
  [['containerapp', 'logs', 'show'], ['-n', '--name', '-g', '--resource-group', '--revision', '--replica', '--container']],
  // Left to Standard: no rule holds these, so listing one fails.
  [['ad', 'group', 'member', 'check'], ['--member-id']],
  [['policy', 'assignment', 'show'], ['--scope', '-g', '--resource-group']],
  [['lock', 'show'], ['--parent', '--resource-type', '--resource', '--resource-name']],
];
// What each of those flags must refuse. az joins every --ids word from a lone
// `[` to its `]` into one JSON text, so a word no rule reads could hold an ID.
const azureTypedRefused = (flag) => ['?', '%', '\\', '..', ...(flag === '--ids' ? ['['] : [])];

// Telegram's data centres, as https://core.telegram.org/resources/cidr.txt lists them.
const TELEGRAM_CIDRS = [
  '91.108.56.0/22', '91.108.4.0/22', '91.108.8.0/22', '91.108.16.0/22', '91.108.12.0/22', '149.154.160.0/20', '91.105.192.0/23', '91.108.20.0/22', '185.76.151.0/24',
  '2001:b28:f23d::/48', '2001:b28:f23f::/48', '2001:67c:4e8::/48', '2001:b28:f23c::/48', '2a0a:f280::/32',
];
// What Read-only may run on the scanners and `gh`, each read off the
// pinned program: `flags` are held there ([subcommand, flag], beside
// what every level blocks), `reads` is the exact list, since a new entry may
// write, spend or print a credential, and a group alone ("repo") reaches
// its writes. Change a list here and in the manifest together.
const heldOn = (sub, flags) => flags.map((flag) => [sub, flag]);
const commands = (list) => list.split(', ').map((words) => words.split(' '));
const READ_ONLY_HELD = {
  // The method is GET until a flag names another, or a field or body.
  'dev.pill.github': {
    flags: heldOn(['api'], ['-X', '--method', '-f', '--raw-field', '-F', '--field', '--input', '-H', '--header']),
    reads: commands('auth status, status, pr list, pr view, pr diff, pr checks, pr status, issue list, issue view, issue status, repo list, repo view, repo gitignore list, repo gitignore view, repo license list, repo license view, repo deploy-key list, repo autolink list, repo autolink view, run list, run view, run watch, workflow list, workflow view, release list, release view, search code, search commits, search issues, search prs, search repos, gist list, gist view, label list, project list, project view, project field-list, project item-list, ruleset list, ruleset view, ruleset check, cache list, variable list, variable get, secret list, ssh-key list, gpg-key list, org list, codespace list, codespace view, cs list, cs view, attestation verify, attestation trusted-root, alias list, config list, extension list, extension search, extensions list, extensions search, ext list, ext search, api'),
  },
  // Not `kubernetes`: it deploys a collector job into the cluster it scans.
  // Rego a call names sends any request (`http.send`), and a checks bundle or
  // database it names stays cached for later runs; old names are taken too.
  'dev.pill.trivy': {
    flags: heldOn([], ['-o', '--output', '-c', '--config', '--generate-default-config', '--cache-dir', '--cache-backend', '--server', '--module-dir', '--enable-modules', '--ignore-policy', '--config-check', '--config-policy', '--policy', '--checks-bundle-repository', '--policy-bundle-repository', '--db-repository', '--java-db-repository']),
    reads: commands('fs, filesystem, rootfs, config, image, repo, repository, sbom, convert, version'),
  },
  // `--baseline-commit` adds a git worktree, which runs the repository's hooks.
  'dev.pill.opengrep': {
    flags: heldOn([], ['-a', '--autofix', '-o', '--output', '--json-output', '--sarif-output', '--text-output', '--vim-output', '--emacs-output', '--junit-xml-output', '--gitlab-sast-output', '--gitlab-secrets-output', '--baseline-commit']),
    reads: commands('scan, test, show'),
  },
  // No subcommands: the first input stands in for one, the path follows it.
  'dev.pill.zizmor': { flags: heldOn([], ['--fix']), reads: commands('.') },
};
function readOnlyHeld(m, err, name) {
  const { flags, reads } = READ_ONLY_HELD[m.id];
  const listed = m.runtime?.tier_subcommands?.read_only ?? [];
  if (!listed.length) err(`${name} lists what Read-only may run (runtime.tier_subcommands.read_only): without it a Read-only thread runs nothing on a Standard profile`);
  for (const words of listed) if (!has(reads, words)) err(`${name}'s Read-only may not run ${JSON.stringify(words)}: it is not among the audited reads (READ_ONLY_HELD)`);
  for (const words of reads) if (!has(listed, words)) err(`${name}'s Read-only runs ${JSON.stringify(words)}: runtime.tier_subcommands.read_only lists it`);
  for (const [sub, flag] of flags) {
    if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && (!f.subcommand || deepEqual(f.subcommand, sub)))) err(`${name}'s Read-only refuses ${[...sub, flag].join(' ')}: runtime.blocked_flags holds it at read_only`);
  }
}
const POLICIES = {
  'dev.pill.kubectl': (m, err) => {
    const levels = m.runtime?.tier_subcommands ?? {};
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard', 'admin'])) err('Kubernetes offers read_only, standard and admin');
    for (const level of ['read_only', 'standard', 'admin']) if (!(levels[level] ?? []).length) err(`Kubernetes lists what ${level} may run: an unlisted level would run any kubectl plugin on PATH`);
    for (const words of levels.read_only ?? []) {
      if (words.some((w) => /secret/i.test(w))) err(`Kubernetes Read-only never reads Secrets: ${JSON.stringify(words)}`);
      if (KUBECTL_READ_ONLY_NEVER.includes(words[0])) err(`Kubernetes Read-only never runs ${JSON.stringify(words)}`);
      if (['get', 'describe'].includes(words[0]) && (words.length !== 2 || /[,/.]/.test(words[1]) || words[1] === 'all')) err(`Kubernetes Read-only names one built-in kind after ${words[0]}, as a plain word, never all: ${JSON.stringify(words)}`);
      if (words[0] === 'config' && words[1] !== 'get-contexts' && words[1] !== 'current-context') err(`Kubernetes Read-only only names its contexts: ${JSON.stringify(words)}`);
      if (words[0] === 'auth' && !['can-i', 'whoami'].includes(words[1])) err(`Kubernetes Read-only only asks what it may do: ${JSON.stringify(words)}`);
    }
    for (const words of levels.standard ?? []) {
      if (KUBECTL_ADMIN_ONLY.includes(words[0])) err(`Kubernetes keeps ${words[0]} for Admin`);
      if (words[0] === 'config' && (words.length === 1 || words[1] === 'view')) err('Kubernetes keeps config view for Admin: it prints OIDC and exec credentials');
    }
    const flags = m.runtime?.blocked_flags ?? [];
    const blocked = (flag, sub = [], tier) => flags.some((f) => f.flag === flag && deepEqual(f.subcommand ?? [], sub) && (tier ? !f.tier || f.tier === tier || (tier === 'read_only' && f.tier === 'standard') : !f.tier));
    for (const flag of KUBECTL_FLAGS) if (!blocked(flag)) err(`Kubernetes refuses ${flag} at every level: the machine's kubeconfig picks the cluster, its credentials and its TLS checks, and nothing writes profiles or caches`);
    for (const flag of KUBECTL_IMPERSONATION) if (!blocked(flag, [], 'standard')) err(`Kubernetes refuses ${flag} below Admin`);
    for (const [sub, flag] of KUBECTL_READ_ONLY_FLAGS) if (!blocked(flag, sub, 'read_only')) err(`Kubernetes refuses ${sub.join(' ')} ${flag} at Read-only`);
    if (!blocked('--raw', ['get'], 'standard')) err('Kubernetes refuses get --raw below Admin: it prints raw API answers');
    for (const flag of ['--address', '--www', '-w', ...kubectlSpellings('--accept-hosts'), ...kubectlSpellings('--disable-filter')]) if (!blocked(flag, ['proxy'])) err(`Kubernetes keeps proxy on loopback and filtered: proxy ${flag}`);
    if (!blocked('--address', ['port-forward'])) err('Kubernetes keeps port-forward on loopback: port-forward --address');
    for (const prefix of KUBECTL_TEMPLATE_FILES) if (!(m.runtime?.blocked_arg_prefixes ?? []).includes(prefix)) err(`Kubernetes refuses -o ${prefix}=: it reads a file on the machine into the output`);
    if (m.runtime?.env_overrides?.KUBECTL_KUBERC !== 'false') err('Kubernetes turns kuberc preferences and aliases off: KUBECTL_KUBERC=false');
    for (const level of ['read_only', 'standard', 'admin']) {
      for (const words of levels[level] ?? []) {
        if (words[0] === 'create' && words.length === 1) err(`Kubernetes ${level} never lists a bare create: an unknown create word runs a kubectl-create-* program from PATH (KUBECTL_ENABLE_CMD_SHADOW=false does not stop it in 1.38)`);
        if (words[0] === 'create' && words[1] === 'token' && level !== 'admin') err('Kubernetes keeps create token (a service-account token) for Admin');
      }
    }
    if (m.runtime?.env_overrides?.KUBECTL_ENABLE_CMD_SHADOW !== 'false') err('Kubernetes never lets a kubectl-create-* program on PATH stand in for create: KUBECTL_ENABLE_CMD_SHADOW=false');
  },
  'dev.pill.stripe': (m, err) => hostedReadOnly(m, err, 'Stripe', 'https://mcp.stripe.com', 'tool_annotations', ['mcp'], []),
  'dev.pill.shopify': (m, err) => {
    // @shopify/cli keeps `autoUpgradeEnabled` (default on) in conf/env-paths:
    // XDG on Linux, ~/Library/Preferences on macOS, which no seed reaches.
    if (m.install?.no_auto_update !== true) err('Shopify never updates itself: install.no_auto_update true');
    if (!deepEqual(m.runtime?.os_support, ['linux'])) err('Shopify runs on Linux nodes only: on macOS its auto-upgrade switch lives in ~/Library/Preferences, out of the profile\'s reach (os_support ["linux"])');
    const seed = (m.profiles?.seed_files ?? []).find((s) => s.path === 'config/shopify-cli-kit-nodejs/config.json');
    let off = false;
    try { off = JSON.parse(seed?.content ?? 'null')?.autoUpgradeEnabled === false; } catch { off = false; }
    if (!seed || !off || seed.overwrite !== true || (seed.mode ?? 'static') !== 'static') err('Shopify seeds config/shopify-cli-kit-nodejs/config.json with {"autoUpgradeEnabled":false}, static, overwrite true, before every run');
    if ((m.profiles?.seed_files ?? []).some((s) => String(s.path).includes('shopify-cli-store'))) err('Shopify never seeds shopify-cli-store-nodejs: it holds the store sign-ins');
    if (m.profiles?.isolation !== 'xdg_env') err('Shopify keeps each profile in its own XDG folders (isolation xdg_env)');
    if (m.runtime?.env_overrides?.SHOPIFY_CLI_NO_ANALYTICS !== '1') err('Shopify turns its analytics off: SHOPIFY_CLI_NO_ANALYTICS=1');
    if ('CI' in (m.runtime?.env_overrides ?? {})) err('Shopify never sets CI: it refuses interactive sign-in');
    for (const words of SHOPIFY_BLOCKED) if (!has(m.runtime?.blocked_subcommands, words)) err(`Shopify must block ${JSON.stringify(words)}`);
    for (const flag of SHOPIFY_FLAGS) {
      if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !(f.subcommand ?? []).length && !f.tier)) err(`Shopify must block the flag ${flag} on every call`);
    }
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only'])) err('Shopify is read-only, enforced by its sign-in scopes: capability_tiers ["read_only"]');
    if (!deepEqual(m.runtime?.tier_subcommands?.read_only, [['store', 'info'], ['store', 'execute']])) err('Shopify\'s Read-only level runs only ["store","info"] and ["store","execute"]');
    const scopes = m.auth?.login_args?.[m.auth.login_args.indexOf('--scopes') + 1] ?? '';
    if (!scopes || !scopes.split(',').every((s) => s.startsWith('read_'))) err('Shopify signs in with read_* scopes only');
    for (const host of m.permissions?.network ?? []) if (/shopifysvc\.com$/i.test(host)) err(`Shopify reaches no telemetry host: ${host}`);
    for (const t of m.triggers ?? []) for (const why of shopifyTriggerProblems(t)) err(`Shopify trigger ${t.id} ${why}`);
  },
  'dev.pill.quickbooks': (m, err) => {
    // Intuit has one accounting scope, which reads and writes, so the levels
    // are Pill's own: each names every command it may run, two words long (or
    // a leaf), and no longer one admits a void or a delete.
    if (m.runtime?.command !== 'pill-quickbooks' || m.install?.strategy !== 'system_binary') err("QuickBooks runs Pill's own pill-quickbooks, shipped beside pill-node");
    const oauth = m.auth?.oauth ?? {};
    if (m.auth?.flow !== 'oauth_pkce' || !oauth.broker_url || oauth.use_pkce !== false || (m.auth?.secrets ?? []).length || (m.auth?.fields ?? []).some((f) => f.name !== 'environment')) err("QuickBooks signs in through Pill's broker and asks for no developer keys (Intuit's Developer Terms)");
    if (!deepEqual(oauth.scopes, ['com.intuit.quickbooks.accounting'])) err('QuickBooks asks for the accounting scope alone, never payments');
    if (!deepEqual(oauth.return_params?.realmId, { env: 'QBO_REALM_ID', pattern: '[0-9]{1,32}' })) err('QuickBooks holds realmId to 1 to 32 digits and refuses a sign-in without it');
    if (m.auth?.fields?.[0]?.default !== 'production') err('QuickBooks opens live books unless a sandbox is picked');
    const levels = m.runtime?.tier_subcommands ?? {};
    const [readOnly, standard, admin] = ['read_only', 'standard', 'admin'].map((level) => (levels[level] ?? []).map((w) => w.join(' ')));
    if (!readOnly.length || !standard.length || !admin.length) err('QuickBooks names what every level runs, Admin too (runtime.tier_subcommands)');
    const LEAVES = ['check', 'query', 'reports'];
    for (const words of admin) if (words.split(' ').length !== 2 && !LEAVES.includes(words)) err(`QuickBooks lists two-word commands or a leaf: ${JSON.stringify(words)} would admit all under it`);
    for (const words of readOnly) if (!LEAVES.includes(words) && !/ (list|get|info|preferences)$/.test(words)) err(`QuickBooks Read-only may not run ${JSON.stringify(words)}: it writes`);
    for (const words of standard) if (/ (void|delete)$/.test(words)) err(`QuickBooks Standard may not run ${JSON.stringify(words)}: that is Admin's`);
    if (readOnly.some((w) => !standard.includes(w)) || standard.some((w) => !admin.includes(w))) err('each QuickBooks level runs all the one below it does');
    // Intuit pushes changes by webhook alone, which Pill never takes: each trigger reads, outbound, and tells what changed.
    for (const t of m.triggers ?? []) {
      const words = (t.command_args ?? []).slice(0, 2).join(' ');
      if (t.kind !== 'poll' || !t.diff_fields?.length || !readOnly.includes(words)) err(`QuickBooks trigger ${t.id} is an outbound poll of a Read-only command that tells what changed (diff_fields), never a webhook: it runs ${JSON.stringify(words)}`);
    }
  },
  'dev.pill.figma-code-connect': (m, err) => {
    // `migrate`, and `unpublish` without `--node`, run the project's own
    // parser (figma.config.json `parserCommand` through a shell, its gradlew,
    // or `swift run`) with FIGMA_ACCESS_TOKEN in its environment
    // (itm_01M9YD7SCBP19VYQC0SFS64076). runtime.args start with `connect`,
    // so each block is written under it.
    if (m.runtime?.args?.[0] !== 'connect') err('Figma Code Connect pins `connect` as its first runtime.args word');
    for (const words of FIGMA_BLOCKED) if (!has(m.runtime?.blocked_subcommands, words)) err(`Figma Code Connect must block ${JSON.stringify(words)}: it runs the project's parser with the token`);
  },
  'dev.pill.stripe-link': (m, err) => {
    // Inbound listeners, agent-config writers, self-approval and a second auth file stay out.
    for (const words of [['serve'], ['mcp'], ['skills'], ['skill'], ['identity'], ['demo'], ['onboard'], ['test-helpers'], ['payment-methods', 'add'], ['spend-request', 'simulate'], ['auth', 'login'], ['auth', 'logout'], ['auth', 'upgrade']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Stripe Link must block ${JSON.stringify(words)}`);
    const flags = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    // incur's output slicing and envelope (`--token-offset`, `--token-limit`,
    // `--full-output`) would split a card number across calls or escape it
    // past the redaction: blocked with the rest (Review 1 P2-1).
    for (const flag of ['--auth', '--verbose', '--mcp', '--update', '--incur-update-check', '--incur-binary-apply', '--approve', '--use-approval-policy', '--useApprovalPolicy', '--approval-detail', '--approvalDetail', '--completion-callback-url', '--completionCallbackUrl', '--nonce', '--token-offset', '--token-limit', '--full-output']) if (!flags.has(flag)) err(`Stripe Link must block ${flag} everywhere`);
    // Each account's session is a file of its profile's own, said as one.
    if (m.profiles?.file_envs?.LINK_AUTH_FILE !== 'link-cli/session.json') err('Stripe Link keeps each account in its profile: profiles.file_envs.LINK_AUTH_FILE "link-cli/session.json"');
    if (m.profiles?.extra_dir_envs?.LINK_AUTH_FILE != null) err('Stripe Link\'s LINK_AUTH_FILE names a file: profiles.file_envs, never extra_dir_envs');
    if (m.install?.strategy !== 'github_release') err('Stripe Link installs the standalone release binary, never the npm package (its postinstall runs `npx skills add -g`)');
    // A read-only prefix that reaches `spend-request retrieve` (it, or bare
    // `spend-request`) is allowed only while `--include` (its card) is
    // blocked there at read-only: by an entry of every level, or of
    // read_only or standard, on retrieve or a prefix of it.
    const retrieve = ['spend-request', 'retrieve'];
    const reaches = (p) => p.length > 0 && p.length <= retrieve.length && p.every((w, i) => w === retrieve[i]);
    const includeHeld = (m.runtime?.blocked_flags ?? []).some((f) => f.flag === '--include' && (!f.subcommand || reaches(f.subcommand)) && (!f.tier || f.tier === 'read_only' || f.tier === 'standard'));
    if ((m.runtime?.tier_subcommands?.read_only ?? []).some(reaches) && !includeHeld) err('Stripe Link: spend-request retrieve can --include card, so read_only runs it only with --include blocked at read_only');
    // An event is kept and handed to an agent. Even without --include, retrieve prints a payment token Link gives with the
    // request, and its approval page: a trigger names the plain fields it prints, and no other. Once: incur goes by the last.
    const PLAIN = ['id', 'status', 'merchant_name', 'amount', 'currency', 'expires_at', 'created_at', 'updated_at'];
    for (const t of m.triggers ?? []) {
      const args = t.command_args ?? [];
      if (!deepEqual(args.slice(0, 2), retrieve)) err(`Stripe Link trigger ${t.id} runs spend-request retrieve alone: ${JSON.stringify(args.slice(0, 2).join(' '))} is not that`);
      const filters = args.filter((a) => /^--filter-?output\b/i.test(a));
      const fields = args[args.indexOf('--filter-output') + 1]?.split(',') ?? [];
      if (!deepEqual(filters, ['--filter-output']) || !fields.every((f) => PLAIN.includes(f)) || args.some((a) => /^--include\b/i.test(a))) err(`Stripe Link trigger ${t.id} prints only plain fields (--filter-output once, of ${PLAIN.join(', ')}), never a card, a payment token or an approval page`);
      // A request settles: a routine would go on reading it every few seconds, around the clock.
      if (t.subscription_only !== true) err(`Stripe Link trigger ${t.id} is not subscription_only: a routine would go on polling a settled request`);
    }
    // Card numbers and codes are scrubbed from every run's output.
    if (!(m.runtime?.output_redaction?.presets ?? []).includes('payment_card')) err('Stripe Link scrubs card numbers and codes from every run: runtime.output_redaction.presets ["payment_card"]');
    for (const p of m.auth?.providers ?? []) {
      // `auth status` exits 0 signed out: only its JSON proves a sign-in.
      // `auth status --format json` prints a list of one status: its first item's field.
      if (!deepEqual(p.test_json_match, { '0.authenticated': true })) err(`Stripe Link's ${p.id} way in proves a sign-in by auth status saying it: test_json_match {"0.authenticated": true}`);
      if (!deepEqual((p.logout_args ?? []).slice(0, 2), ['auth', 'logout'])) err(`Stripe Link's ${p.id} way in signs a profile out with the owner's own auth logout: logout_args`);
    }
  },
  'dev.pill.uber': (m, err) => {
    if (!has(m.runtime?.blocked_subcommands, ['status'])) err('Uber must block bare `status` (it probes Eats and opens a headed browser): ["status"]');
    // `rides status` prints the ride as it is now, with no list and no cursor: only a change of it is an event.
    for (const t of m.triggers ?? []) if (!t.diff_fields?.length) err(`Uber trigger ${t.id} has no diff_fields: it would emit every poll`);
    // Uber's private API: polled around the clock, it risks the member's account (uber/AUDIT.md).
    for (const t of m.triggers ?? []) if (t.subscription_only !== true) err(`Uber trigger ${t.id} is not subscription_only: a routine would poll Uber around the clock`);
  },
  'dev.pill.datadog': (m, err) => hostedReadOnly(m, err, 'Datadog', 'https://{site.mcp}/v1/mcp', 'tool_annotations', ['mcp_all'], []),
  // PostHog's server gives one tool, `exec`, for reads and changes alike, unless a client sends the split header: then
  // `exec-read` (readOnlyHint true, refuses changes) and `exec-write` (posthog/AUDIT.md, Levels). Read-only stands on
  // that header and those marks together, so neither goes without the other. With no scopes named the hub asks for every
  // one the server advertises, `write` in each product area, which is what Standard needs.
  'dev.pill.posthog': (m, err) => {
    hostedReadOnly(m, err, 'PostHog', 'https://mcp.posthog.com/mcp', 'tool_annotations', null, []);
    if (!deepEqual(m.runtime?.remote_mcp_headers, { 'x-posthog-split-writes': 'true' })) err('PostHog splits reads from changes only for a client that asks: runtime.remote_mcp_headers {"x-posthog-split-writes": "true"} alone, or Read-only would offer no tools');
    if (m.auth?.remote_mcp_oauth?.scopes !== undefined) err('PostHog names no scopes: the hub asks for those its server advertises');
  },
  'dev.pill.neon': (m, err) => hostedReadOnly(m, err, 'Neon', 'https://mcp.neon.tech/mcp', 'both', ['read'], ['write']),
  'dev.pill.todoist': (m, err) => hostedReadOnly(m, err, 'Todoist', 'https://ai.todoist.net/mcp', 'both', ['data:read'], ['data:read_write']),
  'dev.pill.github': (m, err) => {
    for (const words of [['alias', 'set'], ['extension', 'install'], ['extension', 'exec']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`GitHub must block ${JSON.stringify(words)}`);
    readOnlyHeld(m, err, 'GitHub');
  },
  'dev.pill.trivy': (m, err) => readOnlyHeld(m, err, 'Trivy'),
  'dev.pill.opengrep': (m, err) => readOnlyHeld(m, err, 'Opengrep'),
  'dev.pill.zizmor': (m, err) => readOnlyHeld(m, err, 'zizmor'),
  'dev.pill.tailscale': (m, err) => {
    if (m.runtime?.execution_locality !== 'local_host_only') err('Tailscale stays on its node: execution_locality local_host_only');
    if (m.runtime?.proxy_allowed !== false) err('Tailscale is never proxied: proxy_allowed false');
    for (const w of ['switch', 'up', 'set', 'login', 'logout', 'lock', 'funnel', 'serve']) if (!has(m.runtime?.blocked_subcommands, [w])) err(`Tailscale is read-only: ["${w}"] must be blocked`);
  },
  'dev.pill.docker': (m, err) => {
    if (m.runtime?.execution_locality !== 'local_host_only') err('Docker stays on its node: execution_locality local_host_only');
  },
  'dev.pill.bitwarden': (m, err) => {
    if (m.install?.strategy !== 'github_release') err('Bitwarden installs from GitHub Releases only (never npm, CVE-2026-42994)');
    for (const url of Object.values(m.install?.download_urls ?? {})) {
      if (!/\/bw-oss-[^/]+$/.test(url)) err(`Bitwarden downloads only bw-oss-* builds (never the proprietary bw-bit-*): ${url}`);
    }
    if (!has(m.runtime?.blocked_subcommands, ['config', 'server'])) err('Bitwarden must block ["config", "server"]');
  },
  'dev.pill.openbao': (m, err) => {
    // Given no token, `bao` uses the one in `~/.vault-token`, or what the
    // token helper named in `~/.bao` prints: in the person's own HOME, their
    // sign-in, with no approval asked.
    if (m.profiles?.isolate_home !== true) err("OpenBao falls back to the person's own ~/.vault-token: profiles.isolate_home true, so no run finds it on macOS either");
    if (!has(m.runtime?.blocked_subcommands, ['login'])) err('OpenBao must block ["login"] (it keeps a token in ~/.vault-token, which every later run would use)');
    // A response-wrapping token is its own sign-in: `bao unwrap <token>`
    // reads the secret it holds with no `BAO_TOKEN` lent.
    if (!has(m.runtime?.blocked_subcommands, ['unwrap'])) err('OpenBao must block ["unwrap"] (a wrapping token reads its secret past the one-secret approval)');
    // `-header=x-vault-token=...` and `-header=Authorization=Bearer ...`
    // sign a call in with a token no approval lent.
    for (const flag of ['-header', '--header']) if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !(f.subcommand ?? []).length && !f.tier)) err(`OpenBao must block ${flag} on every call, at every level: it sends a token past the one-secret approval`);
  },
  // Heroku, Netlify and Railway keep a browser sign-in in a file under HOME
  // (`~/.netrc`, macOS's `~/Library/Preferences/netlify`, `~/.railway`), and
  // the first two in the login keychain unless told not to: each profile
  // needs a HOME of its own, and the keychain off, or one profile's sign-in
  // is every profile's and the person's own.
  'dev.pill.heroku': (m, err) => {
    if (m.install?.strategy !== 'npm') err('Heroku installs through npm only');
    if (m.runtime?.env_overrides?.HEROKU_NETRC_WRITE !== 'true') err('Heroku keeps its sign-in out of the keychain: runtime.env_overrides.HEROKU_NETRC_WRITE "true"');
    ownHome(m, err, 'Heroku', '~/.netrc', [['login'], ['logout']]);
    // `heroku auth:logout` clears the account's entry in the native store
    // whatever HEROKU_NETRC_WRITE says: the person's own on macOS.
    for (const w of m.auth?.providers ?? [m.auth ?? {}]) if ((w.logout_args ?? []).length) err(`Heroku never signs a profile out with heroku auth:logout, which clears the person's own keychain entry: ${w.id ?? 'auth'} takes no logout_args`);
  },
  'dev.pill.netlify': (m, err) => {
    if (m.runtime?.env_overrides?.NETLIFY_USE_LEGACY_AUTH_STORAGE !== '1') err('Netlify keeps its sign-in out of the keychain: runtime.env_overrides.NETLIFY_USE_LEGACY_AUTH_STORAGE "1"');
    ownHome(m, err, 'Netlify', '~/Library/Preferences/netlify', [['login'], ['logout'], ['switch']]);
  },
  'dev.pill.railway': (m, err) => ownHome(m, err, 'Railway', '~/.railway', [['login'], ['logout']]),
  'dev.pill.flyctl': (m, err) => {
    if (m.profiles?.config_dir_env !== 'FLY_CONFIG_DIR') err('Fly.io keeps its sign-in in the profile: profiles.config_dir_env "FLY_CONFIG_DIR"');
    for (const words of [['auth', 'login'], ['auth', 'logout'], ['auth', 'token']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Fly.io must block ${JSON.stringify(words)} for agents`);
    for (const flag of ['--access-token', '-t']) if (!(m.runtime?.blocked_flags ?? []).some((f) => !f.subcommand && !f.tier && f.flag === flag)) err(`Fly.io must block ${flag} on every call: it would act as another token's account`);
  },
  // `pscale auth login` keeps one login keychain entry per person, synced
  // through iCloud, with no way to turn it off: its device sign-in is the
  // node's own (auth.oauth), and no call brings a token of its own.
  'dev.pill.planetscale': (m, err) => {
    for (const w of m.auth?.providers ?? [m.auth ?? {}]) if ((w.login_args ?? []).length) err(`PlanetScale signs in on the node itself (auth.oauth), never with pscale's own auth login: ${w.id ?? 'auth'}`);
    for (const words of [['auth', 'login'], ['auth', 'logout'], ['login'], ['logout']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`PlanetScale must block ${JSON.stringify(words)} for agents`);
    for (const flag of ['--api-token', '--service-token', '--service-token-id']) if (!(m.runtime?.blocked_flags ?? []).some((f) => !f.subcommand && !f.tier && f.flag === flag)) err(`PlanetScale must block ${flag} on every call`);
  },
  // azure-cli writes some values into the address it calls as typed, and
  // takes any unique start of a long flag. A value that names a host is
  // held at every level, or the member's token goes to whoever is named; the
  // Read-only list leans on the rest (azure/AUDIT.md, "Values that aim a
  // call elsewhere").
  'dev.pill.azure': (m, err) => {
    const values = m.runtime?.blocked_flag_value_substrings ?? [];
    const hosts = m.runtime?.flag_value_hosts ?? [];
    const same = (entry, words, flag) => deepEqual(entry.subcommand, words) && entry.flag === flag;
    for (const [words, flag, from, refused = AZURE_NOT_IN_A_NAME] of AZURE_HOST_NAMES) {
      if (!values.some((e) => same(e, words, flag) && !e.tier && (e.abbrev_from ?? null) === from && refused.every((c) => e.substrings.includes(c)))) err(`Azure must hold ${flag} under ${JSON.stringify(words)} to a plain name at every level, from ${from ?? flag}: it is part of the host az signs in to`);
    }
    for (const [words, flag, from, allowed] of AZURE_HOST_FLAGS) {
      if (!hosts.some((e) => same(e, words, flag) && !e.tier && (e.abbrev_from ?? null) === from && deepEqual(e.hosts, allowed))) err(`Azure must hold ${flag} under ${JSON.stringify(words)} to ${allowed.join(', ')} at every level, from ${from ?? flag}: az sends the member's token, or a request signed with the account's key, there`);
    }
    if (!values.some((e) => deepEqual(e.subcommand, ['acr', 'manifest']) && e.flag === undefined && !e.tier && e.substrings.includes('.azurecr.io'))) err('Azure must refuse a registry given as an address under acr manifest: az checks its name only by -r');
    if (!(m.runtime?.tier_blocked_arg_prefixes ?? []).some((e) => e.prefix === '@' && ['read_only', 'standard'].includes(e.tier))) err('Azure must refuse @<file> words at Read-only: az reads flags and values from the file, past every rule on a word');
    if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === '--next-token' && !f.subcommand)) err('Azure must block --next-token at Read-only: the token holds any address of ARM\'s');
    // Listed at Read-only only while each value az leaves as typed is held.
    const listed = m.runtime?.tier_subcommands?.read_only ?? [];
    const network = m.permissions?.network ?? [];
    if (has(listed, ['containerapp', 'logs', 'show']) && !hostCovered(network, 'eastus.azurecontainerapps.dev')) err('Azure lists containerapp logs show, so it must reach *.azurecontainerapps.dev: az reads the logs from there');
    for (const host of ['app.eastus.azurecontainerapps.io', 'app.azurewebsites.net']) if (hostCovered(network, host)) err(`Azure reaches no host where anyone can have an app: ${host}`);
    for (const [words, flags] of AZURE_TYPED_VALUES) {
      if (!has(listed, words)) continue;
      for (const flag of flags) {
        const held = values.some((e) => e.flag === flag && words.slice(0, e.subcommand?.length ?? 0).join(' ') === (e.subcommand ?? []).join(' ') && azureTypedRefused(flag).every((c) => e.substrings.includes(c)));
        if (!held) err(`Azure lists ${JSON.stringify(words)} at Read-only, so it must hold the value of ${flag} (${azureTypedRefused(flag).join(' ')}): az writes it into the address as typed`);
      }
    }
  },
  // botocore falls back to ~/.aws/credentials, ~/.aws/config, /etc/boto.cfg
  // and ~/.boto when the profile's own keys are incomplete (no
  // AWS_ACCESS_KEY_ID kept), and HOME is the member's on macOS: each is
  // pinned to a folder of the profile's own, which botocore reads as no file
  // at all. AWS_CREDENTIAL_FILE stays unset: a folder there fails every run.
  'dev.pill.aws': (m, err) => {
    const dirs = m.profiles?.extra_dir_envs ?? {};
    if (dirs.AWS_SHARED_CREDENTIALS_FILE !== 'aws/credentials' || dirs.AWS_CONFIG_FILE !== 'aws/config') err('AWS pins its shared files to the profile\'s own folder: profiles.extra_dir_envs.AWS_SHARED_CREDENTIALS_FILE "aws/credentials" and AWS_CONFIG_FILE "aws/config", never the node user\'s ~/.aws');
    if (dirs.BOTO_CONFIG !== 'aws/boto') err('AWS pins boto\'s config to the profile\'s own folder: profiles.extra_dir_envs.BOTO_CONFIG "aws/boto", never /etc/boto.cfg or the node user\'s ~/.boto');
    if ('AWS_CREDENTIAL_FILE' in dirs || 'AWS_CREDENTIAL_FILE' in (m.runtime?.env_overrides ?? {})) err('AWS leaves AWS_CREDENTIAL_FILE unset: botocore reads it only when set, and a folder there fails every run');
    if (!(m.runtime?.blocked_flags ?? []).some((f) => !f.subcommand && f.flag === '--profile')) err('AWS must block --profile on every run (it drops the profile\'s keys for a named profile)');
    // The CLI's own `aws sso login` caches its token under $HOME/.aws, the
    // member's own on macOS: an IAM Identity Center way is the node's own
    // sign-in (auth.aws_sso), and agents never run the CLI's.
    const ways = m.auth?.providers ?? [m.auth ?? {}];
    for (const w of ways) if (w.flow === 'device_code' && !w.aws_sso) err(`AWS signs in to IAM Identity Center on the node itself (auth.aws_sso), never with the CLI's own sso login: ${w.id ?? 'auth'}`);
    // `sso get-role-credentials` and `sso-oidc` would mint credentials for
    // any role the person has, or start sign-ins of their own.
    for (const words of [['sso', 'login'], ['sso', 'logout'], ['sso', 'get-role-credentials'], ['sso-oidc'], ['configure', 'sso'], ['configure', 'sso-session'], ['configure', 'export-credentials']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`AWS must block ${JSON.stringify(words)} for agents`);
  },
  'dev.pill.imessage': (m, err) => {
    if (m.runtime?.execution_locality !== 'macos_node_only' || !deepEqual(m.runtime?.os_support, ['macos'])) err('iMessage runs on a macOS node only');
    if (m.runtime?.per_machine !== true) err('iMessage keeps a machine for each profile: per_machine true (rulings 8 and 43)');
  },
  'dev.pill.better-stack': (m, err) => {
    if (m.tier !== 'official_remote_mcp') err('Better Stack is an Official Remote MCP');
    // Its list tools (incidents, monitors) answer in a Markdown table, no JSON: only the tools that read one record do
    // (AUDIT.md, "Triggers").
    for (const t of m.triggers ?? []) if (!['incident', 'monitor'].includes(t.tool_name) || t.items_path !== 'data.attributes') err(`Better Stack trigger ${t.id} reads one record: tool_name incident or monitor, items_path "data.attributes"`);
  },
  'dev.pill.notion': (m, err) => {
    if (m.tier !== 'official_remote_mcp') err('Notion is an Official Remote MCP');
  },
  'dev.pill.agent-browser': (m, err) => {
    for (const words of [['plugin'], ['plugins'], ['upgrade'], ['stream'], ['dashboard']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Agent Browser must block ${JSON.stringify(words)}`);
    // It starts with none of the member's sign-ins: nothing a caller says
    // copies, lists, opens or attaches to their own Chrome, at any level
    // (AUDIT.md, "The member's own Chrome").
    for (const words of [['connect'], ['profiles'], ['mcp']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Agent Browser must block ${JSON.stringify(words)}: it reaches the member's own Chrome`);
    for (const flag of ['--profile', '--config', '--args', '--executable-path', '--cdp', '--cdp-headers', '--auto-connect']) if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !(f.subcommand ?? []).length && !f.tier)) err(`Agent Browser must block ${flag} on every call: it reaches the member's own Chrome`);
    if (m.display_name !== 'Web Browser' || m.summary !== 'Gives agents their own browser, separate from yours') err('Agent Browser is "Web Browser": "Gives agents their own browser, separate from yours" (beside Your Browser)');
    if (m.instead?.id !== 'dev.pill.your-browser') err('Web Browser points at Your Browser for the member\'s own browser (instead)');
  },
  'dev.pill.your-browser': (m, err) => {
    if (m.display_name !== 'Your Browser' || m.summary !== 'Lets agents use your signed-in browser') err('BrowserSkill is "Your Browser": "Lets agents use your signed-in browser"');
    // Dia is chosen from Your Browser (its own dev.pill.dia underneath), so
    // searching for it, or for any Chromium browser, finds this entry
    // ("Dia" and its tag cover "Dia Browser"; at most 12 aliases).
    for (const alias of ['Dia', 'Microsoft Edge', 'Brave', 'Arc', 'Vivaldi', 'Opera', 'Opera GX', 'Chromium', 'Helium', 'Comet']) if (!(m.aliases ?? []).includes(alias)) err(`Your Browser is found by ${JSON.stringify(alias)} (aliases)`);
    if (m.instead?.id !== 'dev.pill.agent-browser') err('Your Browser points at Web Browser for a browser of agents\' own (instead)');
    if (m.auth?.extension_pair?.pair_optional === true) err('Your Browser pairs before it connects: pair_optional is not true (spec 6.8, open point 35)');
    for (const words of [['daemon', 'pair'], ['daemon', 'revoke'], ['daemon', 'rotate']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Your Browser keeps pairing from agents: ${JSON.stringify(words)} must be blocked (setup runs it)`);
    if (m.runtime?.env_overrides?.BSK_UPDATE_MANIFEST_URL !== '') err('bsk fetches its update manifest from Tencent COS and GitHub every 30 minutes unless BSK_UPDATE_MANIFEST_URL is set empty');
    const readOnly = m.runtime?.tier_subcommands?.read_only ?? [];
    if (!readOnly.length) err('Your Browser\'s Read-only level lists what it may run (runtime.tier_subcommands.read_only, ruling 34)');
    const acts = ['click', 'fill', 'type', 'press', 'evaluate', 'navigate', 'open', 'goto', 'upload', 'download', 'cookies', 'storage', 'close', 'daemon', 'mcp', 'hover', 'drag', 'select', 'focus', 'blur', 'wheel', 'scroll-to', 'reload', 'navigate-back', 'navigate-forward', 'eval', 'js', 'back', 'forward', 'scroll', 'browser', 'record', 'video', 'cooperate', 'step', 'plan', 'recipe', 'dialog', 'operation', 'emulate', 'window', 'request-help', 'debug', 'sync', 'update', 'install-skill'];
    for (const prefix of readOnly) if (acts.includes(prefix[0]) || (prefix[0] === 'tab' && prefix[1] !== 'list')) err(`Read-only may not run ${JSON.stringify(prefix)}: it acts`);
    if (m.profiles?.multi_profile !== true || m.profiles?.config_dir_scope !== 'per_machine') err('Your Browser pairs another browser as another profile, all on one bsk service per machine: multi_profile true, config_dir_scope per_machine');
    if (m.category !== 'web_media_design' || m.subcategory !== 'web') err('Your Browser sits on Web, Media & Design, Web');
    if (m.runtime?.execution_locality !== 'local_host_only' || m.runtime?.proxy_allowed !== false || m.runtime?.per_machine !== true) err('Your Browser is one machine\'s browser: local_host_only, proxy_allowed false, per_machine true');
    if (m.runtime?.env_overrides?.BSK_AUTO_UPDATE !== 'off') err('bsk updates itself unless BSK_AUTO_UPDATE=off');
    for (const words of [['update'], ['install-skill'], ['daemon', 'start'], ['daemon', 'restart'], ['daemon', 'trust-local'], ['browser']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Your Browser must block ${JSON.stringify(words)}`);
    // One bsk service holds every profile's sessions: no call names
    // another's browser or scope, ends them all, or lists their ids
    // (AUDIT.md, "Sessions across profiles").
    for (const [flag, subcommand] of [['--browser'], ['--scope'], ['--all', ['session', 'stop']], ['--all', ['close']], ['--json', ['status']]]) if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !f.tier && deepEqual(f.subcommand ?? null, subcommand ?? null))) err(`Your Browser must block ${flag} on ${subcommand ? subcommand.join(' ') : 'every call'}: it reaches another profile's sessions`);
    for (const words of [['session', 'list'], ['logs'], ['ledger']]) {
      if (!has(m.runtime?.blocked_subcommands, words)) err(`Your Browser must block ${JSON.stringify(words)}: it names every profile's sessions`);
      for (const prefix of readOnly) if (words.every((word, i) => prefix[i] === word)) err(`Read-only may not run ${JSON.stringify(prefix)}: it names every profile's sessions`);
    }
    // One recording for the machine, and `record stop` names no browser or
    // session: both are blocked until upstream tells them apart.
    if (!has(m.runtime?.blocked_subcommands, ['record'])) err('Your Browser must block ["record"]: record stop ends any profile\'s recording and is given its trace');
    if (m.profiles?.session_scope_env !== 'BSK_SCOPE') err('Your Browser keeps each profile\'s sessions under its own name: profiles.session_scope_env BSK_SCOPE');
    const bound = (m.profiles?.arg_bindings ?? []).map((b) => [b.subcommand.join(' '), b.flag, b.field, b.unless_flag ?? null]);
    const binds = [['session start', null], ['open', null], ['recipe run', '--session'], ...['status', 'stop', 'save', 'list', 'discard'].map((sub) => [`video ${sub}`, null])].map(([sub, unless]) => [sub, '--browser', 'browser_id', unless]);
    if (!deepEqual(bound, binds)) err(`Your Browser binds the profile's browser_id to --browser on every command that picks one: ${binds.map(([sub]) => sub).join(', ')}`);
    if (m.auth?.flow !== 'extension_pair') err('Your Browser signs in with extension_pair');
    const stores = Object.fromEntries((m.auth?.extension_pair?.stores ?? []).map((s) => [s.browser, s.url]));
    const CWS = 'https://chromewebstore.google.com/detail/hhcmgoofomhgciiibhipgmgkgnoenaoi';
    if (stores.chrome !== CWS || stores.edge !== 'https://microsoftedge.microsoft.com/addons/detail/browserskill/emacgiaaaiojkkpkddmmdfhmokgmnikg') err('Your Browser installs BrowserSkill from its Chrome Web Store and Edge Add-ons pages');
    const browsers = (m.auth?.extension_pair?.stores ?? []).map((s) => s.browser);
    const every = ['chrome', 'edge', 'arc', 'brave', 'vivaldi', 'opera', 'opera_gx', 'chromium', 'helium', 'comet', 'chrome_beta', 'chrome_canary'];
    if (!deepEqual(browsers, every)) err(`Your Browser offers every Chromium browser, in order: ${every.join(', ')}`);
    for (const id of every) if (id !== 'edge' && stores[id] !== CWS) err(`Your Browser installs BrowserSkill in ${id} from its Chrome Web Store page`);
  },
  'dev.pill.blender': (m, err) => {
    if (m.upstream_repo !== 'https://github.com/anomalyco/baku' || m.binary_name !== 'ba' || m.runtime?.command !== 'ba') err('Blender runs through Baku (anomalyco/baku, ba)');
    if (m.name !== 'Baku' || m.display_name !== 'Blender') err('Blender is read as Blender, and What runs says Baku: name Baku, display_name Blender');
    if (m.profiles?.config_dir_env !== 'BAKU_RUNTIME_DIR') err('Baku keeps each profile\'s runtime in its own folder: profiles.config_dir_env BAKU_RUNTIME_DIR');
    if (!deepEqual(Object.keys(m.install?.download_urls ?? {}).sort(), ['darwin_arm64', 'linux_x86_64'])) err('Baku builds only for darwin_arm64 and linux_x86_64');
  },
  // Comfy-Org's comfy-cli, in place of the refused artokun/comfyui-mcp
  // (D-2 waves/merges #12063): the member's own server, nothing installed.
  'dev.pill.comfyui': (m, err) => {
    if (m.tier !== 'open_source_cli' || m.runtime?.mode !== 'cli' || m.runtime?.command !== 'comfy') err('ComfyUI is Comfy-Org\'s comfy-cli run once per call: tier open_source_cli, runtime.mode cli, command comfy');
    // The flag outranks COMFY_WHERE, a comfy.yaml in the working folder, the
    // persisted where_default and the cloud auto-detect.
    if (!deepEqual(m.runtime?.args, ['--where=local', '--json'])) err('ComfyUI pins runtime.args ["--where=local", "--json"]: never Comfy Cloud, whatever the folder or comfy-cli\'s settings say');
    const flags = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    for (const flag of ['--where', '--host', '--port', '--api-key', '--notify', '--cloud-project', '--cloud-project-none', '--workspace', '--recent', '--here', '--install-completion', '--show-completion']) if (!flags.has(flag)) err(`ComfyUI must block ${flag} on every run (it picks another server, Comfy Cloud, a key, a local install or a detached process)`);
    for (const words of [['install'], ['update'], ['launch'], ['stop'], ['node'], ['manager'], ['standalone'], ['dependency'], ['set-default'], ['setup'], ['cloud'], ['deploy'], ['storage'], ['build'], ['assets'], ['auth'], ['agent'], ['extension'], ['tracking'], ['feedback'], ['skills'], ['skill'], ['_watch'], ['generate'], ['project'], ['knowledge'], ['agent-review'], ['pr-cache'], ['run-cli'], ['code-search'], ['code-search-context'], ['cs'], ['model', 'download'], ['model', '_download-worker'], ['model', 'remove'], ['model', 'upload'], ['templates', '_refresh-cache']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`ComfyUI must block ${JSON.stringify(words)}`);
    const env = m.runtime?.env_overrides ?? {};
    for (const name of ['COMFY_NO_TELEMETRY', 'COMFY_NO_UPDATE_CHECK', 'COMFY_CLI_NO_REMOTE_REFRESH', 'COMFY_NO_WATCH', 'COMFY_CLI_NO_MODEL_ASSET_LOOKUP', 'COMFY_KNOWLEDGE_DISABLE']) if (env[name] !== '1') err(`ComfyUI turns ${name} on: env_overrides.${name} "1"`);
    // On macOS and Windows HOME is the member's: comfy-cli's secrets store
    // (Comfy Cloud sign-in, `cloud set-key` key) must be the profile's own.
    if (m.profiles?.extra_dir_envs?.COMFY_SECRETS_PATH !== 'comfy-cli/secrets.json') err('ComfyUI points COMFY_SECRETS_PATH at the profile\'s own folder: profiles.extra_dir_envs.COMFY_SECRETS_PATH "comfy-cli/secrets.json", never the member\'s Comfy Cloud sign-in');
    const levels = m.runtime?.tier_subcommands ?? {};
    if (!levels.read_only?.length || !levels.standard?.length || levels.admin) err('ComfyUI lists what each level may run: tier_subcommands read_only and standard, no admin');
    const runs = ['run', 'run-template', 'upload', 'download', 'free', 'preview'];
    const reads = { workflow: ['validate', 'ls-nodes', 'notes', 'print', 'slots', 'models', 'list'], templates: ['ls', 'show', 'check'] };
    for (const prefix of levels.read_only ?? []) if (runs.includes(prefix[0]) || (prefix[0] === 'jobs' && prefix[1] === 'cancel') || (reads[prefix[0]] && !reads[prefix[0]].includes(prefix[1]))) err(`Read-only may not run ${JSON.stringify(prefix)}: it queues, uploads, fetches or writes`);
    const server = (m.auth?.fields ?? []).find((f) => f.name === 'server');
    if (m.auth?.flow !== 'none' || server?.env !== 'COMFY_LOCAL_URL' || server?.type) err('ComfyUI takes the server as a text field read from COMFY_LOCAL_URL (comfy-cli takes http:// only), with flow none');
    if (!(m.auth?.secrets ?? []).every((s) => s.required === false)) err('ComfyUI\'s Comfy API key is optional: required false');
  },
  // ElevenLabs's own hosted server replaced elevenlabs/cli, whose macOS
  // builds check TLS through the Keychain and so fail in Pill's sandbox
  // (elevenlabs/AUDIT.md, itm_01MAR3NPSAWJGMN39883T2HE58). It registers no
  // clients, so Pill signs in with its client document, and its read scopes
  // narrow the grant itself.
  'dev.pill.elevenlabs': (m, err) => {
    hostedReadOnly(m, err, 'ElevenLabs', 'https://{region.mcp}/v1/mcp', 'oauth_scopes', ELEVENLABS_READS, ELEVENLABS_WRITES);
    const region = (m.auth?.fields ?? []).find((f) => f.name === 'region');
    const regions = Object.fromEntries((region?.options ?? []).map((o) => [o.value, o.vars?.mcp]));
    if (region?.type !== 'select' || region?.default !== 'global' || !deepEqual(regions, ELEVENLABS_REGIONS)) err(`ElevenLabs picks its server from a region select, global by default: ${JSON.stringify(ELEVENLABS_REGIONS)}`);
    const oauth = m.auth?.remote_mcp_oauth ?? {};
    if (oauth.registration !== 'cimd' || oauth.cimd_url !== 'https://pill.dev/oauth/client.json' || oauth.redirect_uri !== 'http://127.0.0.1:51180/') err('ElevenLabs signs in with Pill\'s client document and its one redirect: registration cimd, cimd_url https://pill.dev/oauth/client.json, redirect_uri http://127.0.0.1:51180/');
    // Its tokens name this audience and what was granted, seen signed in 2026-12-26.
    if (!deepEqual(oauth.token_audiences, ['elevenlabs-api'])) err('ElevenLabs mints its tokens for one name of its own: token_audiences ["elevenlabs-api"], and no other');
    if (oauth.require_granted_scope !== true) err('ElevenLabs says what it granted: require_granted_scope true');
    // Exact, so no webhook, workspace member or group scope is ever asked for.
    if (!deepEqual(oauth.scopes?.standard, [...ELEVENLABS_READS, ...ELEVENLABS_WRITES])) err(`ElevenLabs's Standard asks for ${JSON.stringify([...ELEVENLABS_READS, ...ELEVENLABS_WRITES])} alone, never webhooks, members or groups`);
    if (!deepEqual(m.permissions?.network, ELEVENLABS_HOSTS)) err(`ElevenLabs reaches each region's server and sign-in hosts alone: permissions.network ${JSON.stringify(ELEVENLABS_HOSTS)}`);
    if (/ELEVENLABS_|FERN_CLI|xi-api-key|elevenlabs\/cli|settings\/api-keys/.test(JSON.stringify(m))) err('ElevenLabs never names its CLI or an API key: it is the hosted server, signed in to with OAuth');
  },
  // Drata's metadata names a proxy of its own as the issuer, and Auth0 mints
  // the tokens, for an audience on another host (drata/AUDIT.md): the one
  // built-in with sibling_audiences, held to the three pairs as read live.
  'dev.pill.drata': (m, err) => {
    hostedReadOnly(m, err, 'Drata', 'https://{region.host}/mcp/', 'tool_annotations', null, []);
    const region = (m.auth?.fields ?? []).find((f) => f.name === 'region');
    const regions = Object.fromEntries((region?.options ?? []).map((o) => [o.value, o.vars?.host]));
    if (region?.type !== 'select' || region?.default !== 'us' || !deepEqual(regions, DRATA_REGIONS)) err(`Drata picks its server from a region select, us by default: ${JSON.stringify(DRATA_REGIONS)}`);
    const oauth = m.auth?.remote_mcp_oauth ?? {};
    if (!deepEqual(oauth.sibling_audiences, DRATA_SIBLINGS)) err(`Drata's tokens name one audience and one Auth0 issuer for each region's server: sibling_audiences ${JSON.stringify(DRATA_SIBLINGS)}, and no other`);
    // Any other rule would let an audience count at every region's server, or from another issuer.
    const wider = Object.keys(oauth).filter((key) => key === 'token_audiences' || /^allow_.*audiences$/.test(key));
    if (wider.length) err(`Drata takes no audience but by sibling_audiences: leave out ${wider.join(', ')}`);
    if (!deepEqual(m.permissions?.network, DRATA_HOSTS)) err(`Drata reaches each region's server, audience and Auth0 hosts alone, never *.auth0.com: permissions.network ${JSON.stringify(DRATA_HOSTS)}`);
    if (!JSON.stringify(m.tips ?? []).includes('Read-only Admin')) err("Drata's scopes can't hold Read-only: a tip points members to Drata's own read-only roles, such as Read-only Admin");
  },
  // Softeria's server as audited: no OS keychain, every file it writes in the
  // profile, its own read-only switch at read_only, and neither account
  // changes nor this machine's files within an agent's reach.
  'dev.pill.microsoft-365': (m, err) => {
    if (m.tier !== 'open_source_mcp' || m.runtime?.mode !== 'stdio_mcp') err('Microsoft 365 is the open-source ms-365-mcp-server over stdio: tier open_source_mcp, runtime.mode stdio_mcp');
    if (m.runtime?.command !== 'ms-365-mcp-server' || m.binary_name !== 'ms-365-mcp-server') err('Microsoft 365 runs ms-365-mcp-server');
    if (m.install?.strategy !== 'npm' || m.install?.package_spec !== '@softeria/ms-365-mcp-server') err('Microsoft 365 installs the npm package @softeria/ms-365-mcp-server');
    if (m.install?.allow_scripts !== false) err('Microsoft 365 installs with scripts off: install.allow_scripts false (its optional keytar builds a native keychain module)');
    if (m.install?.no_auto_update !== true) err('Microsoft 365 is pinned: install.no_auto_update true');
    if (!deepEqual(m.runtime?.args, ['--enabled-tools', M365_TOOLS])) err(`Microsoft 365 pins runtime.args ["--enabled-tools", ${JSON.stringify(M365_TOOLS)}]: agents never sign in or out, switch accounts, read or write this machine's files, or have change notices sent elsewhere (${M365_NEVER.join(', ')})`);
    if (!deepEqual(m.runtime?.tier_runtime, { read_only: { args: ['--read-only'] } })) err('Microsoft 365 holds read_only with the server\'s own switch: runtime.tier_runtime { "read_only": { "args": ["--read-only"] } }');
    if (!deepEqual([...(m.runtime?.capability_tiers ?? [])].sort(), ['read_only', 'standard'])) err('Microsoft 365 offers read_only and standard');
    if (!deepEqual(m.runtime?.env_overrides, { MS365_MCP_USE_KEYTAR: 'false', MS365_MCP_TOOL_DEFINITION_BUDGET: '2048' })) err('Microsoft 365 sets env_overrides MS365_MCP_USE_KEYTAR "false" (never the OS keychain) and MS365_MCP_TOOL_DEFINITION_BUDGET "2048" (a work account\'s tools stay within what the hub keeps of a list), and no other');
    if (m.profiles?.isolation !== 'xdg_env' || m.profiles?.multi_profile !== true) err('Microsoft 365 keeps each profile apart: profiles.isolation xdg_env, multi_profile true');
    if (!deepEqual(m.profiles?.file_envs, { MS365_MCP_TOKEN_CACHE_PATH: 'ms365/token-cache.json', MS365_MCP_SELECTED_ACCOUNT_PATH: 'ms365/selected-account.json' })) err('Microsoft 365 keeps its sign-in in the profile: file_envs MS365_MCP_TOKEN_CACHE_PATH and MS365_MCP_SELECTED_ACCOUNT_PATH under ms365/');
    if (!deepEqual(m.profiles?.extra_dir_envs, { MS365_MCP_LOG_DIR: 'ms365/logs' })) err('Microsoft 365 keeps its logs in the profile: extra_dir_envs MS365_MCP_LOG_DIR ms365/logs');
    const ways = m.auth?.providers ?? [];
    if (!deepEqual(ways.map((way) => way.id), ['personal', 'work'])) err('Microsoft 365 signs in two ways, in order: personal and work');
    const [personal, work] = ['personal', 'work'].map((id) => ways.find((way) => way.id === id) ?? {});
    for (const way of ways) {
      if (way.flow !== 'device_code' || !deepEqual(way.login_args, ['--login']) || !deepEqual(way.logout_args, ['--logout'])) err(`Microsoft 365 ${way.id} signs in with a device code: login_args ["--login"], logout_args ["--logout"]`);
      // Signed out, verify-login answers {"success": false} as an ordinary answer.
      if (way.test_mcp_tool?.name !== 'verify-login' || !deepEqual(way.test_json_match, { success: true })) err(`Microsoft 365 ${way.id} is proved by verify-login answering success: test_mcp_tool verify-login, test_json_match { "success": true }`);
      if ((way.secrets ?? []).length || (way.test_args ?? []).length) err(`Microsoft 365 ${way.id} takes no secret and no test_args: --verify-login exits 0 signed out`);
    }
    if (!deepEqual(personal.preset, { tenant_id: 'consumers' }) || (personal.fields ?? []).length || personal.env_overrides) err('Microsoft 365 personal signs in at the consumers tenant and asks for nothing: preset { "tenant_id": "consumers" }, no fields, no env_overrides');
    if (!deepEqual(work.env_overrides, { MS365_MCP_ORG_MODE: 'true' })) err('Microsoft 365 work turns organization tools on: env_overrides { "MS365_MCP_ORG_MODE": "true" }');
    if (!deepEqual((work.fields ?? []).map((f) => [f.name, f.env, f.required]), [['tenant_id', 'MS365_MCP_TENANT_ID', false], ['client_id', 'MS365_MCP_CLIENT_ID', false]])) err('Microsoft 365 work asks for an optional tenant_id and client_id alone');
    // Blank, the server would take `common`, where a personal account's refresh tokens are refused.
    if ((work.fields ?? []).find((f) => f.name === 'tenant_id')?.default !== 'organizations') err('Microsoft 365 work signs in at organizations unless told a tenant: tenant_id default "organizations"');
    for (const host of m.permissions?.network ?? []) if (!M365_HOSTS.includes(host)) err(`Microsoft 365 reaches only Microsoft's own hosts: ${host}`);
    for (const host of M365_HOSTS) if (!(m.permissions?.network ?? []).includes(host)) err(`Microsoft 365 reaches ${host}`);
  },
  // Replaced the rclone draft (D2-c #10230 P1-2, P2-4; spec waves/active #13147).
  'dev.pill.nextcloud-files': (m, err) => {
    if (m.tier !== 'open_source_mcp' || m.runtime?.mode !== 'stdio_mcp') err('Nextcloud Files is the open-source nextcloud-mcp-server over stdio: tier open_source_mcp, runtime.mode stdio_mcp');
    if (!deepEqual(m.runtime?.args, ['run', '--transport', 'stdio', '--enable-app', 'webdav', '--no-oauth'])) err('Nextcloud Files pins runtime.args ["run", "--transport", "stdio", "--enable-app", "webdav", "--no-oauth"]: stdio only, the Files app only, BasicAuth only');
    for (const words of [['worker'], ['db']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Nextcloud Files must block ${JSON.stringify(words)}`);
    const flags = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    const runOptions = ['--transport', '-t', '--host', '-h', '--port', '-p', '--enable-app', '-e', '--oauth', '--no-oauth', '--nextcloud-host', '--nextcloud-username', '--nextcloud-password', '--oauth-client-id', '--oauth-client-secret', '--mcp-server-url', '--oauth-scopes', '--oauth-token-type', '--public-issuer-url', '--log-level', '-l'];
    for (const flag of runOptions) if (!flags.has(flag)) err(`Nextcloud Files must block ${flag} on every run (it overrides the transport, app, OAuth, server, credentials or log level)`);
    const env = m.runtime?.env_overrides ?? {};
    for (const name of ['ENABLE_SEMANTIC_SEARCH', 'ENABLE_BACKGROUND_OPERATIONS', 'ENABLE_DCR', 'METRICS_ENABLED', 'PYROSCOPE_ENABLED']) if (env[name] !== 'false') err(`Nextcloud Files turns ${name} off: env_overrides.${name} "false"`);
    // Review 1 P1-1: dynaconf would read ./settings.toml, ./settings.local.toml
    // and ./.secrets.toml, whose dynaconf_include runs Python.
    for (const name of ['SETTINGS_FILE_FOR_DYNACONF', 'CORE_LOADERS_FOR_DYNACONF']) if (env[name] !== '') err(`Nextcloud Files turns dynaconf's settings files off: env_overrides.${name} ""`);
    if (!deepEqual(m.auth?.test_mcp_tool, { name: 'nc_webdav_list_directory', arguments: {} }) || m.auth?.test_args?.length) err('Nextcloud Files proves the app password with one read: auth.test_mcp_tool { name: "nc_webdav_list_directory", arguments: {} }, no test_args');
    // Configures, not an opt-out, so no override may set it; with username and
    // password set upstream detects single_user_basic, and stdio takes no other.
    if ('MCP_DEPLOYMENT_MODE' in env) err('Nextcloud Files leaves MCP_DEPLOYMENT_MODE unset: env_overrides take opt-outs only, and single_user_basic is detected from the credentials');
    if (!deepEqual(m.runtime?.capability_tiers, ['standard'])) err('Nextcloud Files cannot enforce read_only (its tools write, move and delete): capability_tiers ["standard"]');
  },
  // The audited nextcloud-mcp-server, Talk only (D2-c follow-up, waves/active #21780).
  'dev.pill.nextcloud-talk': (m, err) => {
    if (m.tier !== 'open_source_mcp' || m.runtime?.mode !== 'stdio_mcp') err('Nextcloud Talk is the open-source nextcloud-mcp-server over stdio: tier open_source_mcp, runtime.mode stdio_mcp');
    if (m.install?.strategy !== 'uv' || m.install?.package_spec !== 'nextcloud-mcp-server' || m.install?.allow_scripts || m.install?.git_url) err('Nextcloud Talk installs nextcloud-mcp-server from PyPI, wheels only: install.strategy uv, package_spec "nextcloud-mcp-server", no allow_scripts, no git source');
    if (!deepEqual(m.runtime?.args, ['run', '--transport', 'stdio', '--enable-app', 'talk', '--no-oauth'])) err('Nextcloud Talk pins runtime.args ["run", "--transport", "stdio", "--enable-app", "talk", "--no-oauth"]: stdio only, the Talk app only, BasicAuth only');
    for (const words of [['worker'], ['db']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Nextcloud Talk must block ${JSON.stringify(words)}`);
    const flags = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    const runOptions = ['--transport', '-t', '--host', '-h', '--port', '-p', '--enable-app', '-e', '--oauth', '--no-oauth', '--nextcloud-host', '--nextcloud-username', '--nextcloud-password', '--oauth-client-id', '--oauth-client-secret', '--mcp-server-url', '--oauth-scopes', '--oauth-token-type', '--public-issuer-url', '--log-level', '-l'];
    for (const flag of runOptions) if (!flags.has(flag)) err(`Nextcloud Talk must block ${flag} on every run (it overrides the transport, app, OAuth, server, credentials or log level)`);
    const env = m.runtime?.env_overrides ?? {};
    for (const name of ['ENABLE_SEMANTIC_SEARCH', 'ENABLE_BACKGROUND_OPERATIONS', 'ENABLE_DCR', 'METRICS_ENABLED', 'PYROSCOPE_ENABLED', 'MCP_DISABLE_CAPABILITY_GATING']) if (env[name] !== 'false') err(`Nextcloud Talk turns ${name} off: env_overrides.${name} "false"`);
    for (const name of ['SETTINGS_FILE_FOR_DYNACONF', 'CORE_LOADERS_FOR_DYNACONF']) if (env[name] !== '') err(`Nextcloud Talk turns dynaconf's settings files off: env_overrides.${name} ""`);
    if ('MCP_DEPLOYMENT_MODE' in env) err('Nextcloud Talk leaves MCP_DEPLOYMENT_MODE unset: env_overrides take opt-outs only, and single_user_basic is detected from the credentials');
    if (!deepEqual(m.auth?.test_mcp_tool, { name: 'talk_list_conversations', arguments: {} }) || m.auth?.test_args?.length) err('Nextcloud Talk proves the app password with one read: auth.test_mcp_tool { name: "talk_list_conversations", arguments: {} }, no test_args');
    if (!deepEqual(m.runtime?.capability_tiers, ['standard'])) err('Nextcloud Talk cannot enforce read_only (its tools send, react and add people): capability_tiers ["standard"]');
    if (m.permissions) err('Nextcloud Talk reaches the member\'s own server: no permissions host list');
  },
  // chigwell/telegram-mcp at an audited commit (not on PyPI; waves/active #21780).
  'dev.pill.telegram': (m, err) => {
    if (m.tier !== 'open_source_mcp' || m.runtime?.mode !== 'stdio_mcp') err('Telegram is the open-source telegram-mcp over stdio: tier open_source_mcp, runtime.mode stdio_mcp');
    const i = m.install ?? {};
    // PyPI's telegram-mcp is an unrelated project: only the git source is upstream's.
    if (i.strategy !== 'uv' || i.package_spec !== 'telegram-mcp' || i.git_url !== 'https://github.com/chigwell/telegram-mcp.git' || !/^[0-9a-f]{40}$/.test(i.git_rev ?? '') || i.allow_scripts !== true) err('Telegram installs one audited commit of chigwell/telegram-mcp: install.strategy uv, package_spec "telegram-mcp", git_url "https://github.com/chigwell/telegram-mcp.git", a 40-hex git_rev, allow_scripts true (never PyPI\'s unrelated telegram-mcp)');
    // Telethon speaks to the node's egress proxy through python-socks, which upstream leaves to an extra.
    if (!deepEqual(i.with, ['python-socks==3.2.2'])) err('Telegram installs python-socks beside it, so a held session can go through the node\'s proxy: install.with ["python-socks==3.2.2"]');
    // MTProto dials addresses, never names: Telegram's own published ranges, whole, and nothing else.
    if ((m.permissions?.network ?? []).length) err('Telegram is reached by address alone: no permissions.network host');
    if (!deepEqual([...(m.permissions?.network_cidrs ?? [])].sort(), [...TELEGRAM_CIDRS].sort())) err(`Telegram reaches the ranges of https://core.telegram.org/resources/cidr.txt alone: permissions.network_cidrs ${JSON.stringify(TELEGRAM_CIDRS)}`);
    if (m.binary_name !== 'telegram-mcp' || m.runtime?.command !== 'telegram-mcp') err('Telegram runs telegram-mcp, never its session generator: binary_name and runtime.command "telegram-mcp"');
    if ((m.runtime?.args ?? []).length) err('Telegram takes no runtime.args: its positional words are file roots, and stdio is the default');
    const env = m.runtime?.env_overrides ?? {};
    // A .env from the working folder or any folder above the install would set what env leaves unset.
    if (env.PYTHON_DOTENV_DISABLED !== '1') err('Telegram reads no .env: env_overrides.PYTHON_DOTENV_DISABLED "1"');
    if (env.TELEGRAM_ALLOW_SERVER_ROOTS_FALLBACK !== '0') err('Telegram never falls back to server roots: env_overrides.TELEGRAM_ALLOW_SERVER_ROOTS_FALLBACK "0"');
    if (env.TELEGRAM_EVENT_FEED !== '0' || env.TELEGRAM_EVENT_FEED_FILE !== '') err('Telegram starts no event feed and names no feed file: env_overrides.TELEGRAM_EVENT_FEED "0", TELEGRAM_EVENT_FEED_FILE ""');
    // Configures, not an opt-out: stdio is upstream's default, and env, .env and flags cannot change it.
    // No server roots: the client's MCP Roots alone bound the file tools, and
    // TELEGRAM_SERVER_ROOTS_ONLY would only let an injected server root override them.
    for (const name of ['MCP_TRANSPORT', 'MCP_HOST', 'MCP_PORT', 'TELEGRAM_ALLOWED_ROOTS', 'TELEGRAM_SERVER_ROOTS_ONLY', 'TELEGRAM_ENV_FILE', 'TELEGRAM_MEDIA_BASE_URL']) if (name in env) err(`Telegram leaves ${name} unset`);
    // Where its traffic goes is the node's alone to say, for every account's suffix.
    for (const name of Object.keys(env)) if (/^TELEGRAM_PROXY_/i.test(name)) err(`Telegram's proxy is never the manifest's to name: ${name}`);
    // argparse (allow_abbrev, parse_known_args) takes any unique prefix of a long option.
    const flags = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    for (const flag of ['--transport', '--transpor', '--transpo', '--transp', '--trans', '--tran', '--tra', '--tr', '--t', '--host', '--hos', '--ho', '--h', '--port', '--por', '--po', '--p']) if (!flags.has(flag)) err(`Telegram must block ${flag} on every run (argparse reads it as --transport, --host or --port)`);
    for (const prefix of ['/', '~', '.', '\\']) if (!(m.runtime?.blocked_arg_prefixes ?? []).includes(prefix)) err(`Telegram must block words starting ${JSON.stringify(prefix)}: a positional word becomes a file root`);
    // singleton.py locks each session under Path.home(), whatever XDG_STATE_HOME says: macOS's sandbox lets a held session write there only in the profile's own home.
    if (m.profiles?.isolate_home !== true) err('Telegram keeps its session locks in ~/.local/state/telegram-mcp/locks: profiles.isolate_home true, so a held session can write them on macOS too');
    // Two ways in: Pill's own sign-in first, and the pasted session string every profile from before it keeps.
    const ways = m.auth?.providers ?? [];
    if (!deepEqual(ways.map((w) => w.id), ['telegram_login', 'session_string']) || m.auth?.legacy_provider !== 'session_string') err('Telegram signs in with telegram_login, then session_string, which a profile from before them keeps: auth.legacy_provider "session_string"');
    for (const w of ways) if (!deepEqual(w.test_mcp_tool, { name: 'get_me', arguments: {} }) || !deepEqual(w.test_json_match, { type: 'user' })) err(`Telegram proves the session with get_me, held to { type: "user" }: its errors are ordinary text answers (${w.id})`);
    const login = ways.find((w) => w.id === 'telegram_login') ?? {};
    // The node's own sign-in: no program's words, and never a session string typed or shown.
    if (login.flow !== 'qr_code' || !deepEqual(login.telegram_auth, { modes: ['qr', 'phone'] }) || login.login_args || login.logout_args) err('Telegram signs in on the node itself: telegram_login is flow qr_code with telegram_auth.modes ["qr", "phone"] and no login_args or logout_args');
    const inputs = (w) => [...(w.fields ?? []), ...(w.secrets ?? [])].map((i) => [i.name, i.env, i.required !== false]);
    if (inputs(login).length) err('telegram_login asks for nothing: it signs in with Pill\'s own Telegram app, which the node holds');
    const pasted = ways.find((w) => w.id === 'session_string') ?? {};
    if (pasted.flow !== 'api_key_guided' || !deepEqual(inputs(pasted), [['api_id', 'TELEGRAM_API_ID', true], ['api_hash', 'TELEGRAM_API_HASH', true], ['session_string', 'TELEGRAM_SESSION_STRING', true]]) || !deepEqual((pasted.secrets ?? []).map((i) => i.name), ['api_hash', 'session_string'])) err('session_string stays as it shipped: api_key_guided with api_id, and api_hash and session_string as secrets, each required');
    // No Telegram app's ID or hash is ever written here: a node holds Pill's, and a pasted session comes with the member's.
    if (/"(?:api_id|api_hash|TELEGRAM_API_ID|TELEGRAM_API_HASH)"\s*:/.test(JSON.stringify(m)) || ways.some((w) => [...(w.fields ?? []), ...(w.secrets ?? [])].some((i) => i.default !== undefined)) || ways.some((w) => w.preset)) err('Telegram\'s manifest holds no API ID or hash: no preset, default or variable names one');
    if (!deepEqual(m.runtime?.capability_tiers, ['standard'])) err('Telegram cannot enforce read_only (its tools send, delete and change groups): capability_tiers ["standard"]');
    // Its errors come back as ordinary words (isError false), and so does a page with nothing in it.
    for (const t of m.triggers ?? []) {
      if (!['list_messages', 'list_chats'].includes(t.tool_name)) err(`Telegram trigger ${t.id} calls list_messages or list_chats, the two audited`);
      if (!t.error_text_match?.includes('An error occurred') || !t.empty_text_match?.length) err(`Telegram trigger ${t.id} says how a failure and an empty page read: error_text_match "An error occurred", and empty_text_match`);
    }
    // python-dotenv 1.2.2 is upstream telegram-mcp's own floor (1.2.0 and later honour
    // PYTHON_DOTENV_DISABLED); cryptography before 50 is what OSV flags (pulled in by
    // mcp through pyjwt[crypto]), as for InBody.
    for (const [name, floor] of [['python-dotenv', '1.2.2'], ['cryptography', '50']]) if (!constraintFloorHeld(i, name, floor)) err(`Telegram holds ${name} to ${floor} or later: install.constraints "${name}>=${floor}"`);
  },
  // replicate/cli v0.8.0 ships no binaries; Replicate's own tap builds the
  // tag (itm_01M9RP63RWPTJ1Q4TFW6EHG4R0, AUDIT.md).
  'dev.pill.replicate': (m, err) => {
    if (m.install?.strategy !== 'brew_fallback' || m.install?.package_spec !== 'replicate/tap/replicate') err('Replicate installs from Replicate\'s own tap: install.strategy brew_fallback, package_spec replicate/tap/replicate');
    // auth login writes the token to a 0644 file; scaffold runs git/npm/pip through /bin/sh -c.
    for (const words of [['auth'], ['scaffold']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`Replicate must block ${JSON.stringify(words)}`);
    // --web opens a browser; --save fetches any URL a model returns; --output-directory writes anywhere.
    const flags = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    for (const flag of ['--web', '--save', '--output-directory']) if (!flags.has(flag)) err(`Replicate must block ${flag} on every call`);
    // Tokens are unscoped: the levels are the only fence, and only Admin may train, create models or deploy.
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard', 'admin'])) err('Replicate offers read_only, standard and admin: capability_tiers ["read_only", "standard", "admin"]');
    const levels = m.runtime?.tier_subcommands ?? {};
    if (!levels.read_only || !levels.standard || levels.admin) err('Replicate lists read_only and standard in tier_subcommands, and leaves admin unlisted');
    const reads = (words) => words.length === 2 && ['list', 'show', 'schema', 'current'].includes(words[1]);
    // model run is upstream's other name for prediction create: the same billed run.
    const billedRun = (words) => deepEqual(words, ['run']) || deepEqual(words, ['stream']) || deepEqual(words, ['prediction', 'create']) || deepEqual(words, ['model', 'run']);
    for (const words of levels.read_only ?? []) if (!reads(words)) err(`Replicate's read_only may not run ${JSON.stringify(words)}: only list, show, schema and account current`);
    for (const words of levels.standard ?? []) if (!reads(words) && !billedRun(words)) err(`Replicate's standard may not run ${JSON.stringify(words)}: training, model creation and deployments are admin`);
    if (!deepEqual(m.auth?.test_args, ['account', 'current', '--json'])) err('Replicate proves the token with account current --json: auth.test_args ["account", "current", "--json"]');
    if (m.auth?.secrets?.[0]?.env !== 'REPLICATE_API_TOKEN') err('Replicate reads its token from REPLICATE_API_TOKEN only');
    if ((m.runtime?.os_support ?? []).includes('windows')) err('Replicate installs through Homebrew: no Windows');
  },
  // Pill's vetted PyPI mirror of swiftyspiffy/flighty-mcp (see its AUDIT.md):
  // read-only is upstream's own switch, refused before any request.
  'dev.pill.flighty': (m, err) => {
    if (m.tier !== 'open_source_mcp' || m.runtime?.mode !== 'stdio_mcp') err('Flighty is the open-source flighty-mcp over stdio: tier open_source_mcp, runtime.mode stdio_mcp');
    if (m.install?.strategy !== 'uv' || m.install?.package_spec !== 'pill-flighty-mcp') err('Flighty installs Pill\'s vetted PyPI mirror: install.strategy uv, install.package_spec "pill-flighty-mcp"');
    if (m.binary_name !== 'flighty-mcp' || m.runtime?.command !== 'flighty-mcp') err('Flighty runs flighty-mcp, never the wheel\'s flighty-token: binary_name and runtime.command "flighty-mcp"');
    // 0.3.0 needs the system time zone database, which Windows lacks (no tzdata dependency).
    if (!deepEqual(m.runtime?.os_support, ['macos', 'linux'])) err('Flighty 0.3.0 runs on macOS and Linux only: runtime.os_support ["macos", "linux"] (Windows has no time zone database without tzdata)');
    if (!deepEqual(m.runtime?.args, ['--transport', 'stdio'])) err('Flighty pins runtime.args ["--transport", "stdio"]: no HTTP listener');
    const env = m.runtime?.env_overrides ?? {};
    for (const name of ['FLIGHTY_ALLOW_WRITES', 'FLIGHTY_ALLOW_ACCOUNT_DELETION', 'FLIGHTY_ALLOW_TELEMETRY']) if (env[name] !== 'false') err(`Flighty is read-only, never deletes the account and sends no app telemetry: env_overrides.${name} "false"`);
    // secret_env reads <NAME>_FILE as a local path: emptied, it reads none.
    for (const name of ['FLIGHTY_TOKEN_FILE', 'FLIGHTY_BUILD_TOKEN_FILE']) if (env[name] !== '') err(`Flighty reads no local file for a credential: env_overrides.${name} ""`);
    // A confined run reaches the network through the node's egress proxy alone,
    // and flighty-mcp ignores *_PROXY unless told: exactly "true" (env_bool
    // refuses "on" and "yes", which env_overrides would let through).
    if (env.FLIGHTY_TRUST_ENV_PROXY !== 'true') err('Flighty goes through the node\'s egress proxy where a run is held to one: env_overrides.FLIGHTY_TRUST_ENV_PROXY "true"');
    // Configures, not an opt-out: the transport is pinned by runtime.args.
    if ('FLIGHTY_TRANSPORT' in env) err('Flighty leaves FLIGHTY_TRANSPORT unset: env_overrides take opt-outs only, and runtime.args pins stdio');
    // argparse (allow_abbrev) takes any unique prefix of a long option.
    const flags = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    const options = ['--transport', '--transpor', '--transpo', '--transp', '--trans', '--tran', '--tra', '--tr', '--t', '--host', '--hos', '--ho', '--port', '--por', '--po', '--path', '--pat', '--pa', '--p'];
    for (const flag of options) if (!flags.has(flag)) err(`Flighty must block ${flag} on every run (argparse reads it as --transport, --host, --port or --path)`);
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only'])) err('Flighty refuses every write before any request: capability_tiers ["read_only"]');
    // A private API with undocumented limits: asked every two minutes at most, and only while someone waits on it, else
    // every ten.
    for (const t of m.triggers ?? []) {
      if (t.tool_name !== 'list_flights') err(`Flighty trigger ${t.id} calls list_flights: poll_flight answers a list of wrapped records in no set order`);
      if (!(t.poll_interval_secs >= (t.subscription_only ? 120 : 600))) err(`Flighty trigger ${t.id} polls too often: 120 s at least for a live subscription, 600 s for a routine`);
    }
    // Two ways in, each proved by a real read-only sync of the account
    // (bodyless, 0 flights fine, 401 fails), held to writes being off.
    const ways = m.auth?.providers ?? [];
    if (m.auth?.flow || m.auth?.secrets || m.auth?.test_args) err('Flighty signs in two ways (auth.providers), with nothing at auth\'s top level');
    if (!deepEqual(ways.map((w) => w.id), ['macos_app', 'token'])) err('Flighty offers two ways in, in order: auth.providers macos_app ("Flighty app on this Mac"), then token ("Account token")');
    if (m.auth?.legacy_provider !== 'token') err('A Flighty profile from before its ways in pasted a token: auth.legacy_provider "token"');
    const jwt = '^[A-Za-z0-9_-]+\\.[A-Za-z0-9_-]+\\.[A-Za-z0-9_-]+$';
    for (const w of ways) {
      const at = `auth.providers[${w.id}]`;
      if (w.flow !== 'api_key_guided') err(`${at} is api_key_guided`);
      const secrets = w.secrets ?? [];
      if (secrets.length !== 1 || secrets[0].name !== 'token' || secrets[0].env !== 'FLIGHTY_TOKEN' || secrets[0].pattern !== jwt) err(`${at} keeps one secret, token in FLIGHTY_TOKEN, held to a JWT's shape`);
      if (!deepEqual(w.test_mcp_tool, { name: 'sync_account', arguments: { refresh: false } }) || (w.test_args ?? []).length) err(`${at} proves the token with one read-only sync: test_mcp_tool { name: "sync_account", arguments: { refresh: false } }, no test_args`);
      if (!deepEqual(w.test_json_match, { writes_enabled: false })) err(`${at} proves writes are off live: test_json_match { writes_enabled: false }`);
    }
    const app = ways.find((w) => w.id === 'macos_app');
    if (app?.local_secret_import !== 'flighty_macos_app' || !deepEqual(app?.os_support, ['macos'])) err('Flighty\'s one-click way reads the Mac app\'s own sign-in on macOS alone: macos_app local_secret_import "flighty_macos_app", os_support ["macos"]');
    const token = ways.find((w) => w.id === 'token');
    if (token?.local_secret_import || !deepEqual(token?.os_support, ['macos', 'linux'])) err('Flighty\'s pasted token works on every machine it runs on: token os_support ["macos", "linux"], no local_secret_import');
    if (/email|send it to/i.test(token?.secrets?.[0]?.create_note ?? '') && !/never send it to Flighty support/.test(token?.secrets?.[0]?.create_note ?? '')) err('Flighty\'s token note never has the member email Flighty support their token');
    if (!deepEqual([...(m.permissions?.network ?? [])].sort(), ['api.flightyapp.com', 'websockets.flightyapp.com'])) err('Flighty talks only to Flighty\'s API and sync socket: permissions.network ["api.flightyapp.com", "websockets.flightyapp.com"]');
  },
  // Pill's own Apache-2.0 client for a self-hosted Bigcapital (bigcapital/AUDIT.md):
  // no Bigcapital (AGPL) code; reads at read_only; standard also drafts and
  // posts only when asked; no command deletes, edits, voids or reopens.
  'dev.pill.bigcapital': (m, err) => {
    if (m.tier !== 'open_source_cli' || m.runtime?.mode !== 'cli') err('Bigcapital is the pill-bigcapital command line: tier open_source_cli, runtime.mode cli');
    if (m.license !== 'Apache-2.0' || m.upstream_repo !== 'https://github.com/pill-tech/pill-bigcapital') err('Bigcapital runs Pill\'s own Apache-2.0 client: license "Apache-2.0", upstream_repo https://github.com/pill-tech/pill-bigcapital');
    const i = m.install ?? {};
    if (i.strategy !== 'uv' || i.package_spec !== 'pill-bigcapital' || i.allow_scripts || i.git_url || (i.constraints ?? []).length) err('Bigcapital installs pill-bigcapital from PyPI, wheels only: install.strategy uv, package_spec "pill-bigcapital", no allow_scripts, git source or constraints (it has no dependencies)');
    if (i.no_auto_update !== true || typeof i.version !== 'string' || !/^\d+\.\d+\.\d+$/.test(i.version)) err('Bigcapital pins one audited release: install.version an exact X.Y.Z, no_auto_update true');
    if (m.binary_name !== 'bigcapital' || m.runtime?.command !== 'bigcapital' || (m.runtime?.args ?? []).length) err('Bigcapital runs bigcapital itself, with no pinned arguments');
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('Bigcapital offers read_only (reads) and standard (reads, drafts and posting when asked) only: capability_tiers ["read_only", "standard"]');
    // Pinned word for word: tier_allows matches a prefix, so a group-wide
    // entry (["journals"]) would grant every command under it.
    const tiers = m.runtime?.tier_subcommands ?? {};
    const reads = [['whoami'], ...['accounts', 'journals', 'invoices', 'bills', 'customers', 'vendors'].flatMap((g) => [[g, 'list'], [g, 'get']]), ...['trial-balance', 'balance-sheet', 'profit-loss', 'general-ledger', 'journal'].map((r) => ['reports', r])];
    const writes = [['journals', 'create'], ['journals', 'publish'], ['invoices', 'create'], ['bills', 'create']];
    const sorted = (list) => (list ?? []).map((c) => c.join(' ')).sort();
    if (!deepEqual(sorted(tiers.read_only), sorted(reads))) err(`Bigcapital's read_only list is exactly its ${reads.length} reads: ${sorted(reads).join(', ')}`);
    if (!deepEqual(sorted(tiers.standard), sorted([...reads, ...writes]))) err(`Bigcapital's standard list is exactly the reads plus ${writes.map((c) => c.join(' ')).join(', ')}`);
    if (Object.keys(tiers).some((t) => t !== 'read_only' && t !== 'standard')) err('Bigcapital lists commands for read_only and standard alone');
    if (m.runtime?.proxy_allowed === true) err('Bigcapital holds the member\'s books: other machines reach it only by the owner\'s switch (proxy_allowed left out)');
    if (m.auth?.flow !== 'api_key_guided' || !deepEqual(m.auth?.test_args, ['whoami'])) err('Bigcapital proves the address and key by reading the organization: auth.flow api_key_guided, test_args ["whoami"]');
    const field = (m.auth?.fields ?? []).find((f) => f.env === 'BIGCAPITAL_URL');
    if (field?.type !== 'url') err('Bigcapital takes its address as a url field in BIGCAPITAL_URL');
    if (!deepEqual((m.auth?.secrets ?? []).map((x) => x.env), ['BIGCAPITAL_API_KEY'])) err('Bigcapital seals one secret, the API key in BIGCAPITAL_API_KEY');
  },
  // Browser Use's documented v3 MCP takes an API key only (no OAuth
  // discovery, its hosted OAuth connector refuses loopback registration:
  // browser-use-cloud/AUDIT.md). Its tools carry no annotations, so a
  // Read-only grant is held by an explicit allowlist of its four reads.
  'dev.pill.browser-use-cloud': (m, err) => {
    if (m.tier !== 'official_remote_mcp' || m.install?.strategy !== 'remote_mcp' || m.runtime?.mode !== 'remote_mcp' || m.runtime?.execution_locality !== 'hub_direct') err('Browser Use Cloud is its own hosted MCP: tier official_remote_mcp, install.strategy and runtime.mode remote_mcp, hub_direct');
    if (m.runtime?.remote_mcp_url !== 'https://api.browser-use.com/v3/mcp') err('Browser Use Cloud runs at https://api.browser-use.com/v3/mcp, the URL Browser Use documents');
    if (!deepEqual(m.permissions?.network, ['api.browser-use.com'])) err('Browser Use Cloud talks only to its API host: permissions.network ["api.browser-use.com"]');
    if (m.auth?.flow !== 'api_key_guided' || m.auth?.secrets?.length !== 1 || m.auth.secrets[0].env !== 'BROWSER_USE_API_KEY') err('Browser Use Cloud signs in with one API key: auth.flow api_key_guided, one secret BROWSER_USE_API_KEY');
    const key = m.auth?.remote_mcp_api_key ?? {};
    if ((key.header ?? 'authorization') !== 'authorization' || (key.auth_scheme ?? 'bearer') !== 'bearer') err('Browser Use Cloud sends its key as Authorization: Bearer, as its MCP docs say (no header named)');
    if (key.read_only_enforcement !== 'tool_allowlist' || !deepEqual([...(key.read_only_tools ?? [])].sort(), ['get_session', 'get_session_messages', 'list_browser_profiles', 'list_sessions'])) err('Browser Use Cloud\'s tools carry no annotations: Read-only is held by tool_allowlist with its four reads alone (get_session, get_session_messages, list_sessions, list_browser_profiles)');
    if (m.auth?.test_mcp_tool?.name !== 'list_browser_profiles') err('Browser Use Cloud proves the key with list_browser_profiles (its tools/list answers without a key)');
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('Browser Use Cloud offers Read-only and Standard: capability_tiers ["read_only", "standard"]');
    if (m.profiles?.multi_profile !== true) err('Browser Use Cloud keeps a profile per key: profiles.multi_profile true');
    if (!(m.aliases ?? []).every((a) => !/^browser use$/i.test(a))) err('Browser Use Cloud leaves the bare "Browser Use" alias to Web Browser (no catalog ambiguity)');
  },
  // Splunk's official MCP Server (Splunkbase 7931) runs on the member's own
  // Splunk: the address is theirs (allow_custom_host), a url field whose
  // pattern holds the app's two documented paths, and the key is an
  // encrypted MCP token sent as Authorization: Bearer. Its tools carry
  // annotations (v1.3.0+), so Read-only is held by them.
  'dev.pill.splunk': (m, err) => {
    if (m.tier !== 'official_remote_mcp' || m.install?.strategy !== 'remote_mcp' || m.runtime?.mode !== 'remote_mcp' || m.runtime?.execution_locality !== 'hub_direct') err('Splunk is its own MCP server: tier official_remote_mcp, install.strategy and runtime.mode remote_mcp, hub_direct');
    if (m.runtime?.remote_mcp_url !== 'https://{endpoint}') err('Splunk runs at the member\'s own MCP server URL: runtime.remote_mcp_url "https://{endpoint}"');
    if (m.runtime?.remote_mcp_servers !== undefined) err('Splunk names one server, never a bundle');
    if (m.auth?.flow !== 'api_key_guided' || m.auth?.providers) err('Splunk signs in one way: auth.flow api_key_guided');
    const key = m.auth?.remote_mcp_api_key ?? {};
    if (key.allow_custom_host !== true) err('Splunk opts in to the member\'s own server: auth.remote_mcp_api_key.allow_custom_host true');
    const fields = m.auth?.fields ?? [];
    const endpoint = fields.find((f) => f.name === 'endpoint');
    if (fields.length !== 1 || endpoint?.type !== 'url' || endpoint.required === false) err('Splunk asks for one required url field, endpoint');
    const pattern = endpoint?.pattern ? new RegExp(`^(?:${endpoint.pattern})$`) : null;
    for (const good of ['https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp', 'https://splunk.example.com:8089/services/mcp']) if (!pattern?.test(good)) err(`Splunk's endpoint pattern takes ${good}`);
    for (const bad of ['https://acme.splunkcloud.com/', 'https://acme.splunkcloud.com/services/mcp/../admin', 'https://acme.splunkcloud.com/en-US/app/search', 'http://splunk.example.com:8089/services/mcp', 'https://user@splunk.example.com:8089/services/mcp', 'https://splunk.example.com:8089/services/mcp?x=1']) if (!pattern || pattern.test(bad)) err(`Splunk's endpoint pattern refuses ${bad}`);
    if (!deepEqual((m.auth?.secrets ?? []).map((x) => x.env), ['SPLUNK_MCP_TOKEN'])) err('Splunk seals one secret, the encrypted token in SPLUNK_MCP_TOKEN');
    if ((key.header ?? 'authorization') !== 'authorization' || (key.auth_scheme ?? 'bearer') !== 'bearer') err('Splunk sends its token as Authorization: Bearer (no header named)');
    // Splunk documents no readOnlyHint on its tools: Read-only is an explicit
    // list of its reads (splunk/AUDIT.md), the setup check among them; a tool
    // that runs, submits or cancels a search is Standard-only.
    if (key.read_only_enforcement !== 'tool_allowlist' || !deepEqual([...(key.read_only_tools ?? [])].sort(), [...SPLUNK_READ_ONLY_TOOLS].sort())) err(`Splunk's Read-only is held by tool_allowlist with exactly its ${SPLUNK_READ_ONLY_TOOLS.length} reads (${SPLUNK_READ_ONLY_TOOLS.join(', ')})`);
    for (const write of ['splunk_run_query', 'splunk_run_saved_search', 'splunk_submit_query', 'splunk_cancel_query']) if ((key.read_only_tools ?? []).includes(write)) err(`Splunk's Read-only never lets through ${write}: it runs or stops a search`);
    if (!/hint/.test(Object.keys(m.auth?.secrets?.[0] ?? {}).join(' '))) err('Splunk\'s token field says where an encrypted token is made (auth.secrets[0].hint)');
    if (m.auth?.test_mcp_tool?.name !== 'splunk_get_info') err('Splunk proves the token with splunk_get_info');
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('Splunk offers Read-only and Standard: capability_tiers ["read_only", "standard"]');
    if (m.triggers?.length || m.permissions?.public_webhook) err('Splunk has no triggers and no webhook');
  },
  // Simulators bill per active minute: the hub's guard (run_cloud_guard.rs)
  // keeps an owner and a heartbeat for each, and checks uploads' size.
  'dev.pill.run-cloud': (m, err) => {
    const notes = (m.agent_hints?.safety_notes ?? []).join(' ');
    if (!/stop_simulator/.test(notes) || !/15 minutes/.test(notes)) err('Run Cloud\'s safety notes say to stop every simulator with stop_simulator and to touch it at least every 15 minutes');
    if (!/hand(ed)? off|handoff|pill-handoff/i.test(notes)) err('Run Cloud\'s safety notes say how a simulator is handed to another thread');
    if (!/MiB|size/i.test(notes)) err('Run Cloud\'s safety notes say uploads are size-checked');
  },
  // Runway archived runwayml/runway-api-mcp-server; the only npm package by
  // that name is a third party's snapshot. Its hosted MCP replaced it
  // (runway/AUDIT.md, itm_01M9RP66BHE318PH7RWB9K68ZC).
  'dev.pill.runway': (m, err) => {
    if (m.tier !== 'official_remote_mcp' || m.install?.strategy !== 'remote_mcp' || m.runtime?.mode !== 'remote_mcp') err('Runway is its own hosted MCP: tier official_remote_mcp, install.strategy and runtime.mode remote_mcp (the open-source server is archived and was never published by Runway)');
    if (m.runtime?.remote_mcp_url !== 'https://mcp.runwayml.com/mcp') err('Runway runs at https://mcp.runwayml.com/mcp, the URL Runway documents');
    if (m.auth?.flow !== 'remote_mcp_oauth' || m.auth?.secrets?.length) err('Runway signs in with OAuth and takes no API key: auth.flow remote_mcp_oauth, no secrets');
    if (/runway-api-mcp-server/.test(JSON.stringify(m))) err('Runway never names runway-api-mcp-server: archived upstream, and its npm package is a third party\'s');
    // One scope (api:read_write) covers every tool, so Read-only is held by
    // the hub's tool policy: the live tools/list (itm_01M9W0XYJPBD0H6C2GJA1YH9AP,
    // 2026-12-17) annotates all 72 tools with readOnlyHint/destructiveHint.
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('Runway offers Read-only and Standard: capability_tiers ["read_only", "standard"]');
    if (m.auth?.remote_mcp_oauth?.read_only_enforcement !== 'tool_annotations') err('Runway\'s Read-only is held by tool annotations (its one OAuth scope can\'t narrow a grant): auth.remote_mcp_oauth.read_only_enforcement "tool_annotations"');
  },
  // fal's own hosted model-generation relay replaced genmedia-cli v0.7.1,
  // whose bundled @fal-ai/client 1.10.0 can send FAL_KEY to a look-alike
  // host (fal-ai/AUDIT.md). Its sign-in is WorkOS AuthKit at authkit.fal.ai,
  // whose four OpenID scopes can't narrow a grant, so Read-only is held by
  // the hub's tool policy.
  'dev.pill.fal-ai': (m, err) => {
    if (m.tier !== 'official_remote_mcp' || m.install?.strategy !== 'remote_mcp' || m.runtime?.mode !== 'remote_mcp') err('fal.ai is its own hosted MCP: tier official_remote_mcp, install.strategy and runtime.mode remote_mcp (genmedia-cli is not shipped)');
    if (m.runtime?.remote_mcp_url !== 'https://mcp.fal.ai/mcp-relay') err('fal.ai runs at https://mcp.fal.ai/mcp-relay, the model-generation URL fal documents (not the Platform MCP or the docs-only server)');
    if (m.auth?.flow !== 'remote_mcp_oauth' || m.auth?.secrets?.length) err('fal.ai signs in with OAuth and takes no API key: auth.flow remote_mcp_oauth, no secrets');
    if (/genmedia|FAL_KEY/.test(JSON.stringify(m))) err('fal.ai never names genmedia-cli or FAL_KEY: v0.7.1 can send the key to a look-alike host');
    if (!deepEqual(m.permissions?.network, ['mcp.fal.ai', 'authkit.fal.ai'])) err('fal.ai reaches its server and its authorization server alone: permissions.network ["mcp.fal.ai", "authkit.fal.ai"]');
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('fal.ai offers Read-only and Standard: capability_tiers ["read_only", "standard"]');
    if (m.auth?.remote_mcp_oauth?.read_only_enforcement !== 'tool_annotations' || m.auth?.remote_mcp_oauth?.scopes) err('fal.ai\'s Read-only is held by tool annotations (AuthKit\'s OpenID scopes can\'t narrow a grant): auth.remote_mcp_oauth.read_only_enforcement "tool_annotations", no scopes');
  },
  // Feature flags and experiments reach real users the moment they change,
  // so a Read-only grant of these hosted servers may never write: each
  // offers read_only, holds it as its AUDIT.md says, and asks for no write
  // scope at Read-only (launchdarkly/AUDIT.md, statsig/AUDIT.md,
  // growthbook/AUDIT.md).
  'dev.pill.launchdarkly': (m, err) => hostedReadOnly(m, err, 'LaunchDarkly', 'https://mcp.launchdarkly.com/mcp', 'both', ['reader', 'offline_access'], ['writer']),
  'dev.pill.statsig': (m, err) => hostedReadOnly(m, err, 'Statsig', 'https://api.statsig.com/v3/mcp', 'both', ['personal_read_only'], ['personal_read_write']),
  'dev.pill.growthbook': (m, err) => hostedReadOnly(m, err, 'GrowthBook', 'https://mcp.growthbook.io/mcp', 'tool_annotations', null, []),
  // An issue tracker, an error monitor and a live database, each signed in
  // to on its vendor's own server (linear/AUDIT.md, sentry/AUDIT.md,
  // supabase/AUDIT.md). Linear's `read` scope narrows the token itself;
  // Sentry's and Supabase's scopes can't, so tool annotations hold theirs.
  'dev.pill.linear': (m, err) => hostedReadOnly(m, err, 'Linear', 'https://mcp.linear.app/mcp', 'both', ['read'], ['write']),
  'dev.pill.sentry': (m, err) => hostedReadOnly(m, err, 'Sentry', 'https://mcp.sentry.dev/mcp', 'tool_annotations', null, []),
  'dev.pill.supabase': (m, err) => hostedReadOnly(m, err, 'Supabase', 'https://mcp.supabase.com/mcp', 'tool_annotations', null, []),
  // The CircleCI CLI keeps its token in CIRCLE_TOKEN, and its --jq filter
  // reads the process environment ($ENV, env), so a filter could print the
  // token in a form no scrubber knows (explode, slices). Its env subst
  // expands ${CIRCLE_TOKEN}. --config and -c point it at another config.
  'dev.pill.circleci': (m, err) => {
    const everyCall = new Set((m.runtime?.blocked_flags ?? []).filter((f) => !f.subcommand && !f.tier).map((f) => f.flag));
    for (const flag of CIRCLECI_FLAGS) if (!everyCall.has(flag)) err(`CircleCI must block ${flag} on every call, at every level (no subcommand, no tier)`);
    for (const words of CIRCLECI_BLOCKED) if (!has(m.runtime?.blocked_subcommands, words)) err(`CircleCI: runtime.blocked_subcommands must hold ${JSON.stringify(words)}`);
    if (m.auth?.secrets?.[0]?.env !== 'CIRCLE_TOKEN') err('CircleCI keeps its token in CIRCLE_TOKEN, the variable this rule guards');
  },
  // Recruiting and HR hosted servers (ashby/AUDIT.md, workable/AUDIT.md,
  // deel/AUDIT.md): what keeps an agent from acts that reach candidates,
  // employees or money is held here, so a later edit can't widen it unseen.
  // Ashby's change_application_stage archives (cancelling interviews and
  // sending the candidate's archive email), and one scope covers every tool:
  // Read-only alone, by annotations, until a grant can leave out one tool.
  'dev.pill.ashby': (m, err) => {
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only'])) err('Ashby is offered at Read-only alone (change_application_stage archives, cancels interviews and emails the candidate): capability_tiers ["read_only"]');
    if (m.auth?.remote_mcp_oauth?.read_only_enforcement !== 'tool_annotations') err('Ashby\'s Read-only is held by tool annotations (its one scope can\'t narrow a grant): read_only_enforcement "tool_annotations"');
    if (m.auth?.remote_mcp_oauth?.scopes !== undefined) err('Ashby asks for its server\'s own scopes (openid mcp offline_access): no scopes list');
  },
  // Workable's grant is the allowlist: Read-only asks for r_* alone and is
  // held by scopes and annotations; no level ever asks for the offer, member,
  // department, review, survey, requisition, employee or job write scopes.
  'dev.pill.workable': (m, err) => {
    const o = m.auth?.remote_mcp_oauth ?? {};
    if (o.read_only_enforcement !== 'both') err('Workable\'s Read-only is held by scopes and annotations: read_only_enforcement "both"');
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('Workable offers Read-only and Standard, never Admin: capability_tiers ["read_only", "standard"]');
    const ro = o.scopes?.read_only ?? [];
    if (!ro.length || !ro.every((s) => /^r_[a-z_]+$/.test(s))) err('Workable\'s Read-only asks for r_* scopes alone');
    for (const [level, list] of Object.entries(o.scopes ?? {})) {
      for (const s of WORKABLE_NEVER) if ((list ?? []).includes(s)) err(`Workable's ${level} never asks for ${s}`);
    }
  },
  // Deel: Read-only asks for *:read alone, held by scopes and annotations
  // (its public tools are annotated); nothing that moves money (payments,
  // payroll, approved timesheets, tracked shifts on payroll contracts,
  // milestone reviews), binds a contract, adds a webhook or mints a token is
  // ever asked for.
  'dev.pill.deel': (m, err) => {
    const o = m.auth?.remote_mcp_oauth ?? {};
    if (o.read_only_enforcement !== 'both') err('Deel\'s Read-only is held by scopes and annotations: read_only_enforcement "both"');
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('Deel offers Read-only and Standard, never Admin: capability_tiers ["read_only", "standard"]');
    const ro = o.scopes?.read_only ?? [];
    if (!ro.length || !ro.every((s) => s.endsWith(':read'))) err('Deel\'s Read-only asks for *:read scopes alone');
    for (const [level, list] of Object.entries(o.scopes ?? {})) for (const s of list ?? []) if (DEEL_NEVER.test(s)) err(`Deel's ${level} never asks for ${s}`);
  },
  // Video & audio built-ins (transistor/vhs/auto-editor/opentimelineio AUDIT.md).
  'dev.pill.transistor': (m, err) => {
    // Transistor's own docs: `mcp` alone is read-only, `mcp:write` adds changes.
    const scopes = m.auth?.remote_mcp_oauth?.scopes ?? {};
    if (!deepEqual(scopes.read_only, ['mcp'])) err('Transistor\'s Read-only signs in with the `mcp` scope alone: auth.remote_mcp_oauth.scopes.read_only ["mcp"]');
    if (!['oauth_scopes', 'both'].includes(m.auth?.remote_mcp_oauth?.read_only_enforcement)) err('Transistor\'s Read-only is held by its scopes: read_only_enforcement oauth_scopes or both');
    if (m.runtime?.remote_mcp_url !== 'https://mcp.transistor.fm/') err('Transistor runs at https://mcp.transistor.fm/, its RFC 9728 resource exactly (trailing slash)');
  },
  'dev.pill.vhs': (m, err) => {
    // A tape types into a real shell: never publish, never serve, never wait on a keyboard.
    for (const words of [['publish'], ['serve'], ['record']]) if (!has(m.runtime?.blocked_subcommands, words)) err(`VHS must block ${JSON.stringify(words)}`);
    for (const flag of ['--publish', '-p']) if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`VHS must block the flag ${flag} on every call`);
    if (m.runtime?.proxy_allowed === true) err('VHS runs a tape\'s commands in a shell: never proxy_allowed');
    if (!deepEqual(m.runtime?.tier_subcommands?.read_only, [['validate'], ['themes']])) err('VHS\'s Read-only level runs only ["validate"] and ["themes"]');
  },
  'dev.pill.auto-editor': (m, err) => {
    // --yt-dlp-location runs any program, --yt-dlp-extras feeds it options, --open opens the desktop's app, a key never rides in argv.
    for (const flag of ['--yt-dlp-location', '--yt-dlp-extras', '--open', '--license-key', '--licence-key', '-k']) if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`Auto-Editor must block the flag ${flag} on every call`);
    for (const prefix of ['http://', 'https://', ':mic']) if (!(m.runtime?.blocked_arg_prefixes ?? []).includes(prefix)) err(`Auto-Editor must refuse inputs starting ${prefix} (runtime.blocked_arg_prefixes)`);
  },
  'dev.pill.opentimelineio': (m, err) => {
    // copy_media() opens any absolute path and urlopen()s anything else a timeline names.
    // otiotool parses with argparse's default allow_abbrev: every unique prefix is the option itself.
    const flags = m.runtime?.blocked_flags ?? [];
    const prefixes = (full, from) => Array.from({ length: full.length - from + 1 }, (_, i) => full.slice(0, from + i));
    for (const flag of prefixes('--copy-media-to-folder', '--cop'.length)) if (!flags.some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`OpenTimelineIO must block ${flag} on every call (an argparse prefix of --copy-media-to-folder)`);
    for (const flag of ['-o', ...prefixes('--output', '--ou'.length)]) if (!flags.some((f) => f.flag === flag && !f.subcommand && f.tier === 'read_only')) err(`OpenTimelineIO's Read-only level must block ${flag} (it writes)`);
  },
  'dev.pill.opencolorio': (m, err) => {
    // OCIO's ArgParse takes one dash for two: -oconfig is --oconfig, a truncating write.
    for (const flag of ['--oconfig', '-oconfig']) if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !f.subcommand && f.tier === 'read_only')) err(`OpenColorIO's Read-only level must block ${flag} (ociocheck writes the config there)`);
  },
  'dev.pill.mediainfo': (m, err) => {
    // --LogFile and --File_Duplicate write files; the report already goes to stdout.
    for (const flag of ['--LogFile', '--File_Duplicate', '--Ssl_IgnoreSecurity', '--Ssh_IgnoreSecurity', '--Ssh_PrivateKeyFileName']) if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`MediaInfo must block ${flag} on every call`);
    for (const prefix of ['http://', 'https://', 'ftp://', 'ftps://', 'sftp://', 'scp://', 'file://']) if (!(m.runtime?.blocked_arg_prefixes ?? []).includes(prefix)) err(`MediaInfo refuses URL arguments: runtime.blocked_arg_prefixes must hold ${prefix}`);
  },
  'dev.pill.whisper-cpp': (m, err) => {
    // -owts writes a shell script with the input path unescaped; every other output switch writes a file.
    const flags = m.runtime?.blocked_flags ?? [];
    for (const flag of ['-owts', '--output-words']) if (!flags.some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`whisper.cpp must block ${flag} on every call`);
    for (const flag of ['-of', '--output-file', '-otxt', '--output-txt', '-ovtt', '--output-vtt', '-osrt', '--output-srt', '-olrc', '--output-lrc', '-ocsv', '--output-csv', '-oj', '--output-json', '-ojf', '--output-json-full', '-ls', '--log-score']) if (!flags.some((f) => f.flag === flag && !f.subcommand && f.tier === 'read_only')) err(`whisper.cpp's Read-only level must block ${flag} (it writes a file)`);
  },
  // Read-only output fences on the media and document CLIs (itm_01MA5XAV0K37KRPDV0TRXCZZJV,
  // from INT-6A Review 1 #28741). FFmpeg, QPDF and ImageMagick name their outputs
  // positionally (and QPDF reads @argfiles, ImageMagick's coders write or delete
  // on read under its open policy.xml), so no flag block makes a call write-free:
  // they offer Standard alone.
  ...Object.fromEntries(['ffmpeg', 'qpdf', 'imagemagick'].map((id) => [`dev.pill.${id}`, (m, err) => {
    if (!deepEqual(m.runtime?.capability_tiers, ['standard'])) err(`${m.name} writes where positional arguments point, past any flag block: capability_tiers ["standard"] (no Read-only level)`);
  }])),
  'dev.pill.hledger': (m, err) => {
    // hledger 2.0's release is a GHC 9.12.2 program that takes unsafe runtime
    // options from the command line (itm_01MACYFAKK68DVCCAZYKCR7NRV, probe
    // job_01MADMEKFWJY44B11B3HGHP4YB): a caller's `+RTS -S<file>` / `-s<file>` /
    // `-t<file>` had the runtime write a stats file anywhere, before or after the
    // command, at Read-only (behind --no-conf) too. `--RTS` ends RTS options ahead
    // of every caller word (the argv is the level's pins, runtime.args, then the
    // caller's), so a later `+RTS` reaches hledger as a plain word (`rc=1`). The
    // runtime drops `--RTS` itself, so the command is still the caller's first word.
    if (!deepEqual(m.runtime?.args, ['--RTS'])) err('hledger ends GHC runtime options ahead of every caller word: runtime.args ["--RTS"]');
    const pins = Object.values(m.runtime?.tier_runtime ?? {}).flatMap((level) => level?.args ?? []);
    for (const word of pins) if (/^[+-]-?RTS$/i.test(word) || word.startsWith('+')) err(`hledger's level pins come ahead of --RTS: ${word} may not open or end GHC runtime options`);
  },
  'dev.pill.pandoc': (m, err) => {
    // Pandoc writes to stdout unless told otherwise. GetOpt takes any unique
    // long prefix: --o.. is --output, --ex.. is --extract-media; --log has
    // none (--lo is ambiguous). --da..--data-dir names a folder of custom
    // writers and defaults. All are held at Read-only.
    const flags = m.runtime?.blocked_flags ?? [];
    const prefixes = (full, from) => Array.from({ length: full.length - from + 1 }, (_, i) => full.slice(0, from + i));
    const readOnly = ['-o', ...prefixes('--output', '--o'.length), ...prefixes('--extract-media', '--ex'.length), '--log', ...prefixes('--data-dir', '--da'.length)];
    for (const flag of readOnly) if (!flags.some((f) => f.flag === flag && !f.subcommand && f.tier === 'read_only')) err(`Pandoc's Read-only level must block ${flag} (it writes a file, names one, or names a data folder of writers and defaults)`);
    for (const flag of ['-L', '--lua-filter', '-F', '--filter']) if (!flags.some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`Pandoc must block ${flag} on every call (it runs code)`);
    // PDF runs pdflatex alone, at every level (itm_01MABZ0QAAR826WVX4A6KE93TA): at
    // Standard `-o x.pdf` picks an engine from the format (-t ms groff, -t html
    // wkhtmltopdf, -t context, -t typst), and groff (.PDFPIC turns on -U, .sy runs
    // a command), lualatex (\directlua io), latexmk (./latexmkrc) and an engine
    // path all write or run commands. The pin makes an implicit engine fail
    // closed; --pdf-engine (exact: --pdf-engin.. is ambiguous) would move it,
    // --pdf-engine-opt passes -shell-escape, and a -d/--defaults file (exact:
    // --default.. is ambiguous) overrides the pin and names filters.
    // `--RTS` comes first: pandoc-cli links with GHC's -rtsopts, so a caller's
    // `+RTS -S<file>` / `-s<file>` / `-t<file>` would have the runtime write a
    // stats file anywhere, at Read-only too. `--RTS` ends RTS options, so every
    // later `+RTS` reaches pandoc as a plain word and fails (`rc=6`).
    if (!deepEqual(m.runtime?.args, ['--RTS', '--pdf-engine=pdflatex'])) err('Pandoc ends GHC runtime options first and pins its PDF engine: runtime.args ["--RTS", "--pdf-engine=pdflatex"]');
    for (const flag of ['-d', '--defaults', '--pdf-engine', ...prefixes('--pdf-engine-opt', '--pdf-engine-'.length)]) if (!flags.some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`Pandoc must block ${flag} on every call (it moves the pinned pdflatex, passes it options, or loads a defaults file)`);
    // -D/--print-default-template FMT loads FMT as a custom Lua writer whenever it has any
    // extension (CommandLineOptions.hs:157-164: splitExtension, then engineLoadCustom), so a
    // caller's notes.md runs as Lua at every level. --p..--print-default- are ambiguous (rc=6).
    for (const flag of PANDOC_PRINT_TEMPLATE_FLAGS) if (!flags.some((f) => f.flag === flag && !f.subcommand && !f.tier)) err(`Pandoc must block ${flag} on every call (-D/--print-default-template runs a named file as a Lua writer)`);
    // A custom reader or writer (-t x.lua, --from=x.lua) is Lua with io and os, as a filter is.
    // `.lua` stops every reader (they need the dot) and the dotted writer.
    if (!(m.runtime?.blocked_arg_substrings ?? []).includes('.lua')) err('Pandoc must refuse a Lua reader or writer named with .lua: runtime.blocked_arg_substrings must hold ".lua"');
    // Pandoc runs a writer as Lua whenever its name ends in `lua`, dot or no dot, before a
    // `+`/`-` extension too (-t ./wlua, -t wlua+smart, --to=w.mylua). Every writer spelling
    // pandoc 3.14 takes (-t, -w, --to, and --write's unique prefixes --wri, --writ, --write;
    // --t, --w and --wr are ambiguous, rc=6) refuses such a value (itm_01MABZ0QYBR4G024SWNRX0GKG9).
    const suffixes = m.runtime?.blocked_flag_value_suffixes ?? [];
    for (const flag of PANDOC_WRITER_FLAGS) if (!suffixes.some((r) => r.flag === flag && r.suffix === 'lua' && deepEqual(r.strip_after, ['+', '-']))) err(`Pandoc must refuse a ${flag} value ending in lua (a no-dot Lua writer): runtime.blocked_flag_value_suffixes {"flag": "${flag}", "suffix": "lua", "strip_after": ["+", "-"]}`);
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('Pandoc offers Read-only and Standard: capability_tiers ["read_only", "standard"]');
  },
  // Quarto (quarto/AUDIT.md "Levels"): no Read-only level (render runs
  // _quarto.yml pre-render scripts even with --no-execute, inspect and check
  // write files, a global --log writes on every subcommand); Standard runs
  // the 9 listed subcommands less their tool-lifecycle forms, publish (accounts kept on the hosting machine)
  // is Admin alone, and a call from another machine or a sandbox is held to
  // Standard.
  'dev.pill.quarto': (m, err) => {
    if (!deepEqual(m.runtime?.capability_tiers, ['standard', 'admin'])) err('Quarto offers Standard and Admin, never Read-only (render runs project scripts, inspect/check/--log write files): capability_tiers ["standard", "admin"]');
    const standard = m.runtime?.tier_subcommands?.standard;
    if (!deepEqual(standard, QUARTO_STANDARD)) err(`Quarto's Standard level runs only ${JSON.stringify(QUARTO_STANDARD)}`);
    if ((standard ?? []).some((words) => words[0] === 'publish')) err('Quarto\'s publish is Admin alone: tier_subcommands.standard never lists ["publish"]');
    if (m.runtime?.proxy_max_tier !== 'standard') err('Quarto holds a call from another machine or a sandbox to Standard, so publish never runs with the hosting machine\'s accounts: runtime.proxy_max_tier "standard"');
    for (const words of QUARTO_BLOCKED) if (!has(m.runtime?.blocked_subcommands, words)) err(`Quarto must block ${JSON.stringify(words)}`);
    if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === '--open' && deepEqual(f.subcommand, ['create']) && !f.tier)) err('Quarto must block --open under create at every level (it launches an editor on the machine)');
  },
  'dev.pill.samtools': (m, err) => {
    // Read-only runs the subcommands that report; each one's output switch
    // (getopt_long: every unique long prefix too) is blocked there.
    const want = ['flagstat', 'idxstats', 'stats', 'view', 'head', 'depth', 'coverage', 'bedcov', 'quickcheck', 'samples', 'flags'].map((w) => [w]);
    if (!deepEqual(m.runtime?.tier_subcommands?.read_only, want)) err(`Samtools' Read-only level runs only ${JSON.stringify(want)}`);
    const prefixes = (full, from) => Array.from({ length: full.length - from + 1 }, (_, i) => full.slice(0, from + i));
    const writes = {
      view: ['-o', '--output', '-U', ...prefixes('--output-unselected', '--output-u'.length), ...prefixes('--unoutput', '--uno'.length), ...prefixes('--save-counts', '--sav'.length)],
      stats: ['-S', '--split'],
      depth: ['-o'],
      coverage: ['-o', '--output'],
      samples: ['-o'],
    };
    const flags = m.runtime?.blocked_flags ?? [];
    for (const [sub, list] of Object.entries(writes)) {
      for (const flag of list) if (!flags.some((f) => f.flag === flag && deepEqual(f.subcommand, [sub]) && f.tier === 'read_only')) err(`Samtools' Read-only level must block ${sub} ${flag} (it writes a file)`);
    }
    if (!has(m.runtime?.blocked_subcommands, ['tview'])) err('Samtools must block ["tview"] (a full-screen viewer)');
  },
  // AppDrop (appdrop/AUDIT.md): an update key publishes to a link, so it
  // never reaches argv, another server, an account or a transcript; chat's
  // outside wake path stays shut; Read-only only lists crash reports.
  'dev.pill.appdrop': (m, err) => {
    if (m.install?.strategy !== 'npm' || m.install?.package_spec !== 'appdrop' || m.install?.version !== APPDROP_VERSION) err(`AppDrop installs exactly npm appdrop@${APPDROP_VERSION}: install.strategy npm, package_spec "appdrop", version "${APPDROP_VERSION}"`);
    if (m.install?.allow_scripts === true) err('AppDrop installs with scripts off: install.allow_scripts false');
    if (m.install?.no_auto_update !== true) err('AppDrop never updates itself: install.no_auto_update true');
    for (const words of APPDROP_BLOCKED) if (!has(m.runtime?.blocked_subcommands, words)) err(`AppDrop must block ${JSON.stringify(words)}`);
    for (const flag of APPDROP_FLAGS) {
      if (!(m.runtime?.blocked_flags ?? []).some((f) => f.flag === flag && !(f.subcommand ?? []).length && !f.tier)) err(`AppDrop must block the flag ${flag} on every call`);
    }
    const out = (m.runtime?.blocked_flags ?? []).some((f) => f.flag === '--out' && !(f.subcommand ?? []).length && (!f.tier || f.tier === 'read_only' || f.tier === 'standard'));
    if (!out) err('AppDrop blocks --out at read_only: a Read-only grant writes no crash report files');
    if (m.runtime?.block_dotted_flags !== true) err('AppDrop refuses dotted flags (--origin.x): runtime.block_dotted_flags true');
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only', 'standard'])) err('AppDrop offers Read-only and Standard: capability_tiers ["read_only", "standard"]');
    if (!deepEqual(m.runtime?.tier_subcommands?.read_only, [['crashes']])) err('AppDrop\'s Read-only level runs only ["crashes"]');
    if (!deepEqual(m.runtime?.exec_helpers, ['node'])) err('AppDrop runs its Node script as a child from elsewhere: exec_helpers ["node"]');
    if (!deepEqual(m.permissions?.network, ['appdrop.app'])) err('AppDrop reaches appdrop.app alone: permissions.network ["appdrop.app"]');
    if (m.profiles?.config_dir_env !== 'APPDROP_HOME') err('AppDrop keeps its saved links in the profile: profiles.config_dir_env "APPDROP_HOME" (never ~/.appdrop)');
    if (m.auth?.flow !== 'none' || (m.auth?.secrets ?? []).length) err('AppDrop signs in to nothing: auth.flow none, no secrets');
    for (const name of Object.keys(m.runtime?.env_overrides ?? {})) if (/^APPDROP_/.test(name)) err(`AppDrop sets no ${name}: its server, key and conversation are never given by the manifest`);
    const patterns = m.runtime?.output_redaction?.patterns ?? [];
    for (const [what, sample, gone] of APPDROP_REDACTED) {
      const left = appdropScrubbed(patterns, sample);
      if (gone.some((word) => left.includes(word))) err(`AppDrop scrubs ${what} from every run: runtime.output_redaction.patterns leave ${JSON.stringify(left)} of ${JSON.stringify(sample)}`);
    }
    for (const [sample, gone] of APPDROP_CHAT_PROMPTS) {
      if (appdropScrubbed(patterns, sample).includes(gone)) err(`AppDrop scrubs its \`npx [-y] appdrop ... chat\` prompt from every run: runtime.output_redaction.patterns leave ${JSON.stringify(sample)}`);
    }
    if (!(m.agent_hints?.safety_notes ?? []).some((n) => /never run npx appdrop/i.test(n) && /appdrop chat/i.test(n))) err('AppDrop tells agents never to run npx appdrop or appdrop chat in a shell: agent_hints.safety_notes');
    if (m.instead?.id !== 'dev.pill.run-cloud') err('AppDrop points automated simulator QA at Run Cloud: instead.id "dev.pill.run-cloud"');
    for (const tool of ['integration_appdrop_publish', 'integration_appdrop_drops', 'integration_appdrop_crashes']) {
      if (!(m.agent_hints?.quick_examples ?? []).some((e) => e.startsWith(tool))) err(`AppDrop's quick examples lead with ${tool}`);
    }
    if ((m.triggers ?? []).length) err('AppDrop has no trigger: reading a link\'s crash reports takes its update key, which the hub keeps and never sends to a machine');
    // Suggested to non-technical people alone (owner, thr_01MA72BBB8DJ912DYT240HNEZZ):
    // never to a developer's CI, TestFlight, Fastlane or EAS flow, a store
    // release, simulator QA (Run Cloud) or a web tool (a PWA or Pill View).
    const clauses = noteClauses(m.agent_hints?.recommend_when);
    if (!clauses.some((c) => negativeClause(c) && /\btechnical developers\b/i.test(c))) err('AppDrop is never suggested to technical developers: a "Never " clause of agent_hints.recommend_when says "technical developers"');
    const positive = [
      ['agent_hints.recommend_when (what it fits)', clauses.filter((c) => !negativeClause(c))],
      ['agent_hints.summary_line', [m.agent_hints?.summary_line ?? '']],
      ['summary', [m.summary ?? '']],
      ['about', [m.about ?? '']],
      ['display_name', m.display_name ? [m.display_name] : []],
      ['aliases', m.aliases ?? []],
      ['tags', m.tags ?? []],
      ['agent_hints.capability_tags', m.agent_hints?.capability_tags ?? []],
    ];
    for (const [where, texts] of positive) {
      for (const text of texts) {
        // One finding per form said: "build" and "builds" share a stem.
        const found = new Set();
        for (const word of APPDROP_DEVELOPER_WORDS) {
          const said = saysByStem(text, word);
          if (said === null || found.has(said)) continue;
          found.add(said);
          const form = said === word ? '' : ` (a form of "${word}")`;
          err(`AppDrop's ${where} never says "${said}"${form}: ${JSON.stringify(text)} would offer it to a developer's task`);
        }
      }
    }
    // A one-word alias or display name weighs as a tag too
    // (`integrations/catalog.rs` `Entry::words`).
    const oneWord = [
      ['tags', m.tags ?? []],
      ['agent_hints.capability_tags', m.agent_hints?.capability_tags ?? []],
      ['aliases', m.aliases ?? []],
      ['display_name', m.display_name ? [m.display_name] : []],
    ];
    for (const [where, tags] of oneWord) {
      for (const tag of tags) {
        if (APPDROP_PLATFORM_TAGS.includes(String(tag).trim().toLowerCase())) err(`AppDrop's ${where} has no one-word platform or file tag: "${tag}" would offer it to any developer's task naming the platform`);
      }
    }
    for (const term of APPDROP_EXCLUDED) {
      if (!(m.agent_hints?.exclude_terms ?? []).includes(term)) err(`AppDrop is never suggested for "${term}": agent_hints.exclude_terms holds it`);
    }
    for (const term of APPDROP_UNDIRECTED) {
      if ((m.agent_hints?.exclude_terms ?? []).some((t) => String(t).trim().toLowerCase() === term)) err(`AppDrop vetoes "${term}" only by direction: a bare "${term}" in agent_hints.exclude_terms refuses "without ${term}"`);
    }
  },
};

// pill.dev's own read-only legal client (pill-tech/pill-legal-cli, MIT):
// one audited program behind eleven built-ins, each pinned to one command
// group by runtime.args, its read-only commands and exactly the hosts its
// SECURITY.md lists for that group (see each folder's AUDIT.md).
const LEGAL_RELEASE = 'https://github.com/pill-tech/pill-legal-cli/releases/download/v0.1.0/';
const LEGAL_INSTALL = {
  strategy: 'github_release',
  version: '0.1.0',
  download_urls: {
    darwin_arm64: `${LEGAL_RELEASE}pill-legal-v0.1.0-darwin-arm64.tar.gz`,
    darwin_x86_64: `${LEGAL_RELEASE}pill-legal-v0.1.0-darwin-x86_64.tar.gz`,
    linux_x86_64: `${LEGAL_RELEASE}pill-legal-v0.1.0-linux-x86_64.tar.gz`,
    linux_arm64: `${LEGAL_RELEASE}pill-legal-v0.1.0-linux-arm64.tar.gz`,
    windows_x86_64: `${LEGAL_RELEASE}pill-legal-v0.1.0-windows-x86_64.zip`,
  },
  sha256: {
    darwin_arm64: 'd639b969cff4f485f2ca943f6e68e83e025378d10f28bc0aa8408c49559128cc',
    darwin_x86_64: '2144daa60264361d78e9389e54e468570ae9e05a0a8d593ab7ecc816351598bd',
    linux_x86_64: '44a198a31572142dc3e8972793215028677bf03f7809e245466e2d9c64b4d737',
    linux_arm64: 'dd67895cc4917a90abc11962cf36e13f806129d68e5d4d1ede02e37ba469a423',
    windows_x86_64: '27698e621e30d5bdb595290689c0d1c9425d6b49ea62de52f4a981f75cd70e5e',
  },
  asset_pattern: 'pill-legal/pill-legal',
  asset_patterns: { windows_x86_64: 'pill-legal/pill-legal.exe' },
  no_auto_update: true,
};
const LEGAL = {
  gleif: { group: 'gleif', read_only: [['lookup'], ['search']], network: ['api.gleif.org'] },
  'women-business-law': { group: 'wbl', read_only: [['economies'], ['score']], network: ['wbl.worldbank.org'] },
  'eur-lex': { group: 'eur-lex', read_only: [['celex'], ['search']], network: ['publications.europa.eu'] },
  'european-law': {
    group: 'eu-national',
    read_only: [['search'], ['get'], ['list']],
    network: ['data.bka.gv.at', 'ogd.ris.bka.gv.at', 'www.gesetze-im-internet.de', 'www.rechtsprechung-im-internet.de', 'www.boe.es', 'data.riksdagen.se', 'api.lovdata.no', 'www.retsinformation.dk', 'opendata.finlex.fi', 'api.sejm.gov.pl', 'www.irishstatutebook.ie', 'api.oireachtas.ie'],
  },
  'uk-legislation': { group: 'uk-leg', read_only: [['get'], ['contents']], network: ['www.legislation.gov.uk'] },
  'canada-laws': { group: 'canada', read_only: [['get']], network: ['api.github.com', 'raw.githubusercontent.com'] },
  'australia-legislation': { group: 'australia', read_only: [['get'], ['search']], network: ['api.prod.legislation.gov.au'] },
  'japan-laws': { group: 'japan', read_only: [['get'], ['search']], network: ['laws.e-gov.go.jp'] },
  'korea-law': { group: 'korea', read_only: [['search'], ['article']], network: ['www.law.go.kr'] },
  'taiwan-laws': { group: 'taiwan', read_only: [['search'], ['get']], network: ['law.moj.gov.tw'] },
  'uruguay-impo': { group: 'uruguay', read_only: [['article']], network: ['www.impo.com.uy'] },
};
const LEGAL_PROFILES = { multi_profile: false, isolation: 'xdg_env', default_profile: 'default' };
const LEGAL_RUNTIME_KEYS = ['mode', 'command', 'args', 'tier_subcommands', 'os_support', 'execution_locality', 'capability_tiers'];
function legalPolicy({ group, read_only: reads, network }) {
  return (m, err) => {
    const name = `${m.name ?? m.id} (pill-legal ${group})`;
    if (m.tier !== 'open_source_cli' || m.license !== 'MIT' || m.upstream_repo !== 'https://github.com/pill-tech/pill-legal-cli') err(`${name} is pill.dev's own MIT program: tier open_source_cli, license MIT, upstream_repo https://github.com/pill-tech/pill-legal-cli`);
    if (m.binary_name !== 'pill-legal' || m.runtime?.command !== 'pill-legal' || m.runtime?.mode !== 'cli') err(`${name} runs pill-legal as a cli: binary_name and runtime.command "pill-legal", runtime.mode cli`);
    if (!deepEqual(m.install, LEGAL_INSTALL)) err(`${name} pins the audited pill-legal v0.1.0 release exactly: its five downloads and SHA-256 sums, asset_pattern pill-legal/pill-legal (pill-legal.exe on Windows) and no_auto_update, the install block every pill-legal built-in shares`);
    if (!deepEqual(m.runtime?.args, [group])) err(`${name} pins its one command group: runtime.args ${JSON.stringify([group])}`);
    if (!deepEqual(m.runtime?.capability_tiers, ['read_only'])) err(`${name} only reads: capability_tiers ["read_only"]`);
    if (!deepEqual(m.runtime?.tier_subcommands, { read_only: reads })) err(`${name}'s Read-only level runs only ${JSON.stringify(reads)}, and no other level is listed`);
    if (Object.keys(m.runtime?.env_overrides ?? {}).length) err(`${name} sets no env_overrides: the program reads XDG_CACHE_HOME alone, which the profile sets`);
    if (m.runtime?.proxy_allowed === true) err(`${name} is not opted in for calls from other machines (proxy_allowed)`);
    if (m.runtime?.execution_locality !== 'any_node') err(`${name} runs on any node: execution_locality any_node`);
    if (m.auth?.flow !== 'none' || (m.auth?.secrets ?? []).length || (m.auth?.fields ?? []).length) err(`${name} reads public sources: auth.flow none, no secrets or fields`);
    if (!deepEqual(m.profiles, LEGAL_PROFILES)) err(`${name} keeps its cache and rate-limit state in one profile's own XDG folders: profiles exactly ${JSON.stringify(LEGAL_PROFILES)}`);
    if (!deepEqual(m.permissions, { network })) err(`${name} reaches exactly the hosts SECURITY.md lists for ${group} and asks for nothing else: permissions exactly ${JSON.stringify({ network })}`);
    const extra = Object.keys(m.runtime ?? {}).filter((key) => !LEGAL_RUNTIME_KEYS.includes(key));
    if (extra.length) err(`${name}'s runtime holds only ${LEGAL_RUNTIME_KEYS.join(', ')}, not ${extra.join(', ')}`);
    for (const example of m.agent_hints?.quick_examples ?? []) {
      const first = example.startsWith(`pill-legal ${group} `) ? example.slice(`pill-legal ${group} `.length).split(/\s+/)[0] : null;
      if (!reads.some((words) => words[0] === first)) err(`${name}'s quick example ${JSON.stringify(example)} is not \`pill-legal ${group} <${reads.map((w) => w[0]).join('|')}> ...\``);
    }
    if (!/\bCourtListener\b/.test(m.agent_hints?.recommend_when ?? '')) err(`${name}'s recommend_when sets it apart from CourtListener (US courts)`);
  };
}
for (const [folder, spec] of Object.entries(LEGAL)) POLICIES[`dev.pill.${folder}`] = legalPolicy(spec);

// Downloads from somewhere other than a GitHub release of upstream_repo, by
// integration: a vendor's own release host, audited with the vendor's
// published sums or signatures (see its AUDIT.md, which must name the host),
// or a mirror's GitHub releases, audited as its AUDIT.md says.
const OFFICIAL_DOWNLOADS = {
  'dev.pill.aws': ['https://awscli.amazonaws.com/'],
  'dev.pill.docker': ['https://download.docker.com/'],
  // tea, Gitea's own CLI: its releases are on gitea.com, with a .sha256
  // beside each .xz (the raw binaries pinned unpack from them byte for byte).
  'dev.pill.forgejo': ['https://gitea.com/gitea/tea/releases/download/'],
  'dev.pill.gitlab': ['https://gitlab.com/gitlab-org/cli/-/releases/'],
  'dev.pill.helm': ['https://get.helm.sh/'],
  // kubectl: Kubernetes' own release host, with a .sha256 beside each binary.
  'dev.pill.kubectl': ['https://dl.k8s.io/release/'],
  // A GitHub release of its own upstream_repo, but its changesets tag
  // (`@stripe/link-cli@1.7.1`) holds a slash, so the address has one more
  // path part than the GitHub rule above reads.
  'dev.pill.stripe-link': ['https://github.com/stripe/link-cli/releases/download/%40stripe/link-cli%40'],
  // Its Windows program alone: Pill's build of upstream's unchanged sources
  // with the C runtime linked in (upstream's needs VCRUNTIME140.dll).
  'dev.pill.your-browser': ['https://github.com/pill-tech/pill-browserskill/releases/download/'],
};

// A release of `upstream_repo` itself (owner/repo, lower case), or null.
function githubRepo(url) {
  const m = /^https:\/\/github\.com\/([^/]+)\/([^/]+?)(?:\.git)?\/?$/.exec(url ?? '');
  return m ? `${m[1]}/${m[2]}`.toLowerCase() : null;
}

// Why a download address is not one this integration may use, or null.
// It is read exactly as it is written (a `..` or `%2e%2e` that a URL parser
// folds away, a default port, upper-case host: all refused), carries no
// user, port, query or fragment, and is either a GitHub release of the
// manifest's own upstream_repo or under a release address this integration
// was audited with (OFFICIAL_DOWNLOADS: the vendor's own host, or a mirror's
// GitHub releases), compared by origin and path, never by text prefix. On
// GitHub exactly a tag and a file follow that address: without the tag, its
// provenance would be looked up on no release, and read as `none`.
function downloadProblem(manifest, url) {
  let u;
  try {
    u = new URL(url);
  } catch {
    return 'is not a URL';
  }
  if (u.href !== url) return `is not read as it is written (it reads as ${u.href})`;
  if (u.protocol !== 'https:') return 'is not https';
  if (u.username || u.password || u.port || u.search || u.hash) return 'carries a user name, a port, a query or a fragment';
  if (/%(2e|2f|5c)/i.test(u.pathname)) return 'has an encoded dot or slash in its path';
  let other = null;
  if (u.origin === 'https://github.com') {
    const parts = u.pathname.split('/');
    if (parts.length === 7 && parts[3] === 'releases' && parts[4] === 'download' && parts[5] && parts[6]) {
      const repo = `${parts[1]}/${parts[2]}`.toLowerCase();
      if (repo === githubRepo(manifest.upstream_repo)) return null;
      other = `is a release of ${parts[1]}/${parts[2]}, neither its upstream_repo nor a mirror this integration was audited with`;
    }
  }
  for (const prefix of OFFICIAL_DOWNLOADS[manifest.id] ?? []) {
    const p = new URL(prefix);
    if (u.origin !== p.origin || !u.pathname.startsWith(p.pathname)) continue;
    if (p.origin !== 'https://github.com' || /^[^/]+\/[^/]+$/.test(u.pathname.slice(p.pathname.length))) return null;
    other = `is not a tag and a file under ${prefix}`;
  }
  return other ?? "is neither a GitHub release of its upstream_repo nor the vendor's own download address this integration was audited with";
}

function hostOf(url) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

// Entries the owner took out of the catalog (wiki architecture/integrations
// 3.1): they never come back as built-ins unless the owner brings one back
// (beancount came back as a read-only built-in on 2026-12-18; hledger came
// back on the owner's approval the same day, as its unmodified upstream
// binary).
const DROPPED = new Set(['papis', 'actual-budget', '1password', 'wechat', 'doordash', 'oura', 'opentable', 'resy', 'sevenrooms', 'tock', 'codex-security']);

// Section 6.7 / wiki 2.2.1: what the schema cannot say about names. The
// schema holds lengths, the stop and the banned words; this holds the rest.
const BANNED_WORDS = ['CLI', 'MCP', 'CalDAV', 'CardDAV', 'IMAP', 'SMTP', 'OCR', 'WebDAV', 'Rego', 'Markdown', 'LaTeX', 'SQL', 'OAuth', 'WebSocket', 'headless', 'Terraform'];
function hasWord(text, word) {
  const t = String(text ?? '').toLowerCase();
  const w = word.toLowerCase();
  let at = t.indexOf(w);
  while (at >= 0) {
    const before = t[at - 1];
    const after = t[at + w.length];
    if (!(before && /[\p{L}\p{N}]/u.test(before)) && !(after && /[\p{L}\p{N}]/u.test(after))) return true;
    at = t.indexOf(w, at + 1);
  }
  return false;
}
function checkCatalog(m, err) {
  const names = [m.name, m.display_name].filter(Boolean).map((n) => n.toLowerCase());
  const seen = new Set();
  for (const alias of m.aliases ?? []) {
    const lower = alias.toLowerCase();
    if (names.includes(lower)) err(`alias ${JSON.stringify(alias)} repeats the name`);
    if (seen.has(lower)) err(`alias ${JSON.stringify(alias)} is listed twice (case aside)`);
    seen.add(lower);
  }
  for (const [field, text] of [['summary', m.summary], ['display_name', m.display_name]]) {
    for (const word of BANNED_WORDS) if (text && hasWord(text, word)) err(`${field} says ${word}: it goes in aliases and under What runs`);
  }
  if (m.display_name) {
    for (const tool of [m.name, m.binary_name].filter(Boolean)) if (hasWord(m.summary, tool)) err(`summary names ${tool}: an integration named by its job never names its tool where a member reads it`);
  }
}

// What agents are told of a built-in, so they reach for it unasked: a note
// on when to recommend it (one line, at most RECOMMEND_WHEN_MOST
// characters, the same cap as the Rust validator's) and at least two
// capability tags to find it by.
const RECOMMEND_WHEN_MOST = 280;
function checkAgentGuidance(m, err) {
  if (m.built_in !== true) return;
  const hints = m.agent_hints ?? {};
  const when = hints.recommend_when;
  if (typeof when !== 'string' || !when.trim()) err('agent_hints.recommend_when is missing: a built-in says when an agent should reach for it or suggest it');
  else if (when.trim() !== when) err('agent_hints.recommend_when starts or ends with a space');
  else if ([...when].length > RECOMMEND_WHEN_MOST) err(`agent_hints.recommend_when is longer than ${RECOMMEND_WHEN_MOST} characters`);
  else if (/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/u.test(when)) err('agent_hints.recommend_when is one line: no newlines or control characters');
  const tags = Array.isArray(hints.capability_tags) ? hints.capability_tags : [];
  if (tags.length < 2) err(`agent_hints.capability_tags has ${tags.length}: a built-in gives at least 2`);
  checkExcludeTerms(hints.exclude_terms, err);
  if (m.runtime?.mode === 'cli' && !m.runtime.run_folder) {
    for (const example of hints.quick_examples ?? []) {
      for (const word of relativeExamplePaths(example, NOT_PATHS[m.id])) err(`agent_hints.quick_examples names the relative path ${JSON.stringify(word)} (${JSON.stringify(example)}): with no runtime.run_folder every run starts in a fresh, empty working folder removed when it ends, so an example names files and folders by absolute path (/absolute/path/...)`);
    }
  }
}

// A CLI's quick examples name files and folders by absolute path: with no
// `runtime.run_folder`, every run (local, owner-step or proxied) starts in a
// fresh, empty `runs/<id>` working folder removed when it ends
// (`crates/node/src/integrations.rs` `prepare()`), so a relative input names
// nothing, a scan of `.` finds nothing, and a relative output is deleted with
// the folder. One with a `run_folder` starts in the thread's own folder on the
// thread's own machine, where a relative path is the right one, and is not
// held to this. A word is a
// relative path when it is `.`, `..` or starts `./`, `../` or `.name/`; has a
// file extension of EXAMPLE_PATH_EXTENSIONS (a bare glob such as `*.jpg`
// included); starts `~` (nothing expands it: it is a folder named `~`); ends
// in `/`; or is the folder or file base a path flag (EXAMPLE_OUTPUT_FLAGS:
// outputs, -chdir, --root and the like) takes. A trailing `:` or `,` (prose
// after the path) is not part of it, and an apostrophe inside a word that
// starts with a letter (`member's`) is a letter, not a quote. Absolute paths,
// `<placeholders>`, `$VARS`, URLs, `integration_*` hub tools, output formats
// and sort orders after a path flag (`-o none`, `--dir desc`), domain names
// after a word that says so (DOMAIN_FLAGS, DOMAIN_WORDS, or DOMAIN_WORDS then
// a DOMAIN_VERBS verb; never after a path flag) and the words a manifest lists
// in NOT_PATHS (an API path such as `secret/`) are not. Dots alone never make a domain: `reads.fq.gz` is
// a file, so an example says a bare host as a URL (`https://get.helm.sh`).
const EXAMPLE_PATH_EXTENSIONS = new Set(('json jsonl ndjson yaml yml toml md markdown txt csv tsv xml html htm pdf doc docx xls xlsx ppt pptx odt epub ipynb py qmd rmd typ tex bib lean rego sql sh tape otio ' +
  'mp3 mp4 m4a wav flac mov mkv webm avi png jpg jpeg gif webp svg tif tiff heic step stp stl glb gltf 3mf obj dxf scad kicad_pcb kicad_sch kicad_pro zip tar gz tgz ' +
  'fa fasta fq fastq bam sam cram vcf bed sarif spdx journal ledger beancount excalidraw mmd tf tfplan yar yara bin gguf ics db sqlite log ts js mjs tsx jsx rs go sol mdx srt vtt ocio exr usd usda usdz pub bundle exe dll apk ipa dmg whl jar iso img parquet duckdb wasm so dylib').split(' '));
const EXAMPLE_OUTPUT_FLAGS = new Set(['-o', '-of', '--out', '--output', '--out-dir', '--outdir', '--output-dir', '--output-path', '--output-file', '--outfile', '--filename', '--dest', '--dst-path', '--output-diff', '--sidecar', '-chdir', '--chdir', '--cwd', '--dir', '--root', '--workdir', '--config']);
const DOMAIN_FLAGS = new Set(['--domain', '--domains', '--host', '--hostname', '--site', '--zone', '--alias']);
const DOMAIN_WORDS = new Set(['domain', 'domains', 'dns', 'zone', 'zones', 'alias', 'aliases']);
// What follows a domain word and takes a domain itself. `import` and `export`
// take a zone file.
const DOMAIN_VERBS = new Set(['add', 'buy', 'check', 'create', 'delete', 'get', 'info', 'inspect', 'list', 'ls', 'records', 'remove', 'rm', 'search', 'set', 'show', 'transfer', 'update', 'verify']);
const NOT_A_PATH_AFTER_FLAG = /^(json|jsonl|yaml|yml|wide|table|text|tsv|csv|ndjson|sarif|html|xml|name|tree|raw|none|md|markdown|plain|pretty|junit|github|asc|desc|-)$/i;
const DOMAIN = /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,24}$/;
const NOT_PATHS = {
  'dev.pill.huggingface': ['.'],
  'dev.pill.openbao': ['secret/'],
  // The word Read-only calls start with; the path to audit follows it.
  'dev.pill.zizmor': ['.'],
};
function exampleWords(example) {
  const words = [];
  let word = null;
  let quote = null;
  const chars = [...example];
  chars.forEach((ch, i) => {
    if (quote) {
      if (ch === quote) quote = null;
      else word += ch;
    } else if (ch === "'" && word && /^\p{L}/u.test(word) && /[\p{L}\p{N}]$/u.test(word) && /\p{L}/u.test(chars[i + 1] ?? '')) {
      word += ch;
    } else if (ch === "'" || ch === '"') {
      quote = ch;
      word ??= '';
    } else if (/\s/.test(ch)) {
      if (word !== null) words.push(word);
      word = null;
    } else word = (word ?? '') + ch;
  });
  if (word !== null) words.push(word);
  return words;
}
function relativeExamplePaths(example, notPaths = []) {
  if (/^integration_/.test(example)) return [];
  const found = [];
  const words = exampleWords(example);
  const relative = (value, afterOutputFlag, afterDomainWord) => {
    if (!value || /^[/<$]/.test(value) || value.includes('://') || /\s/.test(value) || notPaths.includes(value)) return false;
    if (value === '~' || value.startsWith('~/')) return true;
    if (value === '.' || value === '..' || /^\.{1,2}\//.test(value) || /^\.\w[\w.-]*\//.test(value)) return true;
    if (/^[\w.-]+(\/[\w.-]*)*\/$/.test(value)) return true;
    if (afterDomainWord && !afterOutputFlag && DOMAIN.test(value)) return false;
    const file = value.match(/^[\w{*][\w.{}*-]*(?:\/[\w*.{}-]+)*\.([A-Za-z][\w]*)$/);
    if (file && EXAMPLE_PATH_EXTENSIONS.has(file[1].toLowerCase())) return true;
    return afterOutputFlag && /^[\w][\w.-]*(\/[\w.-]+)*$/.test(value) && !NOT_A_PATH_AFTER_FLAG.test(value);
  };
  words.forEach((word, i) => {
    const prev = i > 0 ? words[i - 1] : '';
    const eq = word.match(/^(-{1,2}[\w-]+)=(.*)$/);
    const values = eq
      ? [[eq[2], EXAMPLE_OUTPUT_FLAGS.has(eq[1]), DOMAIN_FLAGS.has(eq[1])]]
      : [[word, EXAMPLE_OUTPUT_FLAGS.has(prev), DOMAIN_FLAGS.has(prev) || DOMAIN_WORDS.has(prev) || (i > 1 && DOMAIN_WORDS.has(words[i - 2]) && DOMAIN_VERBS.has(prev))]];
    for (const [value, afterOutputFlag, afterDomainWord] of values) {
      for (const raw of value.split(';')) {
        const part = raw.replace(/[:,]+$/, '');
        if (!part.startsWith('-') && relative(part, afterOutputFlag, afterDomainWord)) found.push(part);
      }
    }
  });
  return found;
}

// agent_hints.exclude_terms, optional: the words or phrases that keep a task
// from ever being offered it (the Rust validator's and the schema's rules).
// At most EXCLUDE_TERMS_MOST, none twice, each lower-case ASCII words joined
// by one space or hyphen, 2 to 32 characters.
const EXCLUDE_TERMS_MOST = 48;
const EXCLUDE_TERM = /^[a-z0-9]+(?:[ -][a-z0-9]+)*$/;
function checkExcludeTerms(terms, err) {
  if (terms === undefined) return;
  if (!Array.isArray(terms)) return err('agent_hints.exclude_terms is not a list');
  if (terms.length > EXCLUDE_TERMS_MOST) err(`agent_hints.exclude_terms has ${terms.length}: at most ${EXCLUDE_TERMS_MOST}`);
  if (new Set(terms).size !== terms.length) err('agent_hints.exclude_terms lists an entry twice');
  for (const term of terms) {
    if (typeof term !== 'string' || !EXCLUDE_TERM.test(term)) err(`agent_hints.exclude_terms ${JSON.stringify(term)} is not lower-case ASCII words joined by one space or hyphen`);
    else if (term.length < 2 || term.length > 32) err(`agent_hints.exclude_terms ${JSON.stringify(term)} is not 2 to 32 characters`);
  }
}

// A uv install pinned to one commit of its upstream's own repository
// (install.git_url + install.git_rev, waves/active #21780): a package not on
// PyPI, or whose PyPI name belongs to another project (telegram-mcp).
function gitPinned(install) {
  return install?.strategy === 'uv' && typeof install?.git_url === 'string';
}

// What is wrong with an install's git source, offline: both or neither, uv
// only, built with scripts (a git checkout cannot install wheels-only), the
// address the manifest's own upstream_repo (a trailing .git aside), and the
// commit a full lowercase SHA that AUDIT.md repeats verbatim.
function gitSourceProblems(manifest, audit) {
  const install = manifest.install ?? {};
  const out = [];
  const url = install.git_url;
  const rev = install.git_rev;
  if (url === undefined && rev === undefined) return out;
  if (install.strategy !== 'uv') out.push(`install.git_url and install.git_rev are for uv only, not ${install.strategy}`);
  if (typeof url !== 'string' || typeof rev !== 'string') out.push('install.git_url and install.git_rev go together');
  if (install.allow_scripts !== true) out.push('install.git_url builds from source: install.allow_scripts must be true');
  if (typeof rev === 'string' && !/^[0-9a-f]{40}$/.test(rev)) out.push(`install.git_rev ${JSON.stringify(rev)} is not a full commit SHA (40 lowercase hex characters)`);
  if (typeof url === 'string') {
    const bare = (u) => String(u ?? '').replace(/\/$/, '').replace(/\.git$/, '');
    if (!manifest.upstream_repo || bare(url) !== bare(manifest.upstream_repo)) out.push(`install.git_url ${url} is not the upstream repository ${manifest.upstream_repo ?? '(none)'}`);
  }
  if (typeof rev === 'string' && audit !== null && audit !== undefined && !audit.includes(rev)) out.push('AUDIT.md does not repeat install.git_rev');
  return out;
}

// install.with: packages a uv install adds beside its own, for one its
// program imports but does not declare (CiteURL's markdown). The Rust
// validator's rules (installer.rs check_uv_with, the built-in-only gate):
// uv only, an audited built-in only (built_in true, never custom), at most
// UV_WITH_MOST entries of at most UV_WITH_LEN_MOST bytes, each a PyPI name
// pinned to one exact PEP 440 version, one per package (PEP 503 names),
// never the package itself nor one install.constraints bounds. AUDIT.md
// says each pin as written and gives its wheel's SHA-256 on the line that
// names the wheel.
const UV_WITH_MOST = 8;
const UV_WITH_LEN_MOST = 128;
const UV_WITH_PIN = /^[A-Za-z0-9]([A-Za-z0-9._-]*[A-Za-z0-9])?==[0-9]+(\.[0-9]+)*((a|b|rc)[0-9]+)?(\.post[0-9]+)?(\.dev[0-9]+)?$/;
const pep503 = (name) => String(name).toLowerCase().replace(/[-_.]+/g, '-');
const pypiBase = (spec) => String(spec).split(/[\[<>=!~;@ ]/)[0];
function uvWithProblems(manifest, audit) {
  const install = manifest.install ?? {};
  const out = [];
  const pins = install.with;
  if (pins === undefined) return out;
  if (!Array.isArray(pins)) return ['install.with is not a list'];
  if (install.strategy !== 'uv') out.push(`install.with is for uv only, not ${install.strategy}`);
  if (manifest.built_in !== true || manifest.tier === 'custom') out.push('install.with is only for audited built-in packages Pill ships');
  if (pins.length === 0) out.push('install.with is empty: leave it out');
  if (pins.length > UV_WITH_MOST) return [...out, `install.with gives ${pins.length}: at most ${UV_WITH_MOST}`];
  const own = install.package_spec ? pep503(pypiBase(install.package_spec)) : null;
  const bounded = new Set((install.constraints ?? []).map((c) => pep503(pypiBase(c))));
  const seen = new Set();
  for (const pin of pins) {
    if (typeof pin !== 'string' || !pin) { out.push('install.with has an empty entry'); continue; }
    if (pin.length > UV_WITH_LEN_MOST) { out.push(`install.with has an entry of ${pin.length} bytes: at most ${UV_WITH_LEN_MOST}`); continue; }
    if (!UV_WITH_PIN.test(pin)) { out.push(`install.with ${JSON.stringify(pin)} is not a PyPI name pinned to one exact version (markdown==3.11.4)`); continue; }
    const [name, version] = pin.split('==');
    const key = pep503(name);
    if (key === own) out.push(`install.with ${JSON.stringify(pin)} names the package itself, which version already pins`);
    else if (bounded.has(key)) out.push(`install.with ${JSON.stringify(pin)} names a package install.constraints bounds`);
    else if (seen.has(key)) out.push(`install.with names ${JSON.stringify(name)} twice`);
    seen.add(key);
    if (audit === null || audit === undefined) continue;
    if (!audit.includes(pin)) out.push(`AUDIT.md does not say install.with ${pin} as written`);
    const wheel = `${name.toLowerCase().replace(/[-_.]+/g, '_')}-${version}-`;
    if (!audit.split('\n').some((line) => line.toLowerCase().includes(wheel) && /\b[0-9a-f]{64}\b/.test(line))) out.push(`AUDIT.md gives no SHA-256 beside the ${name} ${version} wheel (${wheel}*.whl)`);
  }
  return out;
}

// AUDIT.md is public: it says what was checked upstream and why, never how
// pill's own engineering process ran (its steps, reviews, waves, sandboxes,
// roles, record ids, internal wiki pages, people or machines). They were all
// scrubbed once and the wording crept back twice, so --offline holds it.
// Words are split by \s+, so a line wrap or a no-break space hides nothing.
const AUDIT_JARGON = [
  ['an engineering step', /\b(?:Steps?\s+[0-6]|Reviews?\s+[12])\b/gi],
  ['a wave or shard label', /\b[Ww]aves?\s+[A-Z0-9][A-Z0-9-]*\b|\b[Ss]hards?\s+[A-Z0-9][\w-]*/g],
  ['an internal machine or role', /\b(?:Home\s+Sandbox|boat\.dev|workhorses?)\b/gi],
  ['an internal coordinator', /\bHive\b/g],
  ['a Pill record id', /\b[a-z]{2,4}_01(?:[0-9A-HJKMNP-TV-Z]{6,}|[0-9]*[A-HJKMNP-TV-Z][0-9A-HJKMNP-TV-Z]*|(?=…|\.\.\.))|\bbx_[A-Za-z0-9]+/g],
  ['an internal board or release track', /\bwaves\/[\w-]+|\bredpill\b/gi],
  ['an internal board post', /(?<![\w/&])#\d{4,}\b/g],
  ['a person or machine', /\b(?:Abdullah|ardud|GMKtec)\b/gi],
  ['an internal wiki page', /(?<![\w./-])(?:architecture|engineering|marketing|ops)\/[\w-]+/g],
  ['an internal gate', /\b(?:Tier\s+[A-Z0-2]|Lane\s+[A-C]|Bridge\s+\d+|[Mm]erge\s+[Tt]rain|Gemini-[Ll]ed\s+[Gg]ate)\b/g],
  ['internal process wording', /\b(?:the\s+brief|task\s+brief|implementers?|rulings?\s+\d+|the\s+item|item\s+ask|locked\s+copy|catalog\s+spec)\b/gi],
  ['an internal spec reference', /\bopen\s+points?\s+\d+|\bthe\s+spec(?:'s)?\b|\bspecs?\s+\d/gi],
];
// Upstream's own words that read like the above, by folder: a match is exempt
// only when it lies wholly inside the phrase where the phrase stands. Each
// phrase must still be in that AUDIT.md, must still exempt a match there in
// context, and must not sit inside another phrase of the same folder (a
// stale, needless or nested entry fails).
const AUDIT_JARGON_ALLOWED = {
  blender: ['(README step 4,'], // upstream README's numbered steps
  comfyui: ['cut 1.32.0 (#1313)'], // upstream's own pull request, in its commit title
  edgartools: ['so the spec is `edgartools[ai]`'], // a PEP 508 requirement spec
  flighty: ['not the item in the flight menu'], // Flighty's own menu
  'run-cloud': ['follows the spec strictly'], // the OAuth metadata spec
  xero: ['"Connect with PKCE" step 1'], // Xero's developer docs
};
function auditJargonProblems(folder, audit, allowed = AUDIT_JARGON_ALLOWED) {
  if (typeof audit !== 'string') return [];
  const out = [];
  const phrases = Object.hasOwn(allowed, folder) ? allowed[folder] : [];
  let hits = AUDIT_JARGON.flatMap(([what, pattern]) => [...audit.matchAll(pattern)].map((m) => ({ what, m })));
  const inside = ({ m }, at, phrase) => m.index >= at && m.index + m[0].length <= at + phrase.length;
  for (const phrase of phrases) {
    const outer = phrases.find((other) => other !== phrase && other.includes(phrase));
    const spans = [];
    for (let at = audit.indexOf(phrase); phrase && at !== -1; at = audit.indexOf(phrase, at + 1)) spans.push(at);
    const exempt = (hit) => spans.some((at) => inside(hit, at, phrase));
    if (outer !== undefined) out.push(`AUDIT_JARGON_ALLOWED keeps ${JSON.stringify(phrase)} inside ${JSON.stringify(outer)}: keep one`);
    else if (!spans.length) out.push(`AUDIT_JARGON_ALLOWED keeps ${JSON.stringify(phrase)}, which AUDIT.md no longer says`);
    else if (!hits.some(exempt)) out.push(`AUDIT_JARGON_ALLOWED keeps ${JSON.stringify(phrase)}, which needs no exemption`);
    else hits = hits.filter((hit) => !exempt(hit));
  }
  for (const { what, m } of hits.sort((a, b) => a.m.index - b.m.index)) {
    const line = audit.slice(0, m.index).split('\n').length;
    out.push(`AUDIT.md line ${line} has ${what} (${JSON.stringify(m[0])}): say what was checked upstream, not how pill's review ran`);
  }
  return out;
}

// A vendor's telemetry SDK, by its exact package or call. Pill ships no
// telemetry (README rule 4), and the guard that holds it to that
// (crates/hub/tests/tools/telemetry.rs) passes over a manifest's own strings
// in the catalog files and the built app: one naming an SDK would hide that
// SDK's import there. So none may. The same list as that test's SDK_WORDS,
// word for word: --self-test and the test itself both hold them equal.
const TELEMETRY_SDK_WORDS = [
  '@posthog/ai',
  'posthog-js',
  'posthog-node',
  'posthog-rs',
  'posthog_rs',
  'posthog-react-native',
  'posthog.init(',
  'posthog.capture(',
  'posthog.identify(',
  '@sentry/browser',
  '@sentry/node',
  'mixpanel-browser',
  'mixpanel-node',
  'mixpanel.init(',
  'mixpanel.track(',
  '@amplitude/analytics-',
  '@datadog/browser-',
  '@statsig/js-client',
  'statsig-js',
  'statsig-node',
  'hotjar.initialize(',
  'gtag(',
];
// Every string the guard passes over: the folder's name and each string
// value, at any depth, in any case.
function telemetrySdkProblems(folder, manifest) {
  const out = [];
  const look = (value, at) => {
    if (typeof value === 'string') {
      const lower = value.toLowerCase();
      for (const word of TELEMETRY_SDK_WORDS) if (lower.includes(word)) out.push(`${at} names ${word}, a telemetry SDK's package or call: say it another way, or the telemetry guard would pass over that SDK in the app`);
    } else if (Array.isArray(value)) {
      value.forEach((v, i) => look(v, `${at}[${i}]`));
    } else if (value && typeof value === 'object') {
      for (const [key, v] of Object.entries(value)) look(v, at ? `${at}.${key}` : key);
    }
  };
  look(folder, 'the folder');
  look(manifest, '');
  return out;
}

// ------------------------------------------------ contract adapters (F3)

// `provides` and `adapters` (Foundations F3), as the Rust validator checks
// them (pill_plugin::integration::IntegrationManifest::check_adapters), rule
// for rule: both left out or the same contracts exactly, each a starter major
// (pill_proto::view_contracts::STARTER_CONTRACTS, duplicated here), each
// adapter's ops closed and runnable as its runtime runs. Kept in lockstep.
const TITLE_KIND = { type: 'text', most: 512 };
const WORK_STATES = ['open', 'in_progress', 'blocked', 'done'];
const SEVERITIES = ['critical', 'high', 'medium', 'low', 'info'];
const FINDING_STATES = ['new', 'triaged', 'accepted', 'resolved', 'false_positive'];
const INBOX_STATES = ['unread', 'read', 'archived'];
const cfield = (name, kind, nullable = false) => ({ name, kind, nullable });
const enumKind = (of) => ({ type: 'enum', of });
const kindOf = (type) => ({ type });
const LIST_OP = { name: 'list', reads: true, params: [] };
const writeOp = (name, params) => ({ name, reads: false, params });
const STARTER_CONTRACTS = [
  { contract: 'work.items@1', fields: [cfield('title', TITLE_KIND), cfield('state', enumKind(WORK_STATES))], ops: [LIST_OP, writeOp('set_state', [cfield('state', enumKind(WORK_STATES))])] },
  { contract: 'crm.pipeline@1', fields: [cfield('title', TITLE_KIND), cfield('stage_id', kindOf('opaque_ref')), cfield('amount_minor', kindOf('int_string'), true), cfield('currency', kindOf('currency'), true)], ops: [LIST_OP, writeOp('move', [cfield('stage_id', kindOf('opaque_ref'))])] },
  { contract: 'security.findings@1', fields: [cfield('title', TITLE_KIND), cfield('severity', enumKind(SEVERITIES)), cfield('state', enumKind(FINDING_STATES)), cfield('evidence_ref', kindOf('opaque_ref'), true)], ops: [LIST_OP, writeOp('triage', [cfield('state', enumKind(FINDING_STATES))])] },
  { contract: 'accounting.ledger@1', fields: [cfield('posted_on', kindOf('date')), cfield('account_ref', kindOf('opaque_ref')), cfield('amount_minor', kindOf('int_string')), cfield('currency', kindOf('currency'))], ops: [LIST_OP] },
  { contract: 'storage.table@1', fields: [cfield('cells', kindOf('cells'))], ops: [LIST_OP, writeOp('patch', [cfield('cells', kindOf('cells'))])] },
  { contract: 'storage.kv@1', fields: [cfield('key', { type: 'text', most: 128 }), cfield('value', kindOf('json'))], ops: [LIST_OP, writeOp('put', [cfield('key', { type: 'text', most: 128 }), cfield('value', kindOf('json'))])] },
  { contract: 'media.assets@1', fields: [cfield('title', TITLE_KIND), cfield('mime', kindOf('mime')), cfield('preview_ref', kindOf('opaque_ref'), true)], ops: [LIST_OP, writeOp('rename', [cfield('title', TITLE_KIND)])] },
  { contract: 'comms.inbox@1', fields: [cfield('subject', TITLE_KIND), cfield('received_at', kindOf('utc_time')), cfield('state', enumKind(INBOX_STATES))], ops: [LIST_OP, writeOp('mark_read', [cfield('read', kindOf('bool'))])] },
];
const ADAPTER_POINTER_MOST = 256;
const ADAPTER_ARGV_MOST = 48;
const ADAPTER_LITERAL_MOST = 4096;
const ADAPTER_VALUE_MAP_MOST = 64;
const VIEW_CONTRACT_ROW_MOST = 64 * 1024;
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/u;
const bytes = (s) => Buffer.byteLength(s, 'utf8');
// Every adapter length limit counts characters (Unicode code points), as the
// schema's maxLength and Rust's `chars().count()` do, never bytes.
const chars = (s) => [...s].length;
const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);

// view_contracts::date and clock.
function contractDate(t) {
  if (bytes(t) !== 10 || t[4] !== '-' || t[7] !== '-') return false;
  const num = (s) => (/^[0-9]+$/.test(s) ? Number(s) : null);
  const [y, m, d] = [num(t.slice(0, 4)), num(t.slice(5, 7)), num(t.slice(8))];
  return y !== null && m !== null && d !== null && m >= 1 && m <= 12 && d >= 1 && d <= 31;
}
function contractClock(t) {
  if (t.length !== 8 || t[2] !== ':' || t[5] !== ':') return false;
  const num = (s) => (/^[0-9]+$/.test(s) ? Number(s) : null);
  const [h, m, s] = [num(t.slice(0, 2)), num(t.slice(3, 5)), num(t.slice(6))];
  return h !== null && m !== null && s !== null && h < 24 && m < 60 && s < 60;
}

// FieldKind::check: why `value` is not of this shape, or null.
function fieldKindProblem(kind, value) {
  const text = typeof value === 'string' ? value : null;
  const needText = () => 'is not text';
  switch (kind.type) {
    case 'text':
      if (text === null) return needText();
      return !text.length || [...text].length > kind.most || CONTROL.test(text) ? `is 1 to ${kind.most} characters, no control character` : null;
    case 'enum':
      if (text === null) return needText();
      return kind.of.includes(text) ? null : `is one of ${kind.of.join(', ')}`;
    case 'int_string': {
      if (text === null) return needText();
      const digits = text.startsWith('-') ? text.slice(1) : text;
      return !digits.length || digits.length > 18 || !/^[0-9]+$/.test(digits) || (digits.length > 1 && digits.startsWith('0')) || text === '-0' ? 'is a whole number as text, e.g. "-1250"' : null;
    }
    case 'date':
      if (text === null) return needText();
      return contractDate(text) ? null : 'is a date, `YYYY-MM-DD`';
    case 'utc_time':
      if (text === null) return needText();
      return bytes(text) === 20 && contractDate(text.slice(0, 10)) && text[10] === 'T' && text.endsWith('Z') && contractClock(text.slice(11, 19)) ? null : 'is a UTC time, `YYYY-MM-DDTHH:MM:SSZ`';
    case 'currency':
      if (text === null) return needText();
      return /^[A-Z]{3}$/.test(text) ? null : 'is an ISO 4217 currency code, e.g. `EUR`';
    case 'mime': {
      if (text === null) return needText();
      const at = text.indexOf('/');
      const part = (p) => p.length > 0 && p.length <= 64 && /^[a-z0-9+.-]+$/.test(p);
      return at >= 0 && part(text.slice(0, at)) && part(text.slice(at + 1)) ? null : 'is a media type, `type/subtype`';
    }
    case 'opaque_ref':
      if (text === null) return needText();
      return /^[A-Za-z0-9._:/-]{1,256}$/.test(text) ? null : 'is an opaque reference, 1 to 256 of `A-Za-z0-9._:/-`';
    case 'cells': {
      if (!isObject(value)) return 'is an object of named cells';
      const cells = Object.entries(value);
      if (cells.length > 64) return 'holds at most 64 cells';
      for (const [name, cell] of cells) {
        if (!/^[a-z][a-z0-9_]{0,31}$/.test(name)) return `names a cell \`${name}\`: lowercase letters, digits and \`_\`, at most 32`;
        const fine = cell === null || typeof cell === 'boolean' || typeof cell === 'number' || (typeof cell === 'string' && bytes(cell) <= 4096);
        if (!fine) return `cell \`${name}\` is text up to 4 KiB, a number, a boolean or null`;
      }
      return null;
    }
    case 'json':
      return bytes(JSON.stringify(value)) > VIEW_CONTRACT_ROW_MOST ? `is at most ${VIEW_CONTRACT_ROW_MOST / 1024} KiB of JSON` : null;
    case 'bool':
      return typeof value === 'boolean' ? null : 'is true or false';
    default:
      return `is of an unknown kind ${kind.type}`;
  }
}

// AdapterConflictMatch::check: how a write's provider says its own
// compare-and-set was lost, every matcher closed and bounded (F3
// follow-up). Kept in lockstep with the Rust validator.
const ADAPTER_CONFLICT_MOST = 8;
const ADAPTER_CONFLICT_TEXT_MOST = 128;
function checkConflict(at, c, cli, err) {
  const field = `${at}.conflict`;
  if (!isObject(c)) return; // the schema refuses it
  const list = (k) => (Array.isArray(c[k]) ? c[k] : []);
  const exits = list('exit_codes');
  const codes = list('error_codes');
  const texts = list('text_contains');
  const values = list('json_values');
  const pointer = c.json_pointer ?? null;
  if (!exits.length && !codes.length && !texts.length && pointer === null) err(`${field} names at least one of \`exit_codes\`, \`error_codes\`, \`text_contains\` or \`json_pointer\``);
  if (exits.length) {
    if (!cli) err(`${field}.exit_codes are a CLI op's alone`);
    if (exits.length > ADAPTER_CONFLICT_MOST || exits.includes(0) || new Set(exits).size !== exits.length) err(`${field}.exit_codes are 1 to ${ADAPTER_CONFLICT_MOST} non-zero exit codes, none twice`);
  }
  if (codes.length) {
    if (cli) err(`${field}.error_codes are an MCP op's alone`);
    if (codes.length > ADAPTER_CONFLICT_MOST || new Set(codes).size !== codes.length) err(`${field}.error_codes are at most ${ADAPTER_CONFLICT_MOST}, none twice`);
  }
  const wordOk = (w) => typeof w === 'string' && w.length > 0 && chars(w) <= ADAPTER_CONFLICT_TEXT_MOST && !CONTROL.test(w);
  if (texts.length > ADAPTER_CONFLICT_MOST || !texts.every(wordOk)) err(`${field}.text_contains is at most ${ADAPTER_CONFLICT_MOST} words of 1 to ${ADAPTER_CONFLICT_TEXT_MOST} characters, no control character`);
  if (pointer !== null && values.length) {
    if (pointer === '' || !adapterPointerOk(pointer, false)) err(`${field}.json_pointer \`${pointer}\` is no JSON pointer an adapter may name`);
    if (values.length > ADAPTER_CONFLICT_MOST || !values.every(wordOk)) err(`${field}.json_values is 1 to ${ADAPTER_CONFLICT_MOST} values of 1 to ${ADAPTER_CONFLICT_TEXT_MOST} characters, no control character`);
  } else if (pointer !== null || values.length) err(`${field}.json_pointer and json_values go together`);
}

// adapter_pointer_ok: `""` or `/`-led tokens, `~0`/`~1` escapes alone, no
// control character, at most 256 characters; `*` tokens only where `wildcard`.
function adapterPointerOk(pointer, wildcard) {
  if (typeof pointer !== 'string' || chars(pointer) > ADAPTER_POINTER_MOST || CONTROL.test(pointer)) return false;
  if (pointer === '') return true;
  if (!pointer.startsWith('/')) return false;
  return pointer.slice(1).split('/').every((token) => !/~(?![01])/.test(token) && (wildcard || token !== '*'));
}

function isSemver(text) {
  const parts = String(text).split('.');
  return parts.length === 3 && parts.every((p) => p.length > 0 && chars(p) <= 9 && /^[0-9]+$/.test(p) && (p.length === 1 || !p.startsWith('0')));
}

// input_encodings: the encodings an input pointer of `op` takes, or null
// when it names no input of that op.
function inputEncodings(op, pointer) {
  if (typeof pointer !== 'string' || !pointer.startsWith('/')) return null;
  const name = pointer.slice(1);
  if (op.reads) return name === 'limit' ? ['int'] : null;
  if (name === 'id') return ['id'];
  if (name === 'expected_rev') return ['cursor'];
  const param = op.params.find((p) => p.name === name);
  if (!param) return null;
  switch (param.kind.type) {
    case 'enum': return ['enum'];
    case 'bool': return ['bool'];
    case 'text': return ['text'];
    case 'int_string': return ['int'];
    case 'opaque_ref': return ['id', 'cursor'];
    case 'date': case 'utc_time': case 'currency': case 'mime': return ['cursor', 'text'];
    default: return ['json'];
  }
}

function checkArgRef(field, op, arg, cli, err) {
  const allowed = inputEncodings(op, arg.arg);
  if (!allowed) {
    err(`${field}.arg \`${arg.arg}\` is no input of \`${op.name}\`: ${op.reads ? '`/limit`' : `\`/id\`, \`/expected_rev\` or one of its params (${op.params.map((p) => `\`/${p.name}\``).join(', ')})`}`);
    return;
  }
  if (!allowed.includes(arg.as)) err(`${field}.as \`${arg.as}\` does not fit \`${arg.arg}\``);
  if (cli && arg.as === 'json') err(`${field}: a CLI word never takes \`json\``);
  if (arg.prefix !== undefined && arg.prefix !== null) {
    const prefix = arg.prefix;
    if (!cli) err(`${field}.prefix is for a CLI word alone`);
    const fine = typeof prefix === 'string' && prefix.length > 0 && chars(prefix) <= 32 && /^[A-Za-z0-9_.:=-]+$/.test(prefix) && (!prefix.startsWith('-') || prefix.endsWith('='));
    if (!fine) err(`${field}.prefix \`${prefix}\` is 1 to 32 of \`A-Za-z0-9_.:=-\`, and a flag's (\`--state=\`) ends in \`=\``);
  }
  const map = Object.entries(arg.map ?? {});
  if (map.length) {
    const param = op.params.find((p) => `/${p.name}` === arg.arg);
    if (arg.as !== 'enum' || param?.kind.type !== 'enum') {
      err(`${field}.map is for an \`enum\` input alone`);
      return;
    }
    if (map.length > ADAPTER_VALUE_MAP_MOST) err(`${field}.map names at most ${ADAPTER_VALUE_MAP_MOST}`);
    const prefixed = arg.prefix !== undefined && arg.prefix !== null;
    for (const [from, to] of map) {
      if (!param.kind.of.includes(from)) err(`${field}.map names \`${from}\`, no word of \`${arg.arg}\``);
      if (typeof to !== 'string' || !to.length || chars(to) > 128 || CONTROL.test(to) || (!prefixed && to.startsWith('-'))) err(`${field}.map[${from}] is 1 to 128 characters, no control character, never a flag`);
    }
  }
}

function checkProjection(field, spec, list, result, err) {
  const r = isObject(result) ? result : {};
  for (const [name, wildcard] of [['items', true], ['next', false], ['id', false], ['rev', false]]) {
    if (r[name] !== undefined && r[name] !== null && !adapterPointerOk(r[name], wildcard)) err(`${field}.${name} \`${r[name]}\` is no JSON pointer an adapter may name`);
  }
  const has = (name) => r[name] !== undefined && r[name] !== null;
  if (list) {
    if (!has('items')) err(`${field}.items names where \`list\`'s rows are`);
    if (!has('id')) err(`${field}.id names each row's id`);
  } else if (has('items') || has('next')) err(`${field}: a write gives one row, never \`items\` or \`next\``);
  const fields = isObject(r.fields) ? r.fields : {};
  for (const [name, projection] of Object.entries(fields)) {
    const at = `${field}.fields.${name}`;
    const f = spec.fields.find((x) => x.name === name);
    if (!f) {
      err(`${at} is no field of ${spec.contract}`);
      continue;
    }
    const mapped = isObject(projection) ? projection : null;
    const pointer = mapped ? mapped.pointer : projection;
    if (pointer !== undefined && pointer !== null && !adapterPointerOk(pointer, false)) err(`${at} \`${pointer}\` is no JSON pointer an adapter may name`);
    if (!mapped) continue;
    // `default: null` is given (a nullable field's, else refused), as
    // check_projection's `Some(Value::Null) if f.nullable` arm means it.
    const hasDefault = Object.hasOwn(mapped, 'default');
    if ((mapped.pointer === undefined || mapped.pointer === null) && !hasDefault) err(`${at} names a \`pointer\`, a \`default\` or both`);
    const valueMap = Object.entries(isObject(mapped.value_map) ? mapped.value_map : {});
    if (valueMap.length > ADAPTER_VALUE_MAP_MOST) err(`${at}.value_map names at most ${ADAPTER_VALUE_MAP_MOST}`);
    for (const [from, to] of valueMap) {
      if (!from.length || chars(from) > 128) err(`${at}.value_map has a key of 1 to 128 characters`);
      const why = fieldKindProblem(f.kind, to);
      if (why) err(`${at}.value_map[${from}] ${why}`);
    }
    if (hasDefault && !(mapped.default === null && f.nullable)) {
      const why = fieldKindProblem(f.kind, mapped.default);
      if (why) err(`${at}.default ${why}`);
    }
  }
  if (list) for (const f of spec.fields.filter((x) => !x.nullable)) if (!Object.hasOwn(fields, f.name)) err(`${field}.fields names \`${f.name}\`: ${spec.contract} requires it of every row`);
}

// pill_proto::integrations_exec::matches: whether `words` ([word, role])
// run `prefix`, any case, flags and any number of their values skipped.
function runsPrefix(prefix, words) {
  const m = prefix.length;
  if (!m) return true;
  const plain = new Array(m).fill(false);
  const afterFlag = new Array(m).fill(false);
  plain[0] = true;
  const close = () => {
    for (let k = 0; k < m; k++) {
      plain[k] ||= afterFlag[k];
      afterFlag[k] = false;
    }
  };
  const same = (a, b) => a.toLowerCase() === b.toLowerCase();
  for (let j = 0; j < words.length; j++) {
    const [token, role] = words[j];
    if (role === 'caller' && j > 0 && words[j - 1][1] !== 'caller') close();
    if (role === 'fixed') {
      close();
      continue;
    }
    if (token === '' || token === '-') continue;
    if (token.startsWith('-') && token.length > 1) {
      for (let k = 0; k < m; k++) {
        afterFlag[k] ||= plain[k];
        plain[k] = false;
      }
      continue;
    }
    for (let k = m - 1; k >= 0; k--) {
      if ((plain[k] || afterFlag[k]) && same(token, prefix[k])) {
        if (k + 1 === m) return true;
        plain[k + 1] = true;
      }
      plain[k] = false;
    }
    if (!plain.some(Boolean) && !afterFlag.some(Boolean)) return false;
  }
  return false;
}

// runner::check_blocked_subcommands: whether `caller` (after
// `runtime.args`) runs one of `runtime.blocked_subcommands`.
function runsBlocked(m, caller) {
  const args = m.runtime?.args ?? [];
  const interpreted = programNames(m.runtime?.command ?? '').some((n) => INTERPRETERS.has(n));
  const pinned = !interpreted ? 0 : args[0]?.startsWith('./') ? 1 : args[0] === '-m' ? Math.min(args.length, 2) : 0;
  const words = [...args.slice(0, pinned).map((w) => [w, 'fixed']), ...args.slice(pinned).map((w) => [w, 'manifest']), ...caller.map((w) => [w, 'caller'])];
  return (m.runtime?.blocked_subcommands ?? []).some((prefix) => prefix.length > 0 && runsPrefix(prefix, words));
}
const INTERPRETERS = new Set(['node', 'nodejs', 'python', 'pypy', 'perl', 'ruby', 'irb', 'php', 'deno', 'bun', 'lua', 'luajit', 'tclsh', 'wish', 'rscript', 'java', 'awk', 'gawk', 'mawk', 'nawk', 'julia', 'elixir', 'escript', 'guile', 'racket', 'ocaml', 'swift', 'groovy', 'dotnet']);

// IntegrationRuntime::tier_allows: a level with a list runs only a vector
// whose first word is no flag and that starts with one of it, word for word.
function tierAllows(m, tier, caller) {
  const allowed = m.runtime?.tier_subcommands?.[tier];
  if (!Array.isArray(allowed)) return true;
  if (!caller.length || caller[0].startsWith('-')) return false;
  return allowed.some((prefix) => prefix.length > 0 && prefix.length <= caller.length && prefix.every((w, i) => w === caller[i]));
}

function checkAdapters(m, err) {
  const provides = Array.isArray(m.provides) ? m.provides : [];
  const adapters = isObject(m.adapters) ? m.adapters : {};
  if (new Set(provides).size !== provides.length) err('provides lists an entry twice');
  const provided = new Set(provides);
  const adapted = new Set(Object.keys(adapters));
  for (const missing of [...provided].filter((c) => !adapted.has(c)).sort()) err(`provides names \`${missing}\` but adapters has no \`${missing}\``);
  for (const orphan of [...adapted].filter((c) => !provided.has(c)).sort()) err(`adapters has \`${orphan}\` but provides does not name it`);
  const mode = m.runtime?.mode;
  for (const [contract, adapter] of Object.entries(adapters).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) {
    const field = `adapters.${contract}`;
    const spec = STARTER_CONTRACTS.find((s) => s.contract === contract);
    if (!spec) {
      err(`${field}: \`${contract}\` is no contract this hub serves (${STARTER_CONTRACTS.map((s) => s.contract).join(', ')})`);
      continue;
    }
    if (!isObject(adapter)) continue; // the schema refuses it
    if (!isSemver(adapter.version)) err(`${field}.version \`${adapter.version}\` is \`MAJOR.MINOR.PATCH\``);
    const write = spec.ops.find((op) => !op.reads);
    const ops = isObject(adapter.ops) ? adapter.ops : {};
    if (adapter.mode === 'read_write' && !write) err(`${field}.mode is read_only: ${contract} has no write`);
    if (!Object.hasOwn(ops, 'list')) err(`${field}.ops has \`list\``);
    for (const name of Object.keys(ops)) {
      const op = spec.ops.find((o) => o.name === name);
      if (!op) err(`${field}.ops.${name} is no op of ${contract}`);
      else if (!op.reads && adapter.mode === 'read_only') err(`${field}.ops.${name}: a read_only adapter has no write`);
    }
    if (adapter.mode === 'read_write' && write && !Object.hasOwn(ops, write.name)) err(`${field}.ops has \`${write.name}\`: a read_write adapter writes`);
    if (adapter.refresh !== undefined && adapter.refresh !== null) {
      const refresh = isObject(adapter.refresh) ? adapter.refresh : {};
      if ((refresh.stream ?? null) === null && (refresh.poll ?? null) === null) err(`${field}.refresh names a \`stream\`, a \`poll\` or both`);
      for (const want of ['stream', 'poll']) {
        const id = refresh[want];
        if (id === undefined || id === null) continue;
        const t = (m.triggers ?? []).find((x) => x.id === id);
        if (!t) err(`${field}.refresh.${want} \`${id}\` is no trigger of this integration`);
        else if (t.subscription_only) err(`${field}.refresh.${want} \`${id}\` is only for a live subscription`);
        else if (t.kind !== want && !(want === 'poll' && t.kind === 'mcp_poll')) err(`${field}.refresh.${want} \`${id}\` is a ${t.kind} trigger`);
      }
    }
    for (const [name, op] of Object.entries(ops)) {
      const contractOp = spec.ops.find((o) => o.name === name);
      if (!contractOp || !isObject(op)) continue;
      const at = `${field}.ops.${name}`;
      if (contractOp.reads && (op.requires_ask === true || (op.effect_override !== undefined && op.effect_override !== null))) err(`${at}: \`list\` only reads: no \`effect_override\` or \`requires_ask\``);
      // Every input it reads, by pointer, whatever runs it (input_pointers).
      const argRefOf = (v) => (isObject(v) && Object.hasOwn(v, 'arg') && Object.hasOwn(v, 'as') && Object.keys(v).every((k) => ['arg', 'as', 'prefix', 'map'].includes(k)) ? v : null);
      const inputs = (op.kind === 'cli' ? (Array.isArray(op.argv) ? op.argv : []).filter(isObject) : Object.values(isObject(op.args) ? op.args : {}).filter(argRefOf)).map((a) => a.arg);
      if (op.conflict !== undefined && op.conflict !== null) {
        if (contractOp.reads) err(`${at}.conflict: \`list\` only reads, and has no compare-and-set to lose`);
        else if (!inputs.includes('/expected_rev')) err(`${at}.conflict: a write says a lost compare-and-set only where it passes \`/expected_rev\``);
        checkConflict(at, op.conflict, op.kind === 'cli', err);
      }
      if (op.kind === 'cli' && mode === 'cli') {
        const argv = Array.isArray(op.argv) ? op.argv : [];
        if (!argv.length || argv.length > ADAPTER_ARGV_MOST) err(`${at}.argv is 1 to ${ADAPTER_ARGV_MOST} words`);
        if (typeof argv[0] !== 'string') err(`${at}.argv starts with a fixed word (its subcommand)`);
        const words = [];
        argv.forEach((token, i) => {
          if (typeof token === 'string') {
            if (!token.length || chars(token) > ADAPTER_LITERAL_MOST || CONTROL.test(token)) err(`${at}.argv[${i}] is 1 to ${ADAPTER_LITERAL_MOST} characters, no control character`);
            words.push(token);
          } else if (isObject(token)) {
            checkArgRef(`${at}.argv[${i}]`, contractOp, token, true, err);
            words.push('x');
          }
        });
        // Runnable at the least tier it needs: a read at read-only, a
        // write at standard.
        const tier = contractOp.reads ? 'read_only' : 'standard';
        const offered = m.runtime?.capability_tiers ?? [];
        if (offered.length && !offered.includes(tier)) err(`${at}: the runtime offers no ${tier} level for it`);
        else if (!tierAllows(m, tier, words)) err(`${at}.argv is not allowed at ${tier} (\`runtime.tier_subcommands\`)`);
        if (runsBlocked(m, words)) err(`${at}.argv runs a blocked subcommand`);
      } else if (op.kind === 'mcp' && (mode === 'stdio_mcp' || mode === 'remote_mcp')) {
        const known = op.server === 'default' || (mode === 'remote_mcp' && (m.runtime?.remote_mcp_servers ?? []).some((s) => s.id === op.server));
        if (!known) err(`${at}.server \`${op.server}\` is \`default\` or one of \`runtime.remote_mcp_servers\``);
        if (typeof op.tool !== 'string' || !/^[A-Za-z0-9_.-]{1,64}$/.test(op.tool)) err(`${at}.tool \`${op.tool}\` is 1 to 64 of \`A-Za-z0-9_.-\``);
        const pin = op.tool_schema_sha256;
        if (pin === undefined || pin === null) err(`${at}.tool_schema_sha256 pins the tool's input schema: a tool whose schema drifts is never called`);
        else if (typeof pin !== 'string' || !/^sha256:[0-9a-f]{64}$/.test(pin)) err(`${at}.tool_schema_sha256 \`${pin}\` is \`sha256:\` and 64 lowercase hex`);
        for (const [key, value] of Object.entries(isObject(op.args) ? op.args : {})) {
          if (!/^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(key)) err(`${at}.args.${key} is no argument name`);
          // Untagged as Rust reads it: an object that is an ArgRef (`arg`
          // and `as`, nothing else), else a literal.
          if (argRefOf(value)) checkArgRef(`${at}.args.${key}`, contractOp, value, false, err);
          else if (value !== null && typeof value === 'object') err(`${at}.args.${key} is a scalar or one input`);
          else if (typeof value === 'string' && (chars(value) > ADAPTER_LITERAL_MOST || CONTROL.test(value))) err(`${at}.args.${key} is at most ${ADAPTER_LITERAL_MOST} characters, no control character`);
        }
      } else if (op.kind === 'cli') err(`${at} is \`cli\`, but the runtime is no program run once per call`);
      else if (op.kind === 'mcp') err(`${at} is \`mcp\`, but the runtime is no MCP server`);
      // Every input a write takes reaches the provider: none is dropped
      // silently.
      if (!contractOp.reads) {
        for (const needed of ['/id', ...contractOp.params.map((p) => `/${p.name}`)]) if (!inputs.includes(needed)) err(`${at} never passes \`${needed}\`: every input of \`${name}\` reaches the provider`);
      }
      checkProjection(`${at}.result`, spec, contractOp.reads, op.result, err);
    }
  }
}

// ------------------------------------------------------ triggers, or why none

const TRIGGERS_NONE_REASONS = ['stateless_local_tool', 'reference_lookup', 'write_only_action', 'no_upstream_read_api', 'sensitive_or_owner_opt_out'];

/** Where a manifest stands on triggers: it declares some, says it has none on purpose, or has not said. */
function triggerStand(m) {
  if (m?.triggers?.length) return 'declared';
  return m?.triggers_policy === 'none' ? 'none' : 'unsaid';
}

// The built-ins still waiting on a trigger, sorted: each was looked at, and its AUDIT.md says under "## Triggers" what it
// waits for (a run confined to public hosts, or a signed-in tools/list and one answer). This list only shrinks: a new
// built-in says where it stands in its manifest, and one that has since said, or is gone, comes off.
const PENDING_TRIGGER_ALLOWLIST = [
  'amazon-sp', 'amplitude', 'asana', 'ashby', 'attio', 'box', 'brex', 'buffer', 'cal-com', 'canny', 'close-crm',
  'confluence', 'datadog', 'docker', 'dovetail', 'dropbox', 'elevenlabs', 'fastmail', 'fathom', 'fireflies',
  'frame-io', 'front', 'gcp', 'granola', 'gusto', 'helm', 'help-scout', 'hibob', 'honeycomb', 'hospitable',
  'hubspot', 'incident-io', 'klaviyo', 'kubectl', 'launchdarkly', 'mercury', 'microsoft-sentinel', 'miro',
  'mixpanel', 'mlflow', 'monarch', 'paypal', 'pendo', 'posthog', 'productboard', 'proxmox', 'pylon', 'readwise',
  'remote-com', 'runway', 'shiphero', 'shippo', 'splunk', 'statsig', 'transistor', 'typefully', 'vanta', 'webflow',
  'workable', 'xero', 'zoho-books', 'zoho-crm', 'zoho-desk', 'zoho-mail', 'zoho-projects', 'zoho-workdrive', 'zoom',
];

/** What is wrong with one built-in's silence on triggers, or with its place on the pending list. */
function pendingTriggerProblems(folder, manifest, audit, pending = PENDING_TRIGGER_ALLOWLIST) {
  const stand = triggerStand(manifest);
  const listed = pending.includes(folder);
  if (stand !== 'unsaid') return listed ? [`it now ${stand === 'declared' ? 'declares triggers' : 'says triggers_policy "none"'}: remove ${folder} from PENDING_TRIGGER_ALLOWLIST`] : [];
  if (!listed) return ['it says nothing of triggers: declare triggers or triggers_policy "none" with triggers_none_reason'];
  return /^## Triggers[ \t]*\r?$/m.test(audit ?? '') ? [] : ['it is in PENDING_TRIGGER_ALLOWLIST, and its AUDIT.md has no "## Triggers" heading that says what it waits for'];
}

/** An invalid entry for each pending folder that is no built-in any more, so every report and the exit code hold it. */
function gonePendingEntries(folders, pending = PENDING_TRIGGER_ALLOWLIST) {
  return pending.filter((folder) => !folders.includes(folder)).map((folder) => ({ folder, manifest: {}, errors: [`there is no such built-in: remove ${folder} from PENDING_TRIGGER_ALLOWLIST`], warnings: [] }));
}

// `triggers_policy` says what `triggers` does (the Rust validator's `check_triggers_policy`). One that says nothing is
// `pendingTriggerProblems`' to judge.
function triggersPolicyProblems(m) {
  const out = [];
  const { triggers_policy: policy, triggers_none_reason: reason } = m;
  const some = Boolean(m.triggers?.length);
  if (policy === 'enabled' && !some) out.push('triggers_policy is "enabled", and it declares no triggers');
  if (policy === 'none' && some) out.push('triggers_policy is "none", and it declares triggers');
  if (policy === 'none' && !TRIGGERS_NONE_REASONS.includes(reason)) out.push(`triggers_policy "none" needs triggers_none_reason: one of ${TRIGGERS_NONE_REASONS.join(', ')}`);
  if (policy !== 'none' && reason !== undefined) out.push('triggers_none_reason goes with triggers_policy "none" alone');
  return out;
}

// A tool's name that says it changes something, or runs what it is given (the Rust validator's `writes_by_name`, word for
// word: crates/plugin/src/integration.rs). `TOOL_EITHER` counts only where the name does not begin with a word that reads.
const TOOL_READS = new Set(['get', 'list', 'read', 'search', 'find', 'show', 'describe', 'fetch', 'query', 'count', 'check', 'view', 'poll', 'browse', 'lookup', 'retrieve', 'export', 'summarize', 'inspect', 'monitor', 'watch', 'diff', 'compare', 'whoami']);
const TOOL_WRITES = new Set(['send', 'create', 'update', 'delete', 'remove', 'write', 'patch', 'put', 'exec', 'execute', 'mutate', 'mutation', 'insert', 'upsert', 'upload', 'publish', 'deploy', 'invite', 'destroy', 'drop', 'purge', 'grant', 'revoke', 'approve', 'reject', 'pay', 'refund', 'transfer', 'acknowledge', 'escalate', 'resolve', 'rename', 'terminate', 'overwrite']);
const TOOL_EITHER = new Set(['post', 'run', 'edit', 'set', 'add', 'mark', 'start', 'stop', 'cancel', 'close', 'open', 'reply', 'forward', 'archive', 'unarchive', 'move', 'copy', 'join', 'leave', 'pin', 'unpin', 'merge', 'submit', 'trigger', 'enable', 'disable', 'subscribe', 'unsubscribe', 'book', 'order', 'buy', 'call', 'restart', 'reset', 'apply', 'import']);

function writesByName(tool) {
  const words = tool.replace(/([a-z0-9])([A-Z])/g, '$1_$2').toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
  const reads = TOOL_READS.has(words[0]);
  return words.some((w) => TOOL_WRITES.has(w) || (!reads && TOOL_EITHER.has(w)));
}

// Tools whose name `writesByName` takes for a write and that only read, each by its built-in's own id and its exact name,
// as that built-in's AUDIT.md read them: a noun ("upload status"), or a report that is run. One is added once its source
// or its documentation was read, never for its name; the server's own listing is still held to it at every session
// (`check_polled_tool`).
const AUDITED_READS = new Map([
  ['dev.pill.google-analytics', new Set(['run_realtime_report'])],
  ['dev.pill.riverside', new Set(['social_get_upload_status'])],
]);

// The two queries a Shopify trigger may ask, word for word, as its AUDIT.md (Triggers) proved them: the newest page, with
// nothing filled in, no search string and nothing of who bought. A change to either is a change here too.
const SHOPIFY_QUERIES = ['CREATED_AT', 'UPDATED_AT'].map((key) => `query PillOrders($n: Int!) { orders(first: $n, sortKey: ${key}, reverse: true) { nodes { id name createdAt updatedAt cancelledAt test displayFinancialStatus displayFulfillmentStatus currentTotalPriceSet { shopMoney { amount currencyCode } } } } }`);

function shopifyTriggerProblems(t) {
  const out = [];
  const query = t.command_args?.[5];
  if (t.kind !== 'poll' || !deepEqual(t.command_args, ['store', 'execute', '--json', '--no-input', '--query', query, '--variables', '{json:variables}'])) out.push('runs store execute --json --no-input --query <query> --variables {json:variables} and nothing else');
  if (!SHOPIFY_QUERIES.includes(query)) out.push('asks one of the two audited queries, word for word');
  if (!deepEqual(t.json_args, { variables: { n: 50 } }) || Object.keys(t.params ?? {}).length || t.cursor_start !== undefined) out.push('fills nothing in: its variables are {"n":50}, with no cursor and no parameter');
  if (t.items_path !== 'data.orders.nodes' || t.order !== 'newest_first' || !t.dedupe_key || !t.field_allowlist?.length) out.push('reads the newest_first page at data.orders.nodes, told apart by dedupe_key, with a field_allowlist');
  return out;
}

const TOOL_FIELDS = ['tool_name', 'server_id', 'tool_args', 'empty_text_match', 'error_text_match', 'error_field', 'text_format'];

/** Every text in a trigger's `tool_args`, however deep; `names` gathers the arguments' own names. */
function toolTexts(value, names = [], out = []) {
  if (typeof value === 'string') out.push(value);
  else if (Array.isArray(value)) for (const item of value) toolTexts(item, names, out);
  else if (isObject(value)) for (const [name, item] of Object.entries(value)) { names.push(name); toolTexts(item, names, out); }
  return out;
}

/** What a word or a text fills, in order: `{ how, name }`, `name` undefined for the cursor (`{cursor}`, `{quoted:cursor}`). */
function filledIn(text) {
  return [...text.matchAll(/\{cursor\}|\{(param|quoted|sql|json):([^}]*)\}/g)].map(([, how, name]) => {
    if (!how || (name === 'cursor' && (how === 'quoted' || how === 'sql'))) return { how: how ?? 'cursor', name: undefined };
    return { how, name };
  });
}

// Why a text that fills a value within a query (`{quoted:...}`, `{sql:...}`) could let one add to it, or null (the Rust
// validator's `query_problem`, rule for rule). `strings`: the parameters that are text of any kind.
function queryProblem(text, strings) {
  const pieces = [];
  let from = 0;
  for (const hit of text.matchAll(/\{cursor\}|\{(param|quoted|sql|json):([^}]*)\}/g)) {
    if (hit.index > from) pieces.push({ text: text.slice(from, hit.index) });
    const cursor = !hit[1] || (hit[2] === 'cursor' && (hit[1] === 'quoted' || hit[1] === 'sql'));
    pieces.push({ how: hit[1] ?? 'cursor', cursor, name: hit[2] });
    from = hit.index + hit[0].length;
  }
  if (from < text.length) pieces.push({ text: text.slice(from) });
  const literal = (piece) => piece.how === 'quoted' || piece.how === 'sql';
  if (!pieces.some(literal)) return null;
  const written = pieces.filter((piece) => piece.text !== undefined).map((piece) => piece.text).join(' ');
  if (['"""', "'''", '```', '/*'].some((mark) => written.includes(mark)) || /\$[\p{L}\p{N}_]*\$/u.test(written)) return 'fills a value in a query that holds a block string, a $$ string or a /* comment: write it without';
  const COMMENTED = 'has a quote or a value in a line comment (#, // or --), which not every query language reads as one: write it without';
  // The quote it is within, and whether a line comment began and its line has not ended.
  let open = null;
  let comment = false;
  for (const [n, piece] of pieces.entries()) {
    if (piece.text !== undefined) {
      let escaped = false;
      let last = ' ';
      for (const c of piece.text) {
        const quote = '"\'`'.includes(c);
        if (comment) {
          if (quote) return COMMENTED;
          comment = c !== '\n';
        } else if (open !== null) {
          if (c === open) {
            if (escaped) return 'has a backslash before a quote in a string, which query languages read apart: write it another way';
            open = null;
          }
          escaped = c === '\\' && !escaped;
        } else if (quote) {
          open = c;
          escaped = false;
        } else comment = c === '#' || ((c === '/' || c === '-') && last === c);
        last = c;
      }
    } else if (literal(piece)) {
      if (comment) return COMMENTED;
      const [before, after] = [pieces[n - 1], pieces[n + 1]];
      const touches = (before && (before.text === undefined || /[\p{L}\p{N}"'`\\@_]$/u.test(before.text))) || (after && (after.text === undefined || /^["'`\\]/.test(after.text)));
      if (touches || open !== null) return 'puts quotes around {quoted:...} or {sql:...}, which bring their own';
    } else if (piece.cursor) return 'puts {cursor} into a query as it is: write {quoted:cursor} or {sql:cursor}';
    else if (piece.how === 'param' && strings.has(piece.name)) return 'puts a text parameter into a query as it is: write {quoted:<name>} or {sql:<name>}';
  }
  return null;
}

const readsCursor = (text) => filledIn(text).some((hit) => hit.name === undefined);

// How a trigger's answer is read and kept, and what fills a query or a JSON argument (the Rust validator's
// `check_trigger_how`): each only where it says something, and `field_allowlist` names every field the trigger reads.
function triggerHowProblems(m) {
  const out = [];
  for (const t of m.triggers ?? []) {
    const at = `trigger ${t.id}`;
    const diff = Boolean(t.diff_fields?.length);
    const codes = t.accepted_exit_codes ?? [];
    for (const field of ['accepted_exit_codes', 'empty_stdout', 'json_args']) if (t[field] !== undefined && t.kind !== 'poll') out.push(`${at}: ${field} is a poll trigger's alone`);
    if (codes.length > 8 || new Set(codes).size !== codes.length || !codes.every((code) => Number.isInteger(code) && code >= 1 && code <= 255)) out.push(`${at}: accepted_exit_codes are at most 8 codes of 1 to 255, each once`);
    if (codes.includes(t.empty_exit?.code)) out.push(`${at}: one code is both empty_exit's and among accepted_exit_codes`);
    if (!diff && (t.items_key_field !== undefined || t.emit_removed === false)) out.push(`${at}: items_key_field and emit_removed go with diff_fields`);
    if (t.items_key_field !== undefined && (!t.items_path || !t.dedupe_key)) out.push(`${at}: items_key_field needs items_path and dedupe_key`);
    if (t.emit_removed === false && !t.dedupe_key) out.push(`${at}: emit_removed goes with a list, told apart by dedupe_key`);
    if (t.missing_items_empty && (t.kind === 'stream' || !t.items_path)) out.push(`${at}: missing_items_empty goes with a poll's items_path, which an empty answer leaves out`);
    if (t.missing_items_empty && diff && !t.dedupe_key) out.push(`${at}: missing_items_empty goes with a list, told apart by dedupe_key`);
    if (t.field_allowlist !== undefined) {
      const allowed = (path) => t.field_allowlist.some((one) => path === one || path.startsWith(`${one}.`));
      const filtered = (t.filter_fields ?? []).map((field) => (diff ? (field.startsWith('snapshot.') ? field.slice('snapshot.'.length) : null) : field)).filter(Boolean);
      const reads = [...(t.dedupe_key?.split('+') ?? []), ...(t.cursor_field ? [t.cursor_field] : []), ...(t.diff_fields ?? []), ...filtered];
      for (const field of new Set(reads)) if (!allowed(field)) out.push(`${at}: field_allowlist does not name ${field}, which this trigger reads`);
    }
    const words = t.command_args ?? [];
    const texts = [...words, ...toolTexts(t.json_args ?? {}), ...toolTexts(t.tool_args ?? {})];
    const strings = new Set(Object.entries(t.params ?? {}).filter(([, spec]) => spec.type === 'string').map(([name]) => name));
    for (const text of texts) {
      const why = queryProblem(text, strings);
      if (why) out.push(`${at}: ${JSON.stringify(text)} ${why}`);
    }
    if (t.cursor_start !== undefined && !texts.some(readsCursor)) out.push(`${at}: cursor_start starts a cursor nothing reads`);
    const templates = words.flatMap((word) => filledIn(word).filter((hit) => hit.how === 'json').map((hit) => hit.name));
    for (const name of templates) if (t.json_args?.[name] === undefined) out.push(`${at}: command_args fill {json:${name}}, which json_args does not declare`);
    for (const name of Object.keys(t.json_args ?? {})) if (!templates.includes(name)) out.push(`${at}: json_args ${name} fills nothing in command_args`);
    for (const word of words) if (/\{(quoted|sql):cursor\}/.test(word) && t.cursor_start === undefined) out.push(`${at}: ${JSON.stringify(word)} reads the cursor within a query: say cursor_start`);
  }
  return out;
}

// A trigger is of a kind its runtime can run, and an `mcp_poll` calls only a tool that reads, on a server the manifest
// names, with parameters it declares (the Rust validator's `check_mcp_poll` and `check_tool_params_used`).
function toolTriggerProblems(m) {
  const out = [];
  const mode = m.runtime?.mode;
  const lists = [m.auth, ...(m.auth?.providers ?? [])].map((way) => way?.remote_mcp_api_key?.read_only_tools).filter((tools) => tools?.length);
  const servers = m.runtime?.remote_mcp_servers ?? [];
  for (const t of m.triggers ?? []) {
    const at = `trigger ${t.id}`;
    if (t.kind !== 'mcp_poll') {
      if (mode === 'stdio_mcp' || mode === 'remote_mcp') out.push(`${at}: an MCP server runs no command: its triggers are of kind mcp_poll`);
      for (const field of TOOL_FIELDS) if (t[field] !== undefined) out.push(`${at}: ${field} is an mcp_poll trigger's alone`);
      continue;
    }
    if (mode === 'cli') out.push(`${at}: kind mcp_poll calls an MCP server's tool, and runtime.mode is cli`);
    if (t.command_args?.length || t.empty_exit) out.push(`${at}: an mcp_poll trigger takes no command_args or empty_exit`);
    if (!t.tool_name) out.push(`${at}: an mcp_poll trigger needs tool_name`);
    else if (lists.length && !lists.every((tools) => tools.includes(t.tool_name))) out.push(`${at}: tool_name ${t.tool_name} is not among read_only_tools: a trigger calls only what reads`);
    else if (!lists.length && writesByName(t.tool_name) && !AUDITED_READS.get(m.id)?.has(t.tool_name)) out.push(`${at}: tool_name ${t.tool_name} reads as one that changes something: a trigger calls only a tool that reads`);
    if (servers.length ? !servers.some((s) => s.id === t.server_id) : t.server_id !== undefined) out.push(`${at}: server_id names one of runtime.remote_mcp_servers, and only where there are several`);
    if (mode === 'stdio_mcp' && (t.text_format ?? 'json') !== 'json') out.push(`${at}: text_format is json on a stdio_mcp: a machine on an older Pill reads no other`);
    if (!t.cursor_field && !t.dedupe_key && !t.diff_fields?.length) out.push(`${at}: an mcp_poll trigger needs cursor_field, dedupe_key or diff_fields`);
    const names = [];
    const texts = toolTexts(t.tool_args ?? {}, names);
    const used = new Set();
    for (const text of texts) {
      const found = filledIn(text).filter((hit) => hit.name !== undefined);
      if (found.length && readsCursor(text) && t.cursor_start === undefined) out.push(`${at}: ${JSON.stringify(text)} fills both {cursor} and a parameter`);
      for (const { how, name } of found) {
        used.add(name);
        const spec = t.params?.[name];
        if (!spec) out.push(`${at}: tool_args fill {param:${name}}, which params does not declare`);
        else if (how === 'param' && spec.type === 'string' && !spec.pattern && text !== `{param:${name}}`) out.push(`${at}: {param:${name}} is part of a longer text: it needs a pattern`);
      }
    }
    if (names.some((name) => filledIn(name).length)) out.push(`${at}: an argument's name is never filled, only its value`);
    if (texts.some(readsCursor) && !t.cursor_field) out.push(`${at}: tool_args read {cursor}, and no cursor_field says where it comes from`);
    for (const [name, spec] of Object.entries(t.params ?? {})) {
      if (!used.has(name)) out.push(`${at}: param ${name} fills nothing in tool_args`);
      if (spec.flag !== undefined) out.push(`${at}: param ${name} names a flag, and a tool has none`);
    }
  }
  return out;
}

const GROWTHBOOK_POLLED = [
  '/api/v1/experiments?limit=50&sortBy=dateCreated&sortOrder=desc',
  '/api/v1/experiments/{param:experiment}',
  '/api/v2/features/{param:flag}',
  '/api/v2/feature-revisions?featureId={param:flag}&status=draft,pending-review,changes-requested,approved,published,discarded&archived=true&limit=100',
];

// The tools a trigger of each may poll, as its AUDIT.md (Triggers) read them: by name, by argument and by the shape of
// the answer. `holds` says what else that audit rests on. None (`tools: []`): why nothing there can be polled yet.
const AUDITED_POLLS = {
  'dev.pill.linear': { tools: ['ListIssues', 'RetrieveEntities', 'QueryIssueActivity'], holds: (t) => t.text_format === 'indented' || 'reads answers that are no JSON: text_format "indented"' },
  'dev.pill.sentry': { tools: ['search_issues', 'get_issue_details'] },
  'dev.pill.jira': { tools: ['searchJiraIssuesUsingJql'], holds: (t) => t.items_path === 'issues.nodes' || 'reads its issues at items_path "issues.nodes"' },
  // One tool reads all of Stripe: only its event list is polled.
  'dev.pill.stripe': { tools: ['stripe_api_read'], holds: (t) => t.tool_args?.stripe_api_operation_id === 'GetEvents' || 'reads the event list alone: tool_args.stripe_api_operation_id "GetEvents"' },
  'dev.pill.todoist': { tools: ['find-activity'] },
  // get_simulator names a simulator, which may count as using it: a poll must keep none running (and billed).
  'dev.pill.run-cloud': { tools: ['get_xcode_build', 'list_xcode_builds', 'list_simulators'] },
  // Slack answers with one text for all the messages, so there is no list of them to read.
  'dev.pill.slack': { tools: ['slack_read_channel', 'slack_read_thread'], holds: (t) => (deepEqual(t.diff_fields, ['messages']) && !t.items_path) || 'watches the one text Slack answers with: diff_fields ["messages"], no items_path' },
  'dev.pill.whoop': { tools: ['get_recovery_collection', 'get_sleep_collection', 'get_workout_collection'], holds: (t) => t.poll_interval_secs >= 900 || 'polls every 900 s at most: WHOOP scores a few things a day' },
  // Its errors come back as ordinary answers, and it reads a private API whose limits nobody knows.
  'dev.pill.inbody': { tools: ['list_scans'], holds: (t) => (t.error_field === 'message' && t.poll_interval_secs >= 21600) || 'says how a failure reads (error_field "message") and polls every 21600 s at most' },
  'dev.pill.nextcloud-talk': { tools: ['talk_get_messages', 'talk_list_conversations'] },
  'dev.pill.datadog': { tools: [], why: 'its tools answer in tagged tables, not JSON' },
  'dev.pill.confluence': { tools: [], why: 'its search says when a page was edited only in words ("about 4 hours ago")' },
  // Never its SQL or its logs. Advisors run on the member's database, and what one could not read is no change.
  'dev.pill.supabase': {
    tools: ['get_project', 'list_branches', 'list_edge_functions', 'list_migrations', 'get_issues'],
    holds: (t) => t.tool_name !== 'get_issues' || (t.poll_interval_secs >= 3600 && !t.diff_fields?.length && t.dedupe_key === 'id+severity+affected_count') || 'reads the advisors every 3600 s at most, told apart by dedupe_key "id+severity+affected_count" and never as a state: a check that could not run lists no issues',
  },
  'dev.pill.neon': { tools: ['list_operations', 'list_branches', 'list_incidents'] },
  // One tool sends a GET to any path of the API: only these four, whole, are polled.
  'dev.pill.growthbook': { tools: ['growthbook_api_read'], holds: (t) => GROWTHBOOK_POLLED.includes(t.tool_args?.path) || `reads one of the audited paths alone: ${GROWTHBOOK_POLLED.join(', ')}` },
  // Reading an approval request can apply it (its get-approval-requests says so).
  'dev.pill.launchdarkly': { tools: [], why: 'no source shows its tools\' answers' },
  'dev.pill.statsig': { tools: [], why: 'no source shows where a list is in its tools\' answers' },
  'dev.pill.elevenlabs': { tools: [], why: 'no source shows its agent tools\' arguments and answers' },
  'dev.pill.splunk': { tools: [], why: 'no source shows the arguments and the answer of its fired alerts' },
};

function auditedPollProblems(m) {
  const audited = AUDITED_POLLS[m.id];
  if (!audited) return [];
  return (m.triggers ?? []).flatMap((t) => {
    if (!audited.tools.includes(t.tool_name)) return [`trigger ${t.id} polls ${t.tool_name}, which AUDIT.md does not audit: ${audited.tools.join(', ') || `none can be polled yet, as ${audited.why}`}`];
    const held = audited.holds?.(t) ?? true;
    return held === true ? [] : [`trigger ${t.id} ${held}`];
  });
}

/** Which of the manifests offer triggers, have none on purpose, or have not said. */
function triggerCoverage(list) {
  const by = { declared: [], none: [], unsaid: [] };
  for (const { folder, manifest } of list) by[triggerStand(manifest)].push(folder);
  return by;
}

function triggerCoverageLine(by) {
  return `triggers: ${by.declared.length} declare some, ${by.none.length} have none on purpose, ${by.unsaid.length} pending (each AUDIT.md says why)`;
}

function checkPackage(dir, folder, manifest, schema, requireIcons) {
  const errors = [];
  const warnings = [];
  const err = (why) => errors.push(why);
  for (const e of validate(schema, schema, manifest)) err(`schema ${e}`);
  if (manifest.kind !== 'integration') err(`kind is ${JSON.stringify(manifest.kind)}, not "integration"`);
  if (manifest.built_in !== true) err('a package under plugins/integrations/ is a built-in: built_in true');
  if (manifest.id !== `dev.pill.${folder}`) err(`id ${manifest.id} does not match its folder (dev.pill.${folder})`);

  const icon = typeof manifest.icon === 'string' && !manifest.icon.includes('..') ? join(dir, manifest.icon) : null;
  if (!icon || !existsSync(icon)) {
    (requireIcons ? errors : warnings).push(`icon ${manifest.icon} is missing`);
  } else if (statSync(icon).size >= 8192) {
    err('icon is 8 KiB or more');
  } else {
    for (const why of checkSvg(readFileSync(icon, 'utf8'))) err(`icon ${why}`);
  }

  const auditPath = join(dir, 'AUDIT.md');
  const audit = existsSync(auditPath) ? readFileSync(auditPath, 'utf8') : null;
  if (!audit) err('AUDIT.md is missing');
  for (const token of new Set(audit?.match(/\b[A-Z][A-Z0-9_]*_PENDING\b/g) ?? [])) err(`AUDIT.md still holds the placeholder ${token}`);
  for (const why of auditJargonProblems(folder, audit)) err(why);
  for (const why of telemetrySdkProblems(folder, manifest)) err(why);

  const install = manifest.install;
  if (install) {
    if (install.no_auto_update === false) err('install.no_auto_update is false');
    if (audit && install.version && !audit.includes(install.version.replace(/^v/, ''))) err(`AUDIT.md does not name the pinned version ${install.version}`);
    for (const [platform, sum] of Object.entries(install.sha256 ?? {})) {
      if (/^0{64}$/.test(sum)) err(`sha256.${platform} is a placeholder`);
      if (audit && !audit.includes(sum)) err(`AUDIT.md does not repeat sha256.${platform}`);
    }
    for (const [platform, url] of Object.entries(install.download_urls ?? {})) {
      const v = (install.version ?? '').replace(/^v/, '');
      if (v && !decodeURIComponent(url).includes(v)) err(`download_urls.${platform} does not name the pinned version ${install.version}`);
      const problem = downloadProblem(manifest, url);
      if (problem) err(`download_urls.${platform} ${problem}`);
      else if (hostOf(url) !== 'github.com' && audit && !audit.includes(hostOf(url))) err(`AUDIT.md does not name ${hostOf(url)}, where download_urls.${platform} comes from`);
    }
  }
  for (const why of gitSourceProblems(manifest, audit)) err(why);
  for (const why of uvWithProblems(manifest, audit)) err(why);
  checkCatalog(manifest, err);
  checkAgentGuidance(manifest, err);
  if (audit && manifest.license && !audit.includes(manifest.license)) err(`AUDIT.md does not name the license ${manifest.license}`);
  if (audit && manifest.upstream_repo && !audit.includes(manifest.upstream_repo)) err('AUDIT.md does not name the upstream repository');

  for (const [where, name] of envNames(manifest)) {
    if (dangerousEnv(name)) err(`${where} names ${name}, which changes what runs, where traffic goes, TLS checks or where a profile lives`);
    else if (reservedAt(where, name)) err(`${where} names ${name}, which pill-node keeps as the person's own or sets itself on every run (env_reserved), even emptied`);
  }
  for (const [where, path] of profilePaths(manifest)) {
    const autoload = autoloadNamed(path);
    if (autoload) err(`${where} ${path} is, or is inside, ${autoload}, where a program loads code on its own: never a folder or file of a profile's`);
  }
  for (const [where, program] of [['runtime.command', manifest.runtime?.command], ['binary_name', manifest.binary_name]]) {
    if (typeof program !== 'string') continue;
    if (programNames(program).some((n) => SHELLS.has(n) || LAUNCHERS.has(n))) err(`${where} ${program} is a shell or launcher`);
  }
  for (const t of manifest.triggers ?? []) if (!['poll', 'stream', 'mcp_poll'].includes(t.kind)) err(`trigger ${t.id} is ${t.kind}: only poll, stream or mcp_poll (never a webhook)`);
  for (const why of toolTriggerProblems(manifest)) err(why);
  for (const why of auditedPollProblems(manifest)) err(why);
  for (const why of triggerHowProblems(manifest)) err(why);
  for (const why of triggersPolicyProblems(manifest)) err(why);
  for (const why of pendingTriggerProblems(folder, manifest, audit)) err(why);
  if (manifest.permissions?.public_webhook === true) err('permissions.public_webhook is true');
  for (const why of remoteKeyProblems(manifest, audit)) err(why);
  for (const why of remoteHeaderProblems(manifest, audit)) err(why);
  for (const why of deviceSignInProblems(manifest)) err(why);
  checkAdapters(manifest, err);
  POLICIES[manifest.id]?.(manifest, err);
  for (const why of argparseClusterProblems(manifest, audit)) err(why);
  for (const why of notAffectedProblems(manifest, audit)) err(why);
  for (const why of privateUpstreamProblems(manifest, audit)) err(why);
  return { errors, warnings };
}

// A hosted MCP server's API key (`api_key_guided` on `remote_mcp`): the
// schema holds its shape; here, what an audit must say. A Read-only grant is
// declared outright (never the default by omission), and AUDIT.md names how
// the key is sent and, for an allowlist, every tool it lets through.
const REMOTE_KEY_HEADERS = ['authorization', 'x-api-key', 'api-key', 'x-browser-use-api-key'];
// The word before the key in `authorization`, by its `auth_scheme`
// (`pill_plugin::integration::ApiKeyAuthScheme`).
const REMOTE_KEY_SCHEMES = { bearer: 'Bearer', api_key: 'ApiKey' };
function remoteKeyProblems(manifest, audit) {
  const ways = manifest?.auth?.providers?.length ? manifest.auth.providers : [manifest?.auth ?? {}];
  if (manifest?.runtime?.mode !== 'remote_mcp') {
    return ways.some((way) => way.remote_mcp_api_key?.allow_custom_host !== undefined) ? ['auth.remote_mcp_api_key.allow_custom_host is only for runtime.mode remote_mcp'] : [];
  }
  const out = customHostProblems(manifest, ways);
  for (const way of ways) {
    if (way.flow !== 'api_key_guided') continue;
    const at = way.id ? `auth.providers[${way.id}]` : 'auth';
    const key = way.remote_mcp_api_key ?? {};
    const header = key.header ?? 'authorization';
    if (!REMOTE_KEY_HEADERS.includes(header)) out.push(`${at}.remote_mcp_api_key.header ${key.header} is not on the allowlist, in lower case (${REMOTE_KEY_HEADERS.join(', ')})`);
    const scheme = Object.hasOwn(REMOTE_KEY_SCHEMES, key.auth_scheme ?? 'bearer') ? REMOTE_KEY_SCHEMES[key.auth_scheme ?? 'bearer'] : null;
    if (!scheme) out.push(`${at}.remote_mcp_api_key.auth_scheme ${key.auth_scheme} is not one of ${Object.keys(REMOTE_KEY_SCHEMES).join(', ')}`);
    if (key.auth_scheme !== undefined && header !== 'authorization') out.push(`${at}.remote_mcp_api_key.auth_scheme is only for header authorization: every other header carries the key bare`);
    const readOnly = !manifest.runtime?.capability_tiers?.length || manifest.runtime.capability_tiers.includes('read_only');
    if (readOnly && !key.read_only_enforcement) out.push(`${at}.remote_mcp_api_key.read_only_enforcement is left out: a Read-only grant over an API key is declared outright (tool_annotations or tool_allowlist)`);
    if (!way.test_mcp_tool) out.push(`${at}.test_mcp_tool is missing: the key is proved by one read-only tool call`);
    else if (key.read_only_enforcement === 'tool_allowlist' && !(key.read_only_tools ?? []).includes(way.test_mcp_tool.name)) out.push(`${at}.test_mcp_tool ${way.test_mcp_tool.name} is not among remote_mcp_api_key.read_only_tools: the key is proved with a read`);
    if (typeof audit === 'string') {
      // A scheme refused above names no word the audit could say.
      const sent = header !== 'authorization' ? header : scheme && `Authorization: ${scheme}`;
      const said = !sent || (header === 'authorization' ? audit.includes(sent) : audit.toLowerCase().includes(header));
      if (!said) out.push(`AUDIT.md does not say how the key is sent (${sent})`);
      for (const tool of key.read_only_tools ?? []) if (!audit.includes(tool)) out.push(`AUDIT.md does not name ${tool}, which a Read-only grant may call`);
    }
  }
  return out;
}

// A hosted MCP server's fixed headers (`runtime.remote_mcp_headers`), held as
// `pill_plugin::integration::check_remote_mcp_headers` holds them: for
// `remote_mcp` alone, at most 16, each name in lower case and never one a
// sign-in, the connection or the MCP transport sets, each value written out.
// The lists are the validator's, name for name (`pill-plugin`'s
// `the_audit_script_and_schema_refuse_the_headers_the_validator_does`). A
// value is never said back.
const REMOTE_HEADERS_MOST = 16;
const REMOTE_HEADERS_FORBIDDEN = [
  'proxy-authorization', 'www-authenticate', 'proxy-authenticate', 'cookie', 'cookie2', 'set-cookie', 'apikey', 'x-goog-api-key',
  'x-amz-security-token', 'dpop', 'x-auth-token', 'x-access-token', 'x-csrf-token', 'x-xsrf-token', 'private-token', 'host', 'origin',
  'referer', 'forwarded', 'via', 'x-forwarded-for', 'x-forwarded-host', 'x-forwarded-proto', 'x-forwarded-port', 'x-forwarded-user',
  'x-remote-user', 'x-real-ip', 'x-remote-ip', 'x-client-ip', 'x-cluster-client-ip', 'x-originating-ip', 'client-ip', 'x-original-url',
  'x-rewrite-url', 'x-original-host', 'x-original-method', 'x-http-method', 'x-http-method-override', 'x-method-override',
  'x-override-method', 'true-client-ip', 'cf-connecting-ip', 'fastly-client-ip', 'connection', 'keep-alive', 'proxy-connection', 'te',
  'trailer', 'transfer-encoding', 'upgrade', 'http2-settings', 'content-length', 'content-type', 'content-encoding', 'content-range',
  'expect', 'accept', 'accept-encoding', 'accept-ranges', 'range', 'if-match', 'if-none-match', 'if-modified-since', 'if-unmodified-since',
  'if-range', 'cache-control', 'pragma', 'max-forwards', 'date', 'user-agent', 'last-event-id',
];
const REMOTE_HEADER_PREFIXES = ['mcp-', 'proxy-', 'sec-'];
function remoteHeaderProblems(manifest, audit) {
  const headers = manifest?.runtime?.remote_mcp_headers;
  if (headers === undefined) return [];
  const at = 'runtime.remote_mcp_headers';
  if (manifest.runtime.mode !== 'remote_mcp') return [`${at} is only for runtime.mode remote_mcp`];
  if (typeOf(headers) !== 'object') return [`${at} is an object of each header's name to its value`];
  const out = [];
  const entries = Object.entries(headers);
  if (entries.length > REMOTE_HEADERS_MOST) out.push(`${at} names ${entries.length} headers: at most ${REMOTE_HEADERS_MOST}`);
  for (const [name, value] of entries) {
    const said = JSON.stringify(name.slice(0, 64));
    const lower = name.toLowerCase();
    if (REMOTE_KEY_HEADERS.includes(lower) || REMOTE_HEADERS_FORBIDDEN.includes(lower) || REMOTE_HEADER_PREFIXES.some((prefix) => lower.startsWith(prefix))) out.push(`${at} may not name ${said}: a sign-in, the connection or the MCP transport sets it`);
    else if (name.length > 64 || !/^[a-z]([a-z0-9-]*[a-z0-9])?$/.test(name)) out.push(`${at}: ${said} is not a lowercase letter, then lowercase letters, digits and -, at most 64, not ending in -`);
    if (typeof value !== 'string' || value.length > 256 || !/^[!-~]([ -~]*[!-~])?$/.test(value)) out.push(`${at}: ${said} is 1 to 256 printable ASCII characters, with no space at either end`);
    else if (/[{}]/.test(value)) out.push(`${at}: ${said} holds a brace: its value is fixed, never a placeholder`);
    if (typeof audit === 'string' && !audit.includes(name)) out.push(`AUDIT.md does not name ${said}, a header sent with every MCP request`);
  }
  return out;
}

// A hosted MCP server's address (`runtime.remote_mcp_url`): its placeholders
// name `select` fields alone, so every host it reaches is the manifest's own,
// or one `text` field is a company's subdomain (`pinnedSubdomainProblems`),
// unless `auth.remote_mcp_api_key.allow_custom_host` opts in to the member's
// own server. Then: one server (never a bundle), every way in api_key_guided
// with the flag, and exactly one required `url` or `host` field placed right
// after `https://` (a host's own `{port}` or a literal `:NNNN` may follow);
// the rest of the address is fixed text no query, fragment, user, dot or
// empty segment or encoded traversal can bend. The hub holds the same.
const PLACEHOLDER = /\{([a-z][a-z0-9_]*)(?:\.([a-z][a-z0-9_]*))?\}/g;

// One required text field as the one name right after `https://` and before a
// fixed domain of two or more names (`https://{subdomain}.example.com/mcp`):
// no other placeholder, a fixed path, a `pattern` that takes one DNS label
// alone, and `*.` with that very domain in permissions.network. The hub holds
// the same (`check_pinned_subdomain_template`), and the typed value again.
const DNS_LABEL = /^(?!..--)[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
const NOT_ONE_LABEL = ['a.b', 'acme.', '.acme', 'acme@evil', 'acme:8443', 'acme/x', 'acme\\x', 'acme?x', 'acme#x', 'acme%2ex', '-acme', 'acme-', 'ACME', 'acme_x', 'ac me', ' acme', 'acme ', 'acme\n', 'acm\u00e9', '{acme}', 'a'.repeat(64)];
function pinnedSubdomainProblems(manifest, ways, url) {
  const [, input, parent, path] = /^https:\/\/\{([a-z][a-z0-9_]*)\}\.([^/]+)(\/.*)?$/s.exec(url) ?? [];
  const labels = (parent ?? '').split('.');
  if (!input || labels.length < 2 || !labels.every((l) => DNS_LABEL.test(l)) || !/[a-z]/.test(labels.at(-1))) return ['runtime.remote_mcp_url names a text field: a typed value is only ever the one name right after https:// and before a fixed domain of two or more names (https://{subdomain}.example.com/mcp)'];
  const out = [];
  const segments = (path ?? '/').slice(1).split('/');
  // As `check_custom_remote_mcp_url` holds a path: its own characters alone, no dot piece (with or without `;` parameters),
  // no empty one but the last, and no escape that hides a `.`, `/`, `\`, `%` or a control character, or escapes nothing.
  const hidden = [...(path ?? '').matchAll(/%(..)?/gs)].some(([, hex]) => !/^[0-9a-f]{2}$/i.test(hex ?? '') || /^(2e|2f|5c|25|7f|[01].)$/i.test(hex));
  if (/[^A-Za-z0-9/\-._~%!$&'()*+,;=:]/.test(path ?? '') || hidden || segments.some((seg, i) => ['.', '..'].includes(seg.split(';')[0]) || (seg === '' && i < segments.length - 1))) out.push(`runtime.remote_mcp_url has more than a fixed path after {${input}}.${parent}`);
  if (!(manifest.permissions?.network ?? []).includes(`*.${parent}`)) out.push(`permissions.network does not name *.${parent}, the hosts runtime.remote_mcp_url reaches`);
  for (const way of ways) {
    const at = way.id ? `auth.providers[${way.id}]` : 'auth';
    const field = (way.fields ?? []).find((f) => f.name === input);
    if (!field || (field.type ?? 'text') !== 'text') { out.push(`runtime.remote_mcp_url names ${input}, which is not a text field of ${at}`); continue; }
    if (field.required === false) out.push(`runtime.remote_mcp_url names ${input}, an optional field: the server's address is required`);
    if (field.default !== undefined && !DNS_LABEL.test(field.default)) out.push(`${at}.fields[${input}].default is not one DNS label`);
    let pattern;
    try { pattern = new RegExp(`^(?:${field.pattern ?? '[^]*'})$`); } catch { out.push(`${at}.fields[${input}].pattern does not compile`); continue; }
    const taken = NOT_ONE_LABEL.find((v) => pattern.test(v));
    if (taken !== undefined) out.push(`${at}.fields[${input}].pattern takes ${JSON.stringify(taken)}: it takes one DNS label alone`);
  }
  return out;
}

function customHostProblems(manifest, ways) {
  const out = [];
  const url = manifest.runtime?.remote_mcp_url;
  const flagged = ways.filter((way) => way.remote_mcp_api_key?.allow_custom_host === true);
  for (const way of ways) {
    const flag = way.remote_mcp_api_key?.allow_custom_host;
    if (flag !== undefined && typeof flag !== 'boolean') out.push('auth.remote_mcp_api_key.allow_custom_host is true or false');
    if (flag !== undefined && way.flow !== 'api_key_guided') out.push(`auth.remote_mcp_api_key.allow_custom_host is only for flow api_key_guided (not ${way.flow})`);
  }
  if (!flagged.length) {
    // The default: placeholders name selects alone, or one text field a company's subdomain.
    if (typeof url === 'string' && ways.some((way) => (way.fields ?? []).some((f) => (f.type ?? 'text') === 'text' && url.includes(`{${f.name}}`)))) {
      out.push(...pinnedSubdomainProblems(manifest, ways, url));
    } else if (typeof url === 'string') {
      for (const way of ways) {
        for (const [, input] of url.matchAll(PLACEHOLDER)) {
          const field = (way.fields ?? []).find((f) => f.name === input);
          if (field && field.type !== 'select') out.push(`runtime.remote_mcp_url names ${input}, a ${field.type ?? 'text'} field: only a select, unless auth.remote_mcp_api_key.allow_custom_host opts in to the member's own server`);
        }
      }
    }
    return [...new Set(out)];
  }
  if (flagged.length !== ways.length || ways.some((way) => way.flow !== 'api_key_guided')) out.push('allow_custom_host needs every way in to be api_key_guided with allow_custom_host true: the address is shared by every way');
  if (manifest.runtime?.remote_mcp_servers?.length) out.push('allow_custom_host is for one server (runtime.remote_mcp_url), never a runtime.remote_mcp_servers bundle');
  if (typeof url !== 'string') {
    out.push('allow_custom_host needs runtime.remote_mcp_url naming a host or url field');
    return [...new Set(out)];
  }
  if (!url.startsWith('https://')) out.push(`runtime.remote_mcp_url ${url} does not start with https://`);
  const literal = url.replace(PLACEHOLDER, '');
  if (/[{}]/.test(literal)) out.push('runtime.remote_mcp_url has a brace that is not a placeholder');
  if (/[?#@\\\s]/.test(literal)) out.push('runtime.remote_mcp_url holds a query, fragment, user, backslash or whitespace');
  if (/%(2e|2f|5c|25)/i.test(literal)) out.push('runtime.remote_mcp_url holds an encoded dot, slash, backslash or percent');
  const rest = url.replace(/^https:\/\//, '');
  const slash = rest.indexOf('/');
  if (slash >= 0) {
    const segments = rest.slice(slash + 1).split('/');
    if (segments.some((seg, i) => seg === '.' || seg === '..' || (seg === '' && i < segments.length - 1))) out.push('runtime.remote_mcp_url has a ., .. or empty path segment');
  }
  for (const way of ways) {
    const at = way.id ? `auth.providers[${way.id}]` : 'auth';
    const fields = way.fields ?? [];
    const secrets = new Set((way.secrets ?? []).map((x) => x.name));
    const ports = new Map(fields.filter((f) => f.type === 'host' && f.port?.name).map((f) => [f.port.name, f]));
    let custom = 0;
    for (const m of url.matchAll(PLACEHOLDER)) {
      const [whole, input, part] = m;
      const field = fields.find((f) => f.name === input);
      const after = url.slice(m.index + whole.length);
      if (ports.has(input) && !part) {
        const host = ports.get(input);
        if (!url.slice(0, m.index).endsWith(`{${host.name}}:`)) out.push(`runtime.remote_mcp_url names the port ${input} somewhere other than right after {${host.name}}:`);
        if (after && !after.startsWith('/')) out.push(`runtime.remote_mcp_url has more than a path after {${input}}`);
        continue;
      }
      if (!field) {
        out.push(secrets.has(input) ? `runtime.remote_mcp_url names ${input}, a secret: never in an address` : `runtime.remote_mcp_url names ${input}, which ${at} does not ask for`);
        continue;
      }
      const type = field.type ?? 'text';
      if (type === 'select') continue;
      if (type !== 'url' && type !== 'host') {
        out.push(`runtime.remote_mcp_url names ${input}, a ${type} field: only a url or host field (or a select) fills an address`);
        continue;
      }
      custom++;
      if (part) out.push(`runtime.remote_mcp_url names ${input}.${part}: a ${type} field is named whole`);
      if (field.required === false) out.push(`runtime.remote_mcp_url names ${input}, an optional field: the member's server is required`);
      if (m.index !== 'https://'.length) out.push(`runtime.remote_mcp_url names ${input} somewhere other than right after https://`);
      if (type === 'url' && after && !after.startsWith('/')) out.push(`runtime.remote_mcp_url has more than a path after the url field ${input}`);
      if (type === 'host') {
        const portName = field.port?.name;
        const ok = after === '' || after.startsWith('/') || /^:[0-9]{1,5}(\/|$)/.test(after) || (portName && (after === `:{${portName}}` || after.startsWith(`:{${portName}}/`)));
        if (!ok) out.push(`runtime.remote_mcp_url has more than a port and a path after the host field ${input}`);
        const literalPort = /^:([0-9]{1,5})(\/|$)/.exec(after);
        if (literalPort && !(Number(literalPort[1]) >= 1 && Number(literalPort[1]) <= 65535)) out.push(`runtime.remote_mcp_url has a port that is not 1 to 65535`);
      }
    }
    if (custom === 0) out.push(`allow_custom_host is set and runtime.remote_mcp_url names no url or host field of ${at}: drop the flag or name the member's server`);
    if (custom > 1) out.push(`runtime.remote_mcp_url names ${custom} url or host fields: one gives the member's server`);
  }
  return [...new Set(out)];
}

// ------------------------------------------------------------ versions

function parseVersion(text) {
  const clean = String(text).trim().replace(/^v/i, '').split('+')[0];
  const dash = clean.indexOf('-');
  const core = (dash < 0 ? clean : clean.slice(0, dash)).split('.');
  if (!core.every((p) => /^\d+$/.test(p))) return null;
  return { nums: core.map(Number), pre: dash < 0 ? null : clean.slice(dash + 1) };
}

// < 0, 0 or > 0; a version that does not parse compares as text.
function cmpVersion(a, b) {
  const pa = parseVersion(a), pb = parseVersion(b);
  if (!pa || !pb) return String(a).localeCompare(String(b));
  for (let i = 0; i < Math.max(pa.nums.length, pb.nums.length); i++) {
    const x = pa.nums[i] ?? 0, y = pb.nums[i] ?? 0;
    if (x !== y) return x - y;
  }
  if (pa.pre === pb.pre) return 0;
  if (pa.pre === null) return 1;
  if (pb.pre === null) return -1;
  return pa.pre.localeCompare(pb.pre, 'en', { numeric: true });
}

// Whether `version` is in a GitHub advisory range: comma-joined terms
// (`>= 2.0.0, < 2.6.3`), alternatives joined by `||`. Throws on a term it
// cannot read, so the caller can fail closed.
function inRange(version, range) {
  return range.split('||').some((alt) => alt.split(',').map((t) => t.trim()).filter(Boolean).every((term) => {
    const m = /^(>=|<=|>|<|=|==)?\s*(v?\d[\w.+-]*)$/.exec(term);
    if (!m || !parseVersion(m[2])) throw new Error(`cannot read the range term ${JSON.stringify(term)}`);
    const c = cmpVersion(version, m[2]);
    switch (m[1] ?? '=') {
      case '>=': return c >= 0;
      case '>': return c > 0;
      case '<=': return c <= 0;
      case '<': return c < 0;
      default: return c === 0;
    }
  }));
}

// Whether one advisory vulnerability entry affects `version`.
//
// Maintainers often write one upper bound per release line in a single
// range (`<2.6.6,<2.7.3`, patched `2.6.6, 2.7.3`), which read literally as
// "all of" is only `<2.6.6`; and some ranges have no upper bound at all
// (`>= 1.11.1`, patched `1.21.3`). So when patched versions are listed they
// decide, per release line: a fix on the version's own MAJOR.MINOR line
// decides alone; with none there, the version is affected only if a fix
// exists on a later line (its own line never got one). The range then only
// supplies a lower bound (`>=`/`>`). With no patched versions the range is
// read as written. Anything unreadable counts as affected, flagged, so a
// person looks.
// A patched entry may carry an operator (`>= 26.11.0`: fixed from there on;
// `> 1.2.3`: fixed after it, so 1.2.3 itself is not).
function parsePatched(text) {
  const m = /^(>=|==|=|>)?\s*(.+)$/.exec(text.trim());
  return m && parseVersion(m[2]) ? { v: m[2].trim(), strict: m[1] === '>' } : null;
}

function affects(version, vuln) {
  const range = vuln.vulnerable_version_range?.trim() ?? '';
  const patchedText = String(vuln.patched_versions ?? '').split(',').map((p) => p.trim()).filter(Boolean);
  const parsed = patchedText.map(parsePatched);
  if (patchedText.length && parsed.some((p) => !p)) {
    // "From commit …" and the like: the range decides when it can be read.
    if (range) {
      try {
        return { hit: inRange(version, range) };
      } catch {
        // fall through: neither can be read
      }
    }
    return { hit: true, note: `cannot read the patched versions ${JSON.stringify(vuln.patched_versions)}` };
  }
  const patched = parsed;
  if (patched.length) {
    if (range) {
      try {
        const floors = range.split(/,|\|\|/).map((t) => t.trim()).filter((t) => /^>/.test(t));
        if (floors.length && !floors.some((t) => inRange(version, t))) return { hit: false };
      } catch (e) {
        return { hit: true, note: e.message };
      }
    }
    const v = parseVersion(version);
    if (!v) return { hit: true, note: `cannot read the version ${version}` };
    const line = (p) => { const n = parseVersion(p.v).nums; return [n[0] ?? 0, n[1] ?? 0]; };
    const before = (p) => { const c = cmpVersion(version, p.v); return c < 0 || (p.strict && c === 0); };
    const own = patched.filter((p) => { const [a, b] = line(p); return a === (v.nums[0] ?? 0) && b === (v.nums[1] ?? 0); });
    if (own.length) return { hit: before(own.sort((x, y) => cmpVersion(x.v, y.v))[0]) };
    return { hit: patched.some(before) };
  }
  if (!range) return { hit: true, note: 'no affected range or patched version listed' };
  try {
    return { hit: inRange(version, range) };
  } catch (e) {
    return { hit: true, note: e.message };
  }
}

// ----------------------------------------------------------- upstreams

const GH_HEADERS = { 'user-agent': 'pill-integrations-audit', accept: 'application/vnd.github+json', 'x-github-api-version': '2022-11-28' };
if (process.env.GITHUB_TOKEN) GH_HEADERS.authorization = `Bearer ${process.env.GITHUB_TOKEN}`;

// One HTTP call, retried on network errors, 429 and 5xx. Returns
// { status, ok, json, next, remaining } (next: the Link header's rel="next";
// remaining: requests left before the rate limit, or null); never throws for
// an HTTP status, only when every attempt failed to connect or the body is
// not JSON. With `most`, an ok answer has its bytes in `body` instead, or
// null there when it is longer than that. `signal` ends it, retries and all.
async function send(url, { most = 0, signal, ...init } = {}) {
  let last;
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      const timeout = AbortSignal.timeout(20_000);
      const res = await fetch(url, { ...init, signal: signal ? AbortSignal.any([signal, timeout]) : timeout });
      if ((res.status === 429 || res.status >= 500) && attempt < 2) {
        last = new Error(`${res.status} ${res.statusText}`);
      } else if (most && res.ok) {
        return { status: res.status, ok: true, body: await bytesOf(res, most) };
      } else {
        const text = await res.text();
        let json = null;
        if (text) {
          try {
            json = JSON.parse(text);
          } catch {
            if (res.ok) throw new Error(`${url}: the answer is not JSON`);
          }
        }
        const next = /<([^>]+)>;\s*rel="next"/.exec(res.headers.get('link') ?? '')?.[1] ?? null;
        const left = res.headers.get('x-ratelimit-remaining');
        return { status: res.status, ok: res.ok, json, next, remaining: left === null ? null : Number(left) };
      }
    } catch (e) {
      last = e;
    }
    if (signal?.aborted) break;
    await new Promise((r) => setTimeout(r, 1000 * (attempt + 1)));
  }
  throw new Error(`${url}: ${last?.message ?? last}`);
}

// GitHub applies an organization's IP allow list to any request that carries
// a workflow's GITHUB_TOKEN, public repository or not, and exempts anonymous
// ones: from a hosted runner heroku, hostinger, marimo-team, Shopify and
// aquasecurity answer 403 with the token and 200 without. So a GET refused
// in those words, and in no others, is asked again without the token, and so
// is every later GET of that owner. Anonymous requests have a small limit of
// their own (60 an hour for an address): they are never the first choice,
// and what they have left (`remaining`) says nothing about the token's.
// Whatever the anonymous answer is, an error included, is the answer.
function retryAnonymously(ask) {
  const refused = new Set();
  const anonymously = async (url, init) => {
    const { authorization, ...headers } = init.headers;
    return { ...(await ask(url, { ...init, headers })), remaining: null, anonymous: true };
  };
  return async (url, init = {}) => {
    if (!url.startsWith('https://api.github.com/') || !init.headers?.authorization || (init.method ?? 'GET') !== 'GET') return ask(url, init);
    // A next page is addressed by the repository's number, not its owner.
    const owner = /^https:\/\/api\.github\.com\/(repos\/[^/]+|repositories\/\d+)\//.exec(url)?.[1].toLowerCase();
    if (refused.has(owner)) return anonymously(url, init);
    const res = await ask(url, init);
    if (res.status !== 403 || !/\bIP allow list\b/i.test(res.json?.message ?? '')) return res;
    if (owner) refused.add(owner);
    return anonymously(url, init);
  };
}

const request = retryAnonymously(send);

// Why an HTTP answer is an error, with what the server said: a 403 alone
// does not tell a rate limit from a refusal. The reports are public, so the
// runner's address and the ids GitHub gives a request, an installation or a
// user are left out, as are the characters that make markup or a mention; the
// report's cells show what is left as code (codeCell).
function httpProblem(res) {
  const said = String(res.json?.message ?? '')
    .replace(/(?<![\w:])[\da-f:]*:[\da-f:.]*[\da-f:](?!\w)/gi, (x) => (isIPv6(x) || isIPv6(x.replace(/:$/, '')) ? 'this address' : x))
    .replace(/\b\d{1,3}(?:\.\d{1,3}){3}\b/g, 'this address')
    .replace(/\b(request|installation|user|app) ID:?\s+(?=[\w:-]*\d)[\w:-]+/gi, '$1 ID')
    .replace(/[`|\\<>@[\]\s]+/g, ' ').trim().slice(0, 200);
  return `HTTP ${res.status}${res.anonymous ? " without the token, which the owner's IP allow list refuses" : ''}${said ? ` (${said})` : ''}`;
}

// An answer's bytes, or null past `most`: the rest is never downloaded.
async function bytesOf(res, most) {
  const parts = [];
  let size = 0;
  for await (const part of res.body ?? []) {
    size += part.length;
    if (size > most) return null;
    parts.push(part);
  }
  return Buffer.concat(parts);
}

async function getJson(url, init = {}, http = request) {
  const res = await http(url, init);
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(`${url}: ${httpProblem(res)}`);
  return res.json;
}

// The OSV package a github_release or system_binary pin is tracked as,
// where the upstream publishes one. Go modules at major version 2 or more
// are tracked under their `/vN` path: OpenBao 2.x is
// github.com/openbao/openbao/v2 (the bare path's records match every
// tagged release, fixed or not). OSV misses fixes it cannot map onto a
// package, so every repository's own GitHub advisories are read as well.
const OSV_PACKAGES = {
  'dev.pill.openbao': { ecosystem: 'Go', name: 'github.com/openbao/openbao/v2' },
  'dev.pill.tailscale': { ecosystem: 'Go', name: 'tailscale.com' },
  'dev.pill.replicate': { ecosystem: 'Go', name: 'github.com/replicate/cli' },
  'dev.pill.bitwarden': { ecosystem: 'npm', name: '@bitwarden/cli' },
  'dev.pill.agent-browser': { ecosystem: 'npm', name: 'agent-browser' },
  'dev.pill.stripe-link': { ecosystem: 'npm', name: '@stripe/link-cli' },
  // Pill's vetted PyPI mirror (pill-flighty-mcp) of upstream's own
  // flighty-mcp: OSV and the repository's advisories name upstream's.
  'dev.pill.flighty': { ecosystem: 'PyPI', name: 'flighty-mcp' },
  'dev.pill.betterleaks': { ecosystem: 'Go', name: 'github.com/betterleaks/betterleaks/v2' },
  'dev.pill.osv-scanner': { ecosystem: 'Go', name: 'github.com/google/osv-scanner/v2' },
  'dev.pill.cosign': { ecosystem: 'Go', name: 'github.com/sigstore/cosign/v3' },
  // The release's `yr` is the yara-x-cli crate built on the yara-x library,
  // which carries the advisories.
  'dev.pill.yara-x': { ecosystem: 'crates.io', name: 'yara-x' },
  // The same release is on PyPI, where its advisories are recorded.
  'dev.pill.zizmor': { ecosystem: 'PyPI', name: 'zizmor' },
};

// A package Pill republishes from an upstream that publishes none itself:
// the mirror's version never moves when upstream does, so drift is read
// from the upstream branch's head against the audited commit.
const MIRRORED_UPSTREAMS = {
  'dev.pill.flighty': {
    repo: 'swiftyspiffy/flighty-mcp',
    branch: 'main',
    commit: '9a013a393d3555d21d388ccb7a62bbae9e5d254e',
  },
};

function repoOf(url) {
  const m = /^https:\/\/github\.com\/([^/]+\/[^/#?]+?)(?:\.git)?\/?$/.exec(url ?? '');
  return m?.[1] ?? null;
}

function releaseTag(url) {
  // Everything between `download/` and the asset: a changesets tag
  // (`%40stripe/link-cli%401.7.1`) spans two path parts.
  const m = /\/releases\/download\/(.+)\/[^/]+$/.exec(url ?? '');
  return m ? decodeURIComponent(m[1]) : null;
}

function releaseTagOf(install) {
  return releaseTag(Object.values(install.download_urls ?? {})[0]);
}

async function latestUpstream(m, http = request) {
  const install = m.install ?? {};
  const mirror = MIRRORED_UPSTREAMS[m.id];
  if (mirror) {
    let sha = null;
    try {
      sha = (await getJson(`https://api.github.com/repos/${mirror.repo}/commits/${mirror.branch}`, { headers: GH_HEADERS }, http))?.sha;
    } catch {
      // Unread is unknown, never current.
    }
    if (typeof sha !== 'string' || !/^[0-9a-f]{40}$/.test(sha)) return { error: 'could not read upstream commit' };
    const moved = sha !== mirror.commit;
    return {
      latest: sha.slice(0, 12),
      source: moved ? `https://github.com/${mirror.repo}/compare/${mirror.commit.slice(0, 12)}...${sha.slice(0, 12)}` : `https://github.com/${mirror.repo}/commit/${sha}`,
      update: moved,
    };
  }
  switch (install.strategy) {
    case 'github_release': {
      const repo = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/releases\//.exec(Object.values(install.download_urls ?? {})[0] ?? '')?.[1];
      const tag = releaseTagOf(install);
      if (!repo || !tag) return { error: 'no GitHub release to compare with' };
      // A monorepo tags many products (cli-v…, web-v…, cli@…): compare
      // only with tags of the pinned tag's family.
      const family = tag.replace(/\d[\s\S]*$/, '');
      const rels = await getJson(`https://api.github.com/repos/${repo}/releases?per_page=50`, { headers: GH_HEADERS }, http);
      const next = (rels ?? []).find((r) => !r.draft && !r.prerelease && r.tag_name.startsWith(family) && /\d/.test(r.tag_name.slice(family.length, family.length + 1)));
      return next ? { latest: next.tag_name.slice(family.length), source: `https://github.com/${repo}/releases/tag/${encodeURIComponent(next.tag_name)}` } : { error: `no ${family}* release found` };
    }
    case 'npm': {
      const j = await getJson(`https://registry.npmjs.org/${install.package_spec.replace('/', '%2f')}`, {}, http);
      return { latest: j?.['dist-tags']?.latest, source: `https://www.npmjs.com/package/${install.package_spec}` };
    }
    case 'uv': {
      // A commit of the upstream's repository: its GitHub Releases, never
      // PyPI, where the name may be another project's (telegram-mcp).
      if (gitPinned(install)) {
        const repo = repoOf(m.upstream_repo);
        if (!repo) return { error: 'no upstream repository to compare with' };
        const rels = await getJson(`https://api.github.com/repos/${repo}/releases?per_page=50`, { headers: GH_HEADERS }, http);
        const next = (rels ?? []).find((r) => !r.draft && !r.prerelease && /\d/.test(r.tag_name ?? ''));
        return next ? { latest: next.tag_name.replace(/^[^\d]*/, ''), source: next.html_url ?? `https://github.com/${repo}/releases/tag/${encodeURIComponent(next.tag_name)}` } : { error: 'no release found' };
      }
      const base = packageBaseName(install);
      const j = await getJson(`https://pypi.org/pypi/${base}/json`, {}, http);
      return { latest: j?.info?.version, source: `https://pypi.org/project/${base}/` };
    }
    case 'cargo': {
      const j = await getJson(`https://crates.io/api/v1/crates/${install.package_spec}`, { headers: { 'user-agent': GH_HEADERS['user-agent'] } }, http);
      return { latest: j?.crate?.max_stable_version, source: `https://crates.io/crates/${install.package_spec}` };
    }
    case 'system_binary':
    case 'brew_fallback': {
      const repo = repoOf(m.upstream_repo);
      if (!repo) return { error: 'no upstream repository to compare with' };
      const r = await getJson(`https://api.github.com/repos/${repo}/releases/latest`, { headers: GH_HEADERS }, http);
      return r ? { latest: r.tag_name.replace(/^[^\d]*/, ''), source: r.html_url } : { error: 'no release' };
    }
    default:
      return { latest: null };
  }
}

// A git-pinned uv install is identified on a node by `<id>/<version>` alone
// (the install folder; `uv tool list` reads only the version), so its
// commit must be the one upstream tagged for that version: otherwise a
// changed git_rev under an unchanged version would never reach a node
// that already installed it (#21780 Review 1 P2-1). Resolves
// refs/tags/v{version}, then refs/tags/{version}, dereferences annotated
// tags, and says what is wrong: { error } for a tag that is missing or
// names another commit, { lookup } when GitHub could not be read.
async function gitTagProblem(m, http = request) {
  const install = m.install ?? {};
  if (!gitPinned(install)) return null;
  const repo = repoOf(m.upstream_repo);
  const version = String(install.version ?? '').replace(/^v/, '');
  if (!repo || !version) return { error: 'a git-pinned install needs an upstream_repo on github.com and a version to bind its tag' };
  try {
    let ref = null;
    let tag = null;
    for (const name of [`v${version}`, version]) {
      ref = await getJson(`https://api.github.com/repos/${repo}/git/ref/tags/${encodeURIComponent(name)}`, { headers: GH_HEADERS }, http);
      if (ref) {
        tag = name;
        break;
      }
    }
    if (!ref) return { error: `upstream has no tag v${version} or ${version}: install.version must be a release tag of ${repo}, and install.git_rev its commit` };
    let object = ref.object ?? {};
    // An annotated tag points at a tag object; follow it (nested tags too) to its commit.
    for (let depth = 0; object.type === 'tag' && depth < 4; depth++) {
      const t = await getJson(`https://api.github.com/repos/${repo}/git/tags/${object.sha}`, { headers: GH_HEADERS }, http);
      if (!t) return { lookup: `tag ${tag} of ${repo}: its tag object ${object.sha} could not be read` };
      object = t.object ?? {};
    }
    if (object.type !== 'commit' || !/^[0-9a-f]{40}$/.test(object.sha ?? '')) return { error: `tag ${tag} of ${repo} does not name a commit` };
    if (object.sha !== install.git_rev) return { error: `tag ${tag} of ${repo} is commit ${object.sha}, not install.git_rev ${install.git_rev}: a new commit needs a new version (a node keeps <id>/<version> once installed)` };
    return null;
  } catch (err) {
    return { lookup: `tags of ${repo}: ${err.message}` };
  }
}

// Every git-pinned entry's tag binding: a mismatch or a missing tag makes the
// entry invalid; an unread tag is a failed lookup, never a pass.
async function gitTagChecks(entries, http = request) {
  for (const e of entries) {
    const why = await gitTagProblem(e.manifest, http);
    if (why?.error) e.errors.push(why.error);
    if (why?.lookup) newAdvisory(e).errors.push(why.lookup);
  }
}

// The version advisories are checked against: the pin, or a test override.
function auditedVersion(e) {
  return (opts.overrides.get(e.folder) ?? e.manifest.install?.version ?? '').replace(/^v/, '') || null;
}

function osvQuery(e) {
  const install = e.manifest.install ?? {};
  const version = auditedVersion(e);
  if (!version) return null;
  if (install.strategy === 'npm') return { package: { ecosystem: 'npm', name: install.package_spec }, version };
  // A git-pinned uv install: OSV is asked about the commit, never the PyPI
  // name (another project's). A --version-override names no commit: none.
  if (gitPinned(install)) return opts.overrides.has(e.folder) || !/^[0-9a-f]{40}$/.test(install.git_rev ?? '') ? null : { commit: install.git_rev };
  if (install.strategy === 'uv') return { package: { ecosystem: 'PyPI', name: packageBaseName(install) }, version };
  if (install.strategy === 'cargo') return { package: { ecosystem: 'crates.io', name: install.package_spec }, version };
  const pkg = OSV_PACKAGES[e.manifest.id];
  return pkg ? { package: pkg, version } : null;
}

// Every OSV query for an integration: its own package, and for a package
// install whose OSV_PACKAGES entry names another package (a mirror of
// upstream's), that one too, at the same version.
function osvQueries(e) {
  const q = osvQuery(e);
  const key = (p) => `${p.ecosystem}:${p.ecosystem === 'PyPI' ? normalizePython(p.name) : p.name}`;
  let out = [];
  if (q && !q.package) out = [q]; // a commit query names no package to pair a mirror's with
  else if (q) {
    const extra = OSV_PACKAGES[e.manifest.id];
    const packaged = ['npm', 'uv', 'cargo'].includes(e.manifest.install?.strategy);
    out = packaged && extra && key(extra) !== key(q.package) ? [q, { package: extra, version: q.version }] : [q];
  }
  // Each install.with pin of a uv install, at its own exact version: the
  // packages installed beside it are watched as it is. Only well-formed
  // pins (uvWithProblems refuses the rest); never one already asked.
  if (e.manifest.install?.strategy === 'uv' && Array.isArray(e.manifest.install.with)) {
    const asked = new Set(out.filter((x) => x.package).map((x) => key(x.package)));
    for (const pin of e.manifest.install.with) {
      if (typeof pin !== 'string' || !UV_WITH_PIN.test(pin)) continue;
      const [name, version] = pin.split('==');
      const pkg = { ecosystem: 'PyPI', name };
      if (asked.has(key(pkg))) continue;
      asked.add(key(pkg));
      out.push({ package: pkg, version });
    }
  }
  return out;
}

function newAdvisory(e) {
  return (e.advisory ??= { version: auditedVersion(e), sources: [], hits: [], errors: [] });
}

// OSV, all queries in batches, following each result's next_page_token.
// Any HTTP error, a missing `results`, or a count that does not match
// marks those integrations' lookups as failed.
async function osvAdvisories(entries, http = request) {
  let pending = entries.flatMap((e) => osvQueries(e).map((q) => [e, q, null]));
  const asked = [...new Set(pending.map(([e]) => e))];
  for (const e of asked) newAdvisory(e).sources.push('OSV');
  const found = new Map(asked.map((e) => [e, new Set()]));
  const failAll = (rows, why) => {
    for (const e of new Set(rows.map(([e]) => e))) newAdvisory(e).errors.push(why);
  };
  for (let round = 0; pending.length && round < 20; round++) {
    let res;
    try {
      res = await http('https://api.osv.dev/v1/querybatch', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ queries: pending.map(([, q, token]) => (token ? { ...q, page_token: token } : q)) }),
      });
    } catch (err) {
      res = { ok: false, status: 0, error: err.message };
    }
    const results = res.ok ? res.json?.results : null;
    if (!Array.isArray(results) || results.length !== pending.length) {
      const why = res.ok ? 'OSV answered without a result for every query' : `OSV: ${res.error ?? `HTTP ${res.status}`}`;
      failAll(pending, why);
      return;
    }
    const again = [];
    results.forEach((r, i) => {
      const [e, q] = pending[i];
      for (const v of r?.vulns ?? []) found.get(e).add(v.id);
      if (r?.next_page_token) again.push([e, q, r.next_page_token]);
    });
    pending = again;
  }
  failAll(pending, 'OSV kept paging past 20 rounds');
  for (const [e, ids] of found) {
    for (const id of ids) {
      let v = null;
      try {
        v = await getJson(`https://api.osv.dev/v1/vulns/${encodeURIComponent(id)}`, {}, http);
      } catch {
        // The id is enough to report; details are a courtesy.
      }
      const cves = (v?.aliases ?? []).filter((a) => a.startsWith('CVE-'));
      newAdvisory(e).hits.push({ id, source: 'OSV', summary: v?.summary ?? '', cves, url: `https://osv.dev/vulnerability/${id}` });
    }
  }
}

// The names a repository advisory's package may carry for this integration.
// A package install (npm, uv, cargo, brew) is only that package (or its OSV
// name): a monorepo's other products (PostHog's server next to
// posthog-cli) are not it. An advisory that names no package matches a
// package install only when it names no ecosystem either, or the install's
// own (GHSA-wqqw is ecosystem "posthog", the server, with no package name). A downloaded or system binary also answers to
// its binary and repository names (OpenBao's advisories name "openbao").
function packageNames(e) {
  const m = e.manifest;
  const repo = repoOf(m.upstream_repo);
  if (m.install?.package_spec) {
    const base = packageBaseName(m.install);
    const names = new Set([base, OSV_PACKAGES[m.id]?.name].filter(Boolean).map((n) => n.toLowerCase()));
    // pip advisories may write a PyPI name in any of its spellings, and a
    // mirror's upstream advisories name upstream's own package.
    if (m.install.strategy === 'uv') for (const n of [base, OSV_PACKAGES[m.id]?.name].filter(Boolean)) names.add(normalizePython(n));
    return { names, goPrefix: null };
  }
  const names = new Set([m.install?.package_spec, OSV_PACKAGES[m.id]?.name, m.binary_name, repo?.split('/')[1]].filter(Boolean).map((n) => n.toLowerCase()));
  return { names, goPrefix: repo ? `github.com/${repo}`.toLowerCase() : null };
}

// GitHub's advisory ecosystem for each package strategy.
const GH_ECOSYSTEMS = { npm: 'npm', uv: 'pip', cargo: 'rust' };

function packageMatches(e, pkg) {
  const name = (pkg?.name ?? '').toLowerCase();
  if (!name) {
    const install = e.manifest.install;
    if (!install?.package_spec) return true;
    const eco = (pkg?.ecosystem ?? '').toLowerCase();
    const own = GH_ECOSYSTEMS[install.strategy];
    return !eco || !own || eco === own;
  }
  const { names, goPrefix } = packageNames(e);
  if (e.manifest.install?.strategy === 'uv' && names.has(normalizePython(name))) return true;
  return names.has(name) || (goPrefix && (name === goPrefix || name.startsWith(`${goPrefix}/`)));
}

// Upstream repositories that are not public, by integration id: the package
// names one as its source, and GitHub answers 404 to everyone outside. That
// 404 is then no failed lookup, as long as OSV tracks the package; it is
// still reported, as not read. The repository is asked every time all the
// same, so its advisories count from the day it opens, and any other error
// still fails. Only for one its AUDIT.md says is not public, never for one
// that moved (fix `upstream_repo`).
const PRIVATE_UPSTREAMS = {
  // npm's `appdrop` names expo/appdrop, which is not public.
  'dev.pill.appdrop': 'expo/appdrop',
};

// A PRIVATE_UPSTREAMS rule that no longer matches its package, checked
// offline too.
function privateUpstreamProblems(manifest, audit, table = PRIVATE_UPSTREAMS) {
  const repo = table[manifest.id];
  if (!repo) return [];
  const out = [];
  if (repoOf(manifest.upstream_repo) !== repo) out.push(`PRIVATE_UPSTREAMS names ${repo}, not the upstream repository ${manifest.upstream_repo ?? '(none)'}: drop the rule`);
  if (!osvQuery({ manifest })) out.push(`PRIVATE_UPSTREAMS names ${repo}, but OSV does not track this install: nothing would answer for its advisories`);
  if (!audit?.includes('repository is not public')) out.push(`PRIVATE_UPSTREAMS names ${repo}, and AUDIT.md does not say its "repository is not public"`);
  return out;
}

// Every published, unwithdrawn advisory in the upstream repository that
// affects the audited version. Follows pagination; any error fails closed.
async function repoAdvisories(entries, http = request, table = PRIVATE_UPSTREAMS) {
  for (const e of entries) {
    const repo = repoOf(e.manifest.upstream_repo);
    const version = auditedVersion(e);
    if (!repo || !version) continue;
    const adv = newAdvisory(e);
    adv.sources.push('GitHub');
    let url = `https://api.github.com/repos/${repo}/security-advisories?per_page=100`;
    try {
      for (let page = 0; url; page++) {
        if (page >= 20) throw new Error('more than 20 pages');
        const res = await http(url, { headers: GH_HEADERS });
        if (res.status === 404 && page === 0 && table[e.manifest.id] === repo && adv.sources.includes('OSV')) {
          adv.sources = adv.sources.filter((x) => x !== 'GitHub');
          adv.notRead = `${repo} is not public`;
          break;
        }
        if (!res.ok || !Array.isArray(res.json)) throw new Error(res.ok ? 'the answer is not a list' : httpProblem(res));
        for (const a of res.json) {
          if (a.state && a.state !== 'published') continue;
          if (a.withdrawn_at) continue;
          const vulns = (a.vulnerabilities ?? []).filter((v) => packageMatches(e, v.package));
          if (!(a.vulnerabilities ?? []).length) {
            adv.hits.push({ id: a.ghsa_id, source: 'GitHub', summary: a.summary ?? '', cves: a.cve_id ? [a.cve_id] : [], url: a.html_url, note: 'no affected versions listed' });
            continue;
          }
          const results = vulns.map((v) => affects(version, v)).filter((r) => r.hit);
          if (results.length) {
            adv.hits.push({ id: a.ghsa_id, source: 'GitHub', summary: a.summary ?? '', cves: a.cve_id ? [a.cve_id] : [], url: a.html_url, severity: a.severity, note: results.find((r) => r.note)?.note });
          }
        }
        url = res.next;
      }
    } catch (err) {
      adv.errors.push(`GitHub advisories for ${repo}: ${err.message}`);
    }
  }
}

// Advisories a database files under an integration's package that are not
// about it, by integration id: each entry names the exact audited version it
// was checked for (any other version is checked afresh), every id and CVE
// the record goes by, and why, as its AUDIT.md says. A match is still
// reported, as not affected, and never counts toward --fail-on-advisory or
// the tracking issue. Only for a record that names the wrong project, never
// for a real advisory judged unreachable.
const NOT_AFFECTED = {
  // ComfyUI-Manager's config.ini CRLF injection (fixed in Manager 3.39.2 and
  // 4.0.5), which OSV's PyPI record files under `comfy-cli` with Manager's
  // own version ranges. comfy-cli has no such handler (comfyui/AUDIT.md).
  'dev.pill.comfyui': [{ version: '1.32.0', ids: ['GHSA-562r-8445-54r2', 'PYSEC-2026-1260', 'CVE-2026-22777'], why: 'filed under comfy-cli; it is ComfyUI-Manager\'s (comfyui/AUDIT.md)' }],
};

// A NOT_AFFECTED rule that no longer matches its package, checked offline
// too: its version must be the manifest's pin (a pin bump re-audits it, and
// the stale rule is dropped), and AUDIT.md must name every id it clears.
function notAffectedProblems(manifest, audit, table = NOT_AFFECTED) {
  const out = [];
  const pinned = (manifest.install?.version ?? '').replace(/^v/, '');
  for (const rule of table[manifest.id] ?? []) {
    if (rule.version !== pinned) out.push(`NOT_AFFECTED clears ${rule.ids.join(', ')} for ${rule.version}, not the pinned ${pinned || 'version (none)'}: re-audit it, then update or drop the rule`);
    const missing = rule.ids.filter((id) => !audit?.includes(id));
    if (missing.length) out.push(`NOT_AFFECTED clears ${missing.join(', ')}, which AUDIT.md does not name`);
  }
  return out;
}

// Moves the hits `table` clears for this exact version to `notAffected`.
function applyNotAffected(e, table = NOT_AFFECTED) {
  const a = e.advisory;
  if (!a) return;
  const rules = (table[e.manifest?.id] ?? []).filter((r) => r.version === a.version);
  const cleared = (h) => rules.find((r) => r.ids.includes(h.id) || h.cves.some((c) => r.ids.includes(c)));
  a.notAffected = [...(a.notAffected ?? []), ...a.hits.filter(cleared).map((h) => ({ ...h, note: cleared(h).why }))];
  a.hits = a.hits.filter((h) => !cleared(h));
}

async function advisories(entries, http = request, table = NOT_AFFECTED, privateUpstreams = PRIVATE_UPSTREAMS) {
  await osvAdvisories(entries, http);
  await repoAdvisories(entries, http, privateUpstreams);
  for (const e of entries) {
    if (!e.advisory) continue;
    // One advisory listed by OSV and by the repository is one finding.
    const seen = new Map();
    for (const h of e.advisory.hits) {
      const key = h.cves[0] ?? h.id;
      if (!seen.has(key)) seen.set(key, h);
    }
    e.advisory.hits = [...seen.values()];
    applyNotAffected(e, table);
  }
}

// ---------------------------------------------------------- provenance

// What each upstream publishes about how its pinned files were built:
// GitHub artifact attestations and Sigstore/SLSA files on the release, npm
// provenance, PyPI's PEP 740 attestations. This reports what is published
// and that it names the pinned file; it verifies no signature. Many
// upstreams publish nothing, so nothing here fails an audit unless
// --require-provenance asks. `none` is only ever an answer: a lookup that
// failed is `unknown`.
const PROVENANCE_STATUSES = ['attested', 'pep740_attested', 'sigstore_asset', 'registry_signed_only', 'none', 'unknown', 'not_applicable'];
const PROVENANCE_FOUND = new Set(['attested', 'pep740_attested', 'sigstore_asset']);
const SLSA_PROVENANCE = 'https://slsa.dev/provenance/';
// GitHub requests left for the tracking issue, which is written last with
// the same token.
const GH_RESERVE = 10;
const BUNDLE_MOST = 32 * 1024 * 1024;
// How long all provenance lookups together may take. The reports are written
// after them, inside a job of 15 minutes: what is left then is unknown.
const PROVENANCE_BUDGET_MS = 3 * 60_000;

// The same GET asked twice in a run (the release list, an npm package, an
// install shared by several integrations) is one request.
function memoized(http) {
  const seen = new Map();
  return (url, init = {}) => {
    if (init.method && init.method !== 'GET') return http(url, init);
    if (!seen.has(url)) seen.set(url, http(url, init));
    return seen.get(url);
  };
}

async function eachLimited(list, most, run) {
  const queue = [...list];
  await Promise.all(Array.from({ length: most }, async () => {
    while (queue.length) await run(queue.shift());
  }));
}

// A raw Snappy block, which is how GitHub stores attestation bundles
// (`*.json.sn`). Node has no decoder for it. Throws on anything malformed.
function unsnappy(b) {
  let p = 0, size = 0;
  for (let shift = 0; ; shift += 7) {
    if (p >= b.length || shift > 28) throw new Error('bad snappy length');
    size += (b[p] & 0x7f) * 2 ** shift;
    if (b[p++] < 0x80) break;
  }
  if (size > BUNDLE_MOST) throw new Error('snappy block is too large');
  const out = Buffer.alloc(size);
  let q = 0;
  const number = (bytes) => {
    if (p + bytes > b.length) throw new Error('snappy block is cut short');
    const n = b.readUIntLE(p, bytes);
    p += bytes;
    return n;
  };
  while (p < b.length) {
    const tag = b[p++];
    const kind = tag & 3;
    if (kind === 0) {
      let len = tag >> 2;
      if (len >= 60) len = number(len - 59);
      len++;
      if (p + len > b.length || q + len > size) throw new Error('snappy literal runs past the end');
      b.copy(out, q, p, p + len);
      p += len;
      q += len;
      continue;
    }
    const len = kind === 1 ? ((tag >> 2) & 7) + 4 : (tag >> 2) + 1;
    const offset = kind === 1 ? ((tag >> 5) << 8) | number(1) : number(kind === 2 ? 2 : 4);
    if (!offset || offset > q || q + len > size) throw new Error('snappy copy is out of range');
    // Byte by byte: a copy may overlap what it is writing.
    for (let i = 0; i < len; i++, q++) out[q] = out[q - offset];
  }
  if (q !== size) throw new Error('snappy block is cut short');
  return out;
}

// GitHub, stopping at the rate limit: every later lookup is then unknown
// without being asked. The limit on anonymous requests is another one, and
// stops only the lookup that met it.
async function githubGet(ctx, url) {
  if (ctx.limited) throw new Error(ctx.limited);
  const res = await ctx.http(url, { headers: GH_HEADERS });
  if (!res.anonymous && (res.status === 429 || (!res.ok && /rate limit/i.test(res.json?.message ?? '')))) ctx.limited = 'GitHub rate limit reached';
  else if (typeof res.remaining === 'number' && res.remaining <= GH_RESERVE) ctx.limited = 'GitHub rate limit nearly reached';
  if (!res.ok && res.status !== 404) throw new Error(`${url}: ${httpProblem(res)}`);
  return res;
}

// The bundle of one attestation: inline, or (as GitHub answers today) at a
// signed storage address. That address carries a signature in its query, so
// no error may repeat it, and it is asked without the GitHub token.
async function attestationBundle(ctx, a) {
  if (a?.bundle) return a.bundle;
  let where;
  try {
    where = new URL(a?.bundle_url);
  } catch {
    throw new Error('an attestation has no bundle');
  }
  if (where.protocol !== 'https:') throw new Error('an attestation bundle is not on https');
  // One attestation covers a release's every file: read it once, whatever
  // signature each answer gives its address.
  const key = where.origin + where.pathname;
  if (!ctx.bundles.has(key)) {
    ctx.bundles.set(key, (async () => {
      let res;
      try {
        res = await ctx.http(where.href, { most: BUNDLE_MOST });
      } catch {
        throw new Error(ctx.expired ?? 'an attestation bundle could not be read');
      }
      if (!res.ok) throw new Error(`an attestation bundle could not be read: HTTP ${res.status}`);
      if (!res.body) throw new Error('an attestation bundle is too large');
      const raw = where.pathname.endsWith('.sn') ? unsnappy(res.body) : res.body;
      return JSON.parse(raw.toString('utf8'));
    })());
  }
  return ctx.bundles.get(key);
}

// The in-toto statement a base64 payload holds.
function statementOf(payload) {
  const s = JSON.parse(Buffer.from(payload, 'base64').toString('utf8'));
  if (typeof s?.predicateType !== 'string') throw new Error('an attestation has no predicate type');
  return s;
}

function namesSha256(statement, sha256) {
  return (Array.isArray(statement.subject) ? statement.subject : []).some((x) => x?.digest?.sha256 === sha256);
}

// Who a bundle's certificate says signed it, and the CA that issued it.
function signerOf(bundle) {
  try {
    const m = bundle.verificationMaterial;
    const cert = new X509Certificate(Buffer.from((m.certificate ?? m.x509CertificateChain.certificates[0]).rawBytes, 'base64'));
    return { signer: /URI:([^,\s]+)/.exec(cert.subjectAltName ?? '')?.[1] ?? null, issuer: /^O=(.+)$/m.exec(cert.issuer)?.[1].replaceAll('\\', '') ?? null };
  } catch {
    return { signer: null, issuer: null };
  }
}

// The workflow a SLSA provenance predicate says built it (v1, then v0.2).
function workflowOf(predicate) {
  const w = predicate?.buildDefinition?.externalParameters?.workflow;
  if (typeof w?.repository === 'string' && typeof w.path === 'string') return `${w.repository.replace(/^https:\/\/github\.com\//, '')}/${w.path}${typeof w.ref === 'string' ? `@${w.ref}` : ''}`;
  const c = predicate?.invocation?.configSource;
  if (typeof c?.uri === 'string') return `${c.uri.replace(/^git\+https:\/\/github\.com\//, '')}${typeof c.entryPoint === 'string' ? ` ${c.entryPoint}` : ''}`;
  const builder = predicate?.runDetails?.builder?.id ?? predicate?.builder?.id;
  return typeof builder === 'string' ? builder : null;
}

const unique = (list) => [...new Set(list.filter((x) => x !== null && x !== undefined))];

// One pinned file's GitHub attestations. Only SLSA provenance makes it
// `attested`: GitHub itself attests every file of an immutable release
// (predicate in-toto.io/attestation/release), which says nothing about how
// it was built.
async function assetAttestations(ctx, repo, sha256) {
  const out = { attestations: 0, predicate_types: [], workflows: [], signers: [], issuers: [], errors: [] };
  try {
    let url = `https://api.github.com/repos/${repo}/attestations/sha256:${sha256}?per_page=100`;
    for (let page = 0; url; page++) {
      if (page >= 5) throw new Error(`attestations of ${repo}: more than 5 pages`);
      const res = await githubGet(ctx, url);
      if (res.status === 404) break;
      if (!Array.isArray(res.json?.attestations)) throw new Error(`attestations of ${repo}: the answer has no list`);
      for (const a of res.json.attestations) {
        try {
          const bundle = await attestationBundle(ctx, a);
          const statement = statementOf(bundle?.dsseEnvelope?.payload);
          if (!namesSha256(statement, sha256)) throw new Error('an attestation does not name the pinned SHA-256');
          out.attestations++;
          out.predicate_types.push(statement.predicateType);
          if (!statement.predicateType.startsWith(SLSA_PROVENANCE)) continue;
          const { signer, issuer } = signerOf(bundle);
          out.workflows.push(workflowOf(statement.predicate));
          out.signers.push(signer);
          out.issuers.push(issuer);
        } catch (err) {
          out.errors.push(`attestations of ${repo}: ${err.message}`);
        }
      }
      url = res.next;
    }
  } catch (err) {
    out.errors.push(err.message);
  }
  for (const k of ['predicate_types', 'workflows', 'signers', 'issuers', 'errors']) out[k] = unique(out[k]);
  return out;
}

const SIDECAR = /(?:\.sigstore\.json|\.intoto\.jsonl)$/;

// Which of a release's files the name of a Sigstore/SLSA file says it is for:
// its own (`tool.tar.gz.sigstore.json`), a group's, or every one for the
// checksum list's. None when the name says nothing (`multiple.intoto.jsonl`,
// but also `sbom.intoto.jsonl`): what it names inside decides then.
function sidecarNames(sidecar, files) {
  const stem = sidecar.replace(SIDECAR, '');
  if (/sums?\b|checksum/i.test(stem)) return files;
  if (files.includes(stem)) return [stem];
  const group = files.filter((f) => f.startsWith(stem));
  if (group.length) return group;
  // A second one for a file (`tool-linux-amd64-kms`) is that file's.
  return files.filter((f) => stem.startsWith(f)).sort((a, b) => b.length - a.length).slice(0, 1);
}

// The SHA-256 sums a Sigstore/SLSA file names: one bundle, or one bundle or
// DSSE envelope a line. A bundle that signs a file directly names that one.
function sidecarSums(text) {
  let docs;
  try {
    docs = [JSON.parse(text)];
  } catch {
    docs = text.split('\n').filter((l) => l.trim()).map((l) => JSON.parse(l));
  }
  return new Set(docs.flatMap((d) => {
    const digest = d?.messageSignature?.messageDigest?.digest;
    if (digest) return [Buffer.from(digest, 'base64').toString('hex')];
    const { subject } = statementOf((d?.dsseEnvelope ?? d)?.payload);
    return (Array.isArray(subject) ? subject : []).map((x) => x?.digest?.sha256);
  }));
}

async function readSidecar(ctx, repo, tag, name) {
  const at = tag.split('/').map(encodeURIComponent).join('/');
  try {
    const res = await ctx.http(`https://github.com/${repo}/releases/download/${at}/${encodeURIComponent(name)}`, { most: BUNDLE_MOST });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    if (!res.body) throw new Error('too large');
    return sidecarSums(res.body.toString('utf8'));
  } catch (err) {
    throw new Error(`${name} of ${repo}: ${err.message}`);
  }
}

// The file names on the pinned release: from the release list the audit
// already read, or else the release itself.
async function releaseFiles(ctx, repo, tag) {
  const list = await githubGet(ctx, `https://api.github.com/repos/${repo}/releases?per_page=50`);
  let release = Array.isArray(list.json) ? list.json.find((r) => r.tag_name === tag) : null;
  release ??= (await githubGet(ctx, `https://api.github.com/repos/${repo}/releases/tags/${encodeURIComponent(tag)}`)).json;
  if (!Array.isArray(release?.assets)) throw new Error(`release ${tag} of ${repo} could not be read`);
  return release.assets.map((a) => a.name);
}

// The GitHub release a pinned file is on: its own, which may be a mirror's
// rather than upstream's. A vendor's own host has none, and is looked up in
// upstream's repository.
function releaseOf(m, url) {
  const repo = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/releases\/download\//.exec(url ?? '')?.[1];
  return repo ? { repo, tag: releaseTag(url) } : { repo: repoOf(m.upstream_repo), tag: null };
}

async function githubProvenance(m, ctx) {
  const install = m.install;
  const urls = Object.entries(install.download_urls ?? {});
  const { repo } = releaseOf(m, urls[0]?.[1]);
  if (!repo) return { status: 'not_applicable', summary: `released on ${hostOf(urls[0]?.[1]) ?? 'no known host'}, not GitHub`, errors: [] };
  if (!urls.length) return { status: 'unknown', summary: 'no pinned files to look up', errors: ['install.download_urls is empty'] };
  const errors = [];
  // Each release's file list, read once however many pinned files are on it.
  const releases = new Map();
  const releaseAt = async ({ repo: from, tag }) => {
    const key = `${from}@${tag}`;
    if (!releases.has(key)) {
      // A vendor's own host has no release file list to read.
      let names = [];
      let unread = false;
      if (tag) {
        try {
          names = await releaseFiles(ctx, from, tag);
        } catch (err) {
          errors.push(err.message);
          unread = true;
        }
      }
      const files = names.filter((n) => !SIDECAR.test(n));
      releases.set(key, { unread, sidecarFiles: names.filter((n) => SIDECAR.test(n)).map((name) => ({ name, about: sidecarNames(name, files), sums: null })) });
    }
    return releases.get(key);
  };
  const assets = [];
  for (const [platform, url] of urls) {
    const at = releaseOf(m, url);
    const { unread, sidecarFiles } = await releaseAt(at);
    const sha256 = install.sha256?.[platform];
    const file = decodeURIComponent(url.slice(url.lastIndexOf('/') + 1));
    const problem = !at.repo ? `${platform} is on ${hostOf(url)}, with no GitHub repository to look it up in` : /^[0-9a-f]{64}$/.test(sha256 ?? '') ? null : `${platform} has no pinned SHA-256`;
    const a = problem ? { attestations: 0, predicate_types: [], workflows: [], signers: [], issuers: [], errors: [problem] } : await assetAttestations(ctx, at.repo, sha256);
    const attested = a.predicate_types.some((t) => t.startsWith(SLSA_PROVENANCE));
    const sidecars = sidecarFiles.filter((x) => x.about.includes(file)).map((x) => x.name);
    // Read what no name settles, once for the release and only if it matters.
    if (!attested && !a.errors.length && !sidecars.length) {
      for (const x of sidecarFiles.filter((y) => !y.about.length)) {
        try {
          x.sums ??= readSidecar(ctx, at.repo, at.tag, x.name);
          if ((await x.sums).has(sha256)) sidecars.push(x.name);
        } catch (err) {
          a.errors.push(err.message);
        }
      }
    }
    const status = attested ? 'attested' : a.errors.length ? 'unknown' : sidecars.length ? 'sigstore_asset' : unread ? 'unknown' : 'none';
    errors.push(...a.errors);
    assets.push({ platform, file, repo: at.repo, tag: at.tag, sha256, status, attestations: a.attestations, predicate_types: a.predicate_types, workflows: a.workflows, signers: a.signers, issuers: a.issuers, sidecars });
  }
  // The integration is as good as its worst pinned file.
  const count = (s) => assets.filter((a) => a.status === s).length;
  const status = ['unknown', 'none', 'sigstore_asset', 'attested'].find((s) => count(s));
  const said = [`${count('attested')}/${assets.length} files with SLSA provenance`];
  if (count('sigstore_asset')) said.push(`${count('sigstore_asset')} with only a Sigstore/SLSA file on the release`);
  if (count('unknown')) said.push(`${count('unknown')} not read`);
  if (status === 'none' && assets.some((a) => a.predicate_types.length && a.status === 'none')) said.push('other attestations only');
  const all = (k) => unique(assets.flatMap((a) => a[k]));
  return { status, summary: said.join(', '), repo, attestations: assets.reduce((n, a) => n + a.attestations, 0), predicate_types: all('predicate_types'), workflows: all('workflows'), signers: all('signers'), issuers: all('issuers'), sidecars: all('sidecars'), assets, errors: unique(errors) };
}

async function npmProvenance(m, ctx) {
  const { package_spec: name, version } = m.install;
  // The address latestUpstream read, so this is the same answer.
  const j = await getJson(`https://registry.npmjs.org/${name.replace('/', '%2f')}`, {}, ctx.http);
  const dist = Object.hasOwn(j?.versions ?? {}, version) ? j.versions[version].dist : null;
  if (!dist) throw new Error(`npm has no ${name}@${version} to read`);
  const signatures = Array.isArray(dist.signatures) ? dist.signatures.length : 0;
  const predicate = dist.attestations?.provenance?.predicateType;
  const attested = typeof predicate === 'string' && predicate.startsWith(SLSA_PROVENANCE);
  const status = attested ? 'attested' : signatures ? 'registry_signed_only' : 'none';
  const summary = attested ? 'npm provenance' : signatures ? 'registry signature only' : 'no attestation or registry signature';
  return { status, summary, predicate_types: typeof predicate === 'string' ? [predicate] : [], attestations_url: dist.attestations?.url ?? null, signatures, errors: [] };
}

async function pypiProvenance(m, ctx) {
  const install = m.install;
  if (gitPinned(install)) return { status: 'not_applicable', summary: 'built from a pinned commit, not PyPI', errors: [] };
  const name = packageBaseName(install);
  const release = await getJson(`https://pypi.org/pypi/${name}/${encodeURIComponent(install.version)}/json`, {}, ctx.http);
  if (!Array.isArray(release?.urls) || !release.urls.length) throw new Error(`PyPI has no files of ${name} ${install.version} to read`);
  // Installs take wheels only, unless allow_scripts lets one build.
  const wheels = release.urls.filter((f) => f.packagetype === 'bdist_wheel');
  const picked = wheels.length && !install.allow_scripts ? wheels : release.urls;
  const files = [];
  const publishers = new Map();
  const errors = [];
  for (const f of picked) {
    const file = { file: f.filename, status: 'none', predicate_types: [] };
    files.push(file);
    try {
      const res = await ctx.http(`https://pypi.org/integrity/${normalizePython(name)}/${encodeURIComponent(install.version)}/${encodeURIComponent(f.filename)}/provenance`, { headers: { accept: 'application/vnd.pypi.integrity.v1+json' } });
      if (res.status === 404) continue;
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      if (!Array.isArray(res.json?.attestation_bundles)) throw new Error('the answer has no attestation_bundles');
      for (const b of res.json.attestation_bundles) {
        const statements = (b.attestations ?? []).map((a) => statementOf(a?.envelope?.statement));
        if (!statements.length) continue;
        if (!statements.every((s) => namesSha256(s, f.digests?.sha256))) throw new Error("an attestation does not name the file's SHA-256");
        file.status = 'pep740_attested';
        file.predicate_types = unique([...file.predicate_types, ...statements.map((s) => s.predicateType)]);
        const { kind, repository, workflow, workflow_filepath, environment } = b.publisher ?? {};
        const who = { kind: kind ?? null, repository: repository ?? null, workflow: workflow ?? workflow_filepath ?? null, environment: environment || null };
        publishers.set(JSON.stringify(who), who);
      }
    } catch (err) {
      file.status = 'unknown';
      errors.push(`PyPI provenance of ${f.filename}: ${err.message}`);
    }
  }
  const count = (s) => files.filter((f) => f.status === s).length;
  const status = ['unknown', 'none', 'pep740_attested'].find((s) => count(s));
  const summary = `${count('pep740_attested')}/${files.length} files with PEP 740 attestations${count('unknown') ? `, ${count('unknown')} not read` : ''}`;
  return { status, summary, predicate_types: unique(files.flatMap((f) => f.predicate_types)), publishers: [...publishers.values()], files, errors };
}

async function provenanceOf(m, ctx) {
  try {
    switch (m.install?.strategy) {
      case 'github_release': return await githubProvenance(m, ctx);
      case 'npm': return await npmProvenance(m, ctx);
      case 'uv': return await pypiProvenance(m, ctx);
      default: return { status: 'not_applicable', summary: `not looked up for ${m.install?.strategy ?? 'no install strategy'}`, errors: [] };
    }
  } catch (err) {
    return { status: 'unknown', summary: 'lookup failed', errors: [err.message] };
  }
}

async function provenance(entries, http = request, budget = PROVENANCE_BUDGET_MS) {
  const ctx = { bundles: new Map(), limited: null, expired: null };
  const stop = new AbortController();
  // Out of time, a lookup still waiting ends and no other is asked.
  const over = new Promise((_, reject) => {
    stop.signal.addEventListener('abort', () => reject(new Error(ctx.expired)));
  });
  over.catch(() => {});
  ctx.http = async (url, init = {}) => {
    if (ctx.expired) throw new Error(ctx.expired);
    return Promise.race([http(url, { ...init, signal: stop.signal }), over]);
  };
  const timer = setTimeout(() => {
    ctx.expired = 'provenance ran out of time';
    stop.abort();
  }, budget);
  try {
    await eachLimited(entries, 8, async (e) => {
      e.provenance = await provenanceOf(e.manifest, ctx);
    });
  } finally {
    clearTimeout(timer);
  }
}

function provenanceLine(entries) {
  const n = (s) => entries.filter((e) => e.provenance?.status === s).length;
  return `provenance: ${PROVENANCE_STATUSES.map((s) => `${n(s)} ${s.replaceAll('_', ' ')}`).join(', ')}`;
}

// Why --require-provenance fails this entry, or null.
function provenanceMissing(e) {
  const p = e.provenance;
  return PROVENANCE_FOUND.has(p?.status) ? null : `${e.folder}: provenance is ${p?.status ?? 'unknown'}${p?.summary ? ` (${p.summary})` : ''}`;
}

// Upstream's own words in a table cell of a public issue: code, so nothing
// in them is a link, a mention or a new column.
function codeCell(text, most = 160) {
  return `\`${String(text).replace(/[`|\\<>\s]+/g, ' ').trim().slice(0, most)}\``;
}

// A link in those cells to an address upstream may have a say in (a release
// tag is part of its page's): what could end the link or the cell is
// percent-encoded. '' for anything but an https address.
function cellLink(text, url) {
  if (!/^https:\/\//.test(url ?? '')) return '';
  return `[${text}](${url.replace(/[^\w:/?#@!$&+,;=.~%-]/gu, (c) => Buffer.from(c).toString('hex').toUpperCase().replace(/../g, '%$&'))})`;
}

// The newest release: its version is upstream's own tag.
function upstreamCell(e) {
  if (e.upstreamError) return `unknown (${errorCell(e.upstreamError)})`;
  if (!e.latest) return '–';
  if (!e.update) return `${codeCell(e.latest)} (current)`;
  const link = cellLink('release', e.source);
  return `**${codeCell(e.latest)}**${link && ` (${link})`}`;
}

// Why a lookup failed, in the same cells: an address and what the server
// said (httpProblem) both fit.
function errorCell(text) {
  return codeCell(text, 400);
}

// A failed lookup in a few words: an address says nothing the row does not,
// and is in the JSON report and the log, as is what came with an HTTP status.
function shortReason(text) {
  return (/https?:\/\/\S+\s+(.+)$/s.exec(text)?.[1] ?? text).replace(/^(HTTP \d{3})\b.*$/s, '$1').slice(0, 80);
}

function provenanceCell(e, offline) {
  const p = e.provenance;
  if (offline || !p) return '–';
  if (p.status === 'not_applicable') return `n/a (${p.summary})`;
  const who = p.publishers ? p.publishers.map((x) => [x.kind, x.repository, x.workflow, x.environment].filter(Boolean).join(' ')) : p.workflows ?? [];
  const lines = [`${p.status === 'unknown' ? '**unknown**' : p.status.replaceAll('_', ' ')}: ${p.summary}`];
  const list = (values) => `${values.slice(0, 3).map((x) => codeCell(x)).join(', ')}${values.length > 3 ? ` and ${values.length - 3} more` : ''}`;
  if (p.predicate_types?.length) lines.push(list(p.predicate_types));
  if (who.length) lines.push(`by ${list(who)}`);
  if (p.sidecars?.length) lines.push(`on the release: ${list(p.sidecars)}`);
  if (p.errors.length) lines.push(`not read: ${list(unique(p.errors.map(shortReason)))}`);
  return lines.join('<br>');
}

// ------------------------------------------------------------- outcome

// What a run means. A lookup error is never "no advisory".
function summarize(entries) {
  return {
    invalid: entries.filter((e) => e.errors.length).length,
    vulnerable: entries.filter((e) => e.advisory?.hits.length).length,
    lookupFailed: entries.filter((e) => e.advisory?.errors.length).length,
    // Not one whose OSV lookup failed too: nothing answered for it.
    osvOnly: entries.filter((e) => e.advisory?.notRead && !e.advisory.errors.length).length,
    updates: entries.filter((e) => e.update).length,
  };
}

// What a run with no failed lookup may say of them: GitHub's advisories for a
// repository that is not public (PRIVATE_UPSTREAMS) were not read.
function answeredLine(s) {
  return `every advisory lookup answered${s.osvOnly ? `, except GitHub's for ${s.osvOnly} whose repository is not public (OSV alone answered)` : ''}`;
}

function exitCode(s, { offline, failOnAdvisory, requireProvenance = false }, entries = []) {
  if (s.invalid) return 1;
  if (!offline && s.lookupFailed) return 4;
  if (failOnAdvisory && s.vulnerable) return 2;
  if (requireProvenance && entries.some(provenanceMissing)) return entries.some((e) => (e.provenance?.status ?? 'unknown') === 'unknown') ? 4 : 6;
  return 0;
}

// The tracking issue: opened or updated while anything needs a person,
// closed only when every lookup worked and nothing is found.
function issueAction(s, existing) {
  if (s.vulnerable || s.updates || s.lookupFailed) return existing ? 'update' : 'open';
  return existing ? 'close' : 'none';
}

// --------------------------------------------------------------- report

function advisoryCell(e, offline) {
  if (offline) return '–';
  const a = e.advisory;
  if (!a) {
    if (e.manifest.runtime?.mode === 'remote_mcp') return 'hosted, not tracked';
    return auditedVersion(e) ? 'not tracked' : 'no version to check';
  }
  const hits = a.hits.map((h) => `[${h.id}](${h.url})${h.cves.length ? ` (${h.cves.join(', ')})` : ''}${h.note ? ` (${codeCell(h.note)})` : ''}`);
  const cleared = (a.notAffected ?? []).map((h) => `not affected: [${h.id}](${h.url}) (${h.note})`);
  if (a.errors.length) return `**unknown**: ${a.errors.map(errorCell).join('; ')}${hits.length ? `<br>${hits.join('<br>')}` : ''}`;
  const notRead = a.notRead ? [`GitHub's not read: ${a.notRead}`] : [];
  return [...(hits.length ? hits : [`none (${a.sources.join(' + ')})`]), ...cleared, ...notRead].join('<br>');
}

function markdown(entries, offline, { provenanceColumn = true } = {}) {
  const s = summarize(entries);
  const lines = ['# Integrations audit', ''];
  lines.push(`${entries.length} integrations checked offline against the schema and packaging rules: ${s.invalid ? `**${s.invalid} invalid**` : 'all valid'}.`);
  if (!offline) {
    lines.push(`${s.updates} with a newer upstream release; ${s.vulnerable} with an advisory against the audited version; ${s.lookupFailed ? `**${s.lookupFailed} whose advisory lookup failed (result unknown)**` : answeredLine(s)}.`);
    if (opts.overrides.size) lines.push('', `Test run: advisories checked against overridden versions (${[...opts.overrides].map(([f, v]) => `${f}=${v}`).join(', ')}).`);
    lines.push('', 'Nothing here changes a manifest: re-pin a version and its SHA-256 sums in a reviewed pull request.');
  }
  lines.push('', `${triggerCoverageLine(triggerCoverage(entries)).replace('triggers:', 'Triggers:')}.`);
  if (!offline) lines.push('', `${provenanceLine(entries).replace('provenance:', 'Provenance:')}. This is what each upstream publishes for the pinned version; signatures are not verified here.`);
  const column = (cell) => (provenanceColumn ? ` ${cell} |` : '');
  lines.push('', `| Integration | Pinned | Upstream | Advisories |${column('Provenance')} Manifest |`, `|---|---|---|---|${provenanceColumn ? '---|' : ''}---|`);
  for (const e of entries) {
    const override = opts.overrides.get(e.folder);
    const pinned = (e.manifest.install?.version ?? (e.manifest.runtime?.mode === 'remote_mcp' ? 'hosted' : 'node’s own')) + (override ? ` (audited as ${override})` : '');
    const upstream = offline ? '–' : upstreamCell(e);
    const manifest = e.errors.length ? `${e.errors.length} problem(s)` : e.warnings.length ? `ok, ${e.warnings.length} warning(s)` : 'ok';
    lines.push(`| ${e.manifest.name ?? e.folder} | ${pinned} | ${upstream} | ${advisoryCell(e, offline)} |${column(provenanceCell(e, offline))} ${manifest} |`);
  }
  for (const e of entries.filter((x) => x.errors.length || x.warnings.length)) {
    lines.push('', `## ${e.folder}`, '', ...e.errors.map((x) => `- ${x}`), ...e.warnings.map((x) => `- warning: ${x}`));
  }
  return lines.join('\n') + '\n';
}

function jsonReport(entries) {
  return JSON.stringify(entries.map(({ manifest, ...rest }) => ({ id: manifest.id, version: manifest.install?.version ?? null, ...rest })), null, 2) + '\n';
}

// GitHub refuses an issue body over 65,536 characters, and with it the day's
// advisories.
const ISSUE_MOST = 60_000;

// The report as the tracking issue holds it. One too long gives up its
// provenance column first, then its last rows, with those that need a person
// moved to the top.
function issueBody(entries, most = ISSUE_MOST) {
  const full = markdown(entries, false);
  if (full.length <= most) return full;
  const { GITHUB_SERVER_URL: server, GITHUB_REPOSITORY: repo, GITHUB_RUN_ID: run } = process.env;
  const where = server && repo && run ? `[this run](${server}/${repo}/actions/runs/${run})` : 'the workflow run';
  const note = (what) => `\n${what} to fit an issue: the full report is in the \`integrations-audit\` artifact of ${where}.\n`;
  const noColumn = markdown(entries, false, { provenanceColumn: false }) + note('The provenance column is left out');
  if (noColumn.length <= most) return noColumn;
  const rank = (e) => (e.advisory?.hits.length ? 0 : e.advisory?.errors.length || e.errors.length ? 1 : e.update ? 2 : 3);
  const sorted = markdown([...entries].sort((a, b) => rank(a) - rank(b)), false, { provenanceColumn: false });
  const footer = note('The provenance column and the last rows are left out');
  return sorted.slice(0, sorted.lastIndexOf('\n', most - footer.length - 1) + 1) + footer;
}

async function reportIssue(entries, s, http = request) {
  const repo = process.env.GITHUB_REPOSITORY, token = process.env.GITHUB_TOKEN;
  if (!repo || !token) throw new Error('--report-issue needs GITHUB_REPOSITORY and GITHUB_TOKEN');
  const title = 'Integrations: upstream releases and advisories';
  const body = issueBody(entries);
  const h = { ...GH_HEADERS, 'content-type': 'application/json' };
  const call = async (url, init) => {
    const res = await http(url, init);
    if (!res.ok) throw new Error(`issue report: ${init?.method ?? 'GET'} ${url}: HTTP ${res.status}`);
    return res.json;
  };
  const open = await call(`https://api.github.com/repos/${repo}/issues?state=open&labels=integrations-audit&per_page=100`, { headers: h });
  const existing = (open ?? []).find((i) => i.title === title);
  const action = issueAction(s, existing);
  if (action === 'close') {
    await call(`https://api.github.com/repos/${repo}/issues/${existing.number}/comments`, { method: 'POST', headers: h, body: JSON.stringify({ body: `${answeredLine(s).replace('every', 'Every')}. Every pinned integration is current and none has a known advisory. Closing.` }) });
    await call(`https://api.github.com/repos/${repo}/issues/${existing.number}`, { method: 'PATCH', headers: h, body: JSON.stringify({ state: 'closed' }) });
  } else if (action === 'update') {
    await call(`https://api.github.com/repos/${repo}/issues/${existing.number}`, { method: 'PATCH', headers: h, body: JSON.stringify({ body }) });
    if (s.lookupFailed) await call(`https://api.github.com/repos/${repo}/issues/${existing.number}/comments`, { method: 'POST', headers: h, body: JSON.stringify({ body: `Advisory lookup failed for ${s.lookupFailed} integration(s) on this run: their state is unknown (see the table).` }) });
  } else if (action === 'open') {
    await call(`https://api.github.com/repos/${repo}/issues`, { method: 'POST', headers: h, body: JSON.stringify({ title, body, labels: ['integrations-audit'] }) });
  }
  return action;
}

// Every integration id in the catalog under `root`, by folder, whatever
// `--only` picked: `instead` may name one outside the subset. Dropped
// folders are no integration; a folder whose manifest is missing or is not
// JSON is skipped here (its own entry says so when it is picked), so one
// broken manifest never fails another's `--only` run.
function catalogIdsOf(root) {
  const catalog = new Map();
  for (const d of readdirSync(root, { withFileTypes: true })) {
    if (!d.isDirectory() || DROPPED.has(d.name)) continue;
    let id;
    try {
      id = JSON.parse(readFileSync(join(root, d.name, 'pill-plugin.json'), 'utf8'))?.id;
    } catch {
      continue;
    }
    if (typeof id === 'string' && !catalog.has(id)) catalog.set(id, d.name);
  }
  return catalog;
}

// What is wrong with a manifest's `instead`, its own and each of its ways'
// in (`auth.providers[].instead`): it names an integration in the catalog,
// and never this one. A way's `says` is one whole sentence, as the sheet
// draws it by itself; the manifest's own stops before the other's name.
function insteadProblem(manifest, catalogIds) {
  const wrongId = (at, other) => {
    if (other === manifest.id) return `${at}.id ${other} is this integration: it names another one, never this one`;
    if (!catalogIds.has(other)) return `${at}.id ${other} is no integration here`;
    return null;
  };
  const wrong = [];
  const own = manifest?.instead?.id;
  if (own) wrong.push(wrongId('instead', own));
  const providers = manifest?.auth?.providers;
  for (const provider of Array.isArray(providers) ? providers : []) {
    if (provider?.instead == null) continue;
    const at = `auth.providers[${provider.id}].instead`;
    const { id, says } = provider.instead;
    wrong.push(typeof id === 'string' && id ? wrongId(at, id) : `${at} names no integration: give its id`);
    if (typeof says !== 'string' || !says.trim() || says !== says.trim() || !/[.?!]$/.test(says)) wrong.push(`${at}.says is one whole sentence: no space at either end, and a stop at its end`);
  }
  return wrong.filter(Boolean).join('; ') || null;
}

// ------------------------------------------------------------ self-test

async function selfTest() {
  const failures = [];
  const ok = (cond, what) => {
    if (!cond) failures.push(what);
  };
  // Versions and ranges, as GitHub writes them.
  ok(cmpVersion('2.7.3', '2.7.2') > 0 && cmpVersion('v2.7.0', '2.7.0') === 0 && cmpVersion('1.0.0-rc.1', '1.0.0') < 0, 'cmpVersion');
  ok(inRange('2.7.2', '< 2.7.3') && !inRange('2.7.3', '< 2.7.3'), 'inRange <');
  ok(inRange('2.6.2', '>= 2.0.0, < 2.6.3') && !inRange('2.6.3', '>= 2.0.0, < 2.6.3'), 'inRange interval');
  ok(inRange('1.0.0', '< 0.5.0 || >= 1.0.0, < 1.1.0') && !inRange('0.7.0', '< 0.5.0 || >= 1.0.0, < 1.1.0'), 'inRange ||');
  ok(inRange('2.7.2', '<= 2.7.2') && inRange('2.7.2', '= 2.7.2'), 'inRange <= and =');
  ok(affects('2.7.2', { vulnerable_version_range: 'bogus' }).hit === true, 'unreadable range fails closed');
  ok(affects('2.7.2', { vulnerable_version_range: '< 2.7.3' }).hit && !affects('2.7.3', { vulnerable_version_range: '< 2.7.3' }).hit, 'range only');
  ok(affects('2.7.2', { patched_versions: '2.7.3' }).hit && !affects('2.7.3', { patched_versions: '2.7.3' }).hit, 'patched only');
  // Real shapes (OpenBao and Stripe, December 2026).
  const h8fh = { vulnerable_version_range: '<2.6.6,<2.7.3', patched_versions: '2.6.6, 2.7.3' };
  const fgmw = { vulnerable_version_range: '<2.6.6, <2.7.3', patched_versions: '2.6.6, 2.7.3, 2.8.0' };
  const j6wc = { vulnerable_version_range: '<2.6.3', patched_versions: '2.6.3, 2.7.0' };
  const p5mx = { vulnerable_version_range: '<2.6.5,<2.7.2', patched_versions: '2.6.5, 2.7.2' };
  const fv4g = { vulnerable_version_range: '>= 1.11.1', patched_versions: '1.21.3' };
  for (const [v, adv, want, name] of [
    ['2.7.3', h8fh, false, 'h8fh'], ['2.7.2', h8fh, true, 'h8fh'], ['2.6.2', h8fh, true, 'h8fh'], ['2.6.6', h8fh, false, 'h8fh'], ['2.5.0', h8fh, true, 'h8fh'],
    ['2.7.3', fgmw, false, 'fgmw'], ['2.7.2', fgmw, true, 'fgmw'], ['2.6.2', fgmw, true, 'fgmw'], ['2.8.0', fgmw, false, 'fgmw'],
    ['2.7.3', j6wc, false, 'j6wc'], ['2.7.2', j6wc, false, 'j6wc'], ['2.6.2', j6wc, true, 'j6wc'],
    ['2.7.2', p5mx, false, '5pmx'], ['2.7.1', p5mx, true, '5pmx'],
    ['1.56.3', fv4g, false, 'fv4g'], ['1.21.2', fv4g, true, 'fv4g'], ['1.11.0', fv4g, false, 'fv4g'],
    // E-b shapes (Step 5 P2-A): fixes written with an operator, and a fix
    // that is a commit, with a readable range.
    ['v1.23.2', { vulnerable_version_range: '>= 0.56.0, <= 1.23.1', patched_versions: '>= 1.23.2' }, false, 'opa GHSA-3286'],
    ['1.23.1', { vulnerable_version_range: '>= 0.56.0, <= 1.23.1', patched_versions: '>= 1.23.2' }, true, 'opa GHSA-3286'],
    ['26.12.0', { vulnerable_version_range: '< 26.11.0', patched_versions: '>= 26.11.0' }, false, 'actual-budget'],
    ['26.12.0', { vulnerable_version_range: '', patched_versions: '>= 26.6.0' }, false, 'actual-budget'],
    ['26.5.1', { vulnerable_version_range: '', patched_versions: '>= 26.6.0' }, true, 'actual-budget'],
    ['1.2.3', { vulnerable_version_range: '', patched_versions: '> 1.2.3' }, true, 'strict patched'],
    ['1.2.4', { vulnerable_version_range: '', patched_versions: '> 1.2.3' }, false, 'strict patched'],
    ['1.50.0', { vulnerable_version_range: '<=1.43.1', patched_versions: 'From commit 7a1b2c3' }, false, 'commit fix, readable range'],
    ['1.40.0', { vulnerable_version_range: '<=1.43.1', patched_versions: 'From commit 7a1b2c3' }, true, 'commit fix, readable range'],
    ['1.40.0', { vulnerable_version_range: 'bogus', patched_versions: 'From commit 7a1b2c3' }, true, 'neither readable fails closed'],
  ]) ok(affects(v, adv).hit === want, `${name} at ${v} should be ${want ? 'affected' : 'clean'}`);
  // Package matching (Step 5 P2-A): a package install is only its package.
  const posthogCli = { folder: 'posthog', manifest: { id: 'dev.pill.posthog', upstream_repo: 'https://github.com/PostHog/posthog', binary_name: 'posthog-cli', install: { strategy: 'cargo', package_spec: 'posthog-cli', version: '0.20.2' } } };
  ok(!packageMatches(posthogCli, { ecosystem: 'pip', name: 'posthog' }), 'posthog server advisory matches posthog-cli');
  ok(!packageMatches(posthogCli, { ecosystem: 'posthog', name: '' }), 'GHSA-wqqw (ecosystem posthog, no package) matches posthog-cli');
  ok(packageMatches(posthogCli, { ecosystem: 'rust', name: 'posthog-cli' }) && packageMatches(posthogCli, { ecosystem: '', name: '' }) && packageMatches(posthogCli, { ecosystem: 'rust', name: '' }), 'posthog-cli advisory missed');
  const actual = { folder: 'actual-budget', manifest: { id: 'dev.pill.actual-budget', upstream_repo: 'https://github.com/actualbudget/actual', binary_name: 'actual', install: { strategy: 'npm', package_spec: '@actual-app/cli', version: '26.12.0' } } };
  ok(!packageMatches(actual, { ecosystem: 'npm', name: '@actual-app/web' }) && !packageMatches(actual, { name: 'actual' }), 'actual web advisory matches the CLI');
  const bao = { folder: 'openbao', manifest: { id: 'dev.pill.openbao', upstream_repo: 'https://github.com/openbao/openbao', binary_name: 'bao', install: { strategy: 'github_release', version: '2.7.3' } } };
  ok(packageMatches(bao, { name: 'github.com/openbao/openbao/v2' }) && packageMatches(bao, { name: 'openbao' }), 'github_release keeps repo aliases');
  const untracked = { folder: 'x', manifest: { id: 'dev.pill.x', install: { strategy: 'github_release', version: '1.0.0' } }, errors: [], warnings: [] };
  ok(advisoryCell(untracked, false) === 'not tracked', 'pinned but untracked says not tracked');
  // Icons.
  const good = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"><path d="M3 12h4"/><circle cx="8" cy="14" r="4"/></svg>\n';
  ok(checkSvg(good).length === 0, `good icon: ${checkSvg(good)}`);
  const colour = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#F38020" d="M3 12h4z"/><circle fill="#FAAE40" stroke="#fff" cx="8" cy="14" r="4"/><rect fill="#36C5F0CC" stroke="rgb(46, 182, 125)" x="1" y="1" width="2" height="2"/><ellipse fill="rgba(236,178,46,.5)" stroke="#E01E" cx="5" cy="5" rx="1" ry="2"/></svg>\n';
  ok(checkSvg(colour).length === 0, `colour icon: ${checkSvg(colour)}`);
  for (const bad of [
    '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><a href="javascript:x"><path d="M0 0"/></a></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><animate attributeName="href" values="javascript:alert(1)"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><set attributeName="href" to="x"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" fill="&#106;avascript:x"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><style>path{fill:url(https://x)}</style></svg>',
    '<!DOCTYPE svg [<!ENTITY x "y">]><svg xmlns="http://www.w3.org/2000/svg">&x;</svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" fill="var(--x)"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" fill="red"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" fill="url(#a)"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" stroke="#ff000"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" fill="rgb(255,0,0);"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" fill="hsl(0,100%,50%)"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" onload="x()"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><use href="#a"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><foreignObject/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><image href="data:image/png;base64,AA"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" style="fill:url(#x)"/></svg>',
  ]) ok(checkSvg(bad).length > 0, `bad icon accepted: ${bad}`);
  // Variables and programs.
  for (const name of ['NODE_TLS_REJECT_UNAUTHORIZED', 'FOO_SKIP_VERIFY', 'npm_config_registry', 'XDG_CONFIG_HOME', 'https_proxy', 'GOSUMDB', 'PYTHONSAFEPATH', 'PYTHONNOUSERSITE', 'pythonnousersite', 'ELECTRON_RUN_AS_NODE', 'SSLKEYLOGFILE', 'X_STRICT_SSL', 'RCLONE_NO_CHECK_CERTIFICATE']) ok(dangerousEnv(name), `env ${name} allowed`);
  // A profile's paths never name where a program loads code on its own.
  for (const a of PROFILE_AUTOLOADS) for (const path of [a, `${a}/x`, a.toUpperCase(), `${a.toUpperCase()}/conf.d/a.fish`]) ok(autoloadNamed(path) === a, `profile path ${path} allowed`);
  for (const path of ['home/.gem/specs', 'home/.node_modulesx', 'home/.bashrc.d', 'home/.profiles', 'config/fishy', 'config/zshx', 'data/fish/fish_history', 'home/.config/gh', 'config/bunfig.toml', 'data/gems/ruby', 'home/.npmrc', 'home/.env']) ok(autoloadNamed(path) === null, `profile path ${path} refused`);
  ok(profilePaths({ profiles: { extra_dir_envs: { A: 'home/.node_modules' }, file_envs: { B: 'config/fish/config.fish' }, seed_files: [{ path: 'home/.bashrc', content: 'x' }] } }).filter(([, path]) => autoloadNamed(path)).length === 3, 'extra_dir_envs, file_envs and seed_files are checked');
  for (const name of ['BUN_BE_BUN', 'BUN_OPTIONS', 'bun_be_bun', 'bun_options']) ok(dangerousEnv(name), `env ${name} allowed`);
  for (const name of ['BUN_INSPECT', 'BUN_INSPECT_PRELOAD', 'BUN_INSPECT_CONNECT_TO', 'BUN_INSPECT_NOTIFY', 'bun_inspect', 'bun_inspect_preload', 'bun_inspect_brk']) ok(dangerousEnv(name), `env ${name} allowed`);
  for (const name of ['DENO_DIR', 'BUN_INSTALL', 'BUN_INSTALL_CACHE_DIR', 'BUN_INSTALL_GLOBAL_DIR', 'BUN_INSTALL_BIN', 'BUN_CONFIG_CACHE_DIR', 'BUN_CONFIG_REGISTRY', 'BUN_RUNTIME_TRANSPILER_CACHE_PATH', 'NODE_COMPILE_CACHE', 'PYTHONPYCACHEPREFIX', 'deno_dir']) ok(dangerousEnv(name), `env ${name} allowed`);
  ok(!dangerousEnv('BUN_INSPECTOR_HOME') && !dangerousEnv('BUN_DISABLE_TELEMETRY'), 'only BUN_INSPECT and BUN_INSPECT_* are refused');
  for (const name of ['CLASSPATH', 'IBM_JAVA_OPTIONS', 'OPENJ9_JAVA_OPTIONS', 'JAVA_HOME', 'JAVA_LIBRARY_PATH', 'classpath', 'java_home', 'JAVA_TOOL_OPTIONS', '_JAVA_OPTIONS', 'JDK_JAVA_OPTIONS']) ok(dangerousEnv(name), `env ${name} allowed`);
  ok(!dangerousEnv('JAVA_VERSION') && !dangerousEnv('MUSTANG_TOKEN'), 'only the JVM escape hatches are refused');
  for (const name of ['MAGICK_CONFIGURE_PATH', 'MAGICK_CODER_MODULE_PATH', 'MAGICK_CODER_FILTER_PATH', 'MAGICK_HOME', 'magick_configure_path', 'magick_home']) ok(dangerousEnv(name), `env ${name} allowed`);
  ok(!dangerousEnv('MAGICK_THREAD_LIMIT') && !dangerousEnv('MAGICK_MEMORY_LIMIT'), 'only ImageMagick\'s policy and coder folders are refused');
  for (const name of ['SHOPIFY_HTTP_PROXY', 'SHOPIFY_HTTPS_PROXY', 'SHOPIFY_NO_PROXY', 'shopify_http_proxy', 'shopify_https_proxy', 'shopify_no_proxy']) ok(dangerousEnv(name), `env ${name} allowed`);
  ok(!envReserved('SHOPIFY_FLAG_STORE') && !envReserved('SHOPIFY_CLI_NO_ANALYTICS'), 'only Shopify CLI\'s proxy variables are refused');
  for (const name of ['GHCRTS', 'ghcrts', 'GhcRts']) ok(dangerousEnv(name), `env ${name} allowed`);
  ok(!dangerousEnv('GHCRTS_TOKEN') && !dangerousEnv('HLEDGER_GHCRTS') && !dangerousEnv('GHC_RTS'), 'only GHCRTS itself is refused');
  for (const name of ['HF_HOME', 'STRIPE_NO_AUTO_UPDATE', 'BW_SESSION', 'SENTRY_CONFIG_DIR']) ok(!dangerousEnv(name), `env ${name} refused`);
  // The node's env_reserved: bare EDITOR/VISUAL/PAGER and the rest are
  // refused even emptied; a tool's own pager switch and the baseline pass.
  for (const name of ['EDITOR', 'VISUAL', 'PAGER', 'USER', 'LOGNAME', 'GEM_HOME', 'GEM_PATH', 'CLASSPATH', 'GIT_CONFIG', 'GIT_CONFIG_NOSYSTEM', 'BUN_INSPECTOR_HOME', 'TMPDIR', 'editor']) ok(reservedAt('runtime.env_overrides', name), `override ${name} allowed`);
  for (const name of ['AWS_PAGER', 'GH_PAGER', 'TOOL_EDITOR', 'TOOL_VISUAL', 'DO_NOT_TRACK', 'DISABLE_TELEMETRY', 'NO_COLOR']) ok(!reservedAt('runtime.env_overrides', name), `override ${name} refused`);
  ok(reservedAt('auth.secrets s', 'DO_NOT_TRACK') && reservedAt('auth.secrets s', 'USER'), 'a secret never takes a reserved variable');
  ok(reservedAt('runtime.env_overrides', 'PILL_THREAD_ID') && reservedAt('runtime.env_overrides', 'pill_thread_id'), 'an override never forges the thread pill-node sets');
  ok(reservedAt('auth.secrets s', 'PILL_THREAD_ID'), 'a secret never takes the thread pill-node sets');
  ok(reservedAt('profiles.config_dir_env', 'PILL_THREAD_ID'), 'a config folder never takes the thread pill-node sets');
  ok(envNames({ profiles: { session_scope_env: 'PILL_THREAD_ID' } }).some(([where, n]) => where === 'profiles.session_scope_env' && reservedAt(where, n)) && !reservedAt('profiles.session_scope_env', 'BSK_SCOPE'), 'a session scope takes no reserved variable');
  ok(!reservedAt('profiles.config_dir_env', 'BAKU_RUNTIME_DIR') && reservedAt('profiles.config_dir_env', 'XDG_CONFIG_HOME') && reservedAt('profiles.config_dir_env', 'GEM_HOME'), 'a config folder may be one the node isolates, nothing else it reserves');
  {
    const notes = JSON.parse(readFileSync(join(ROOT, 'apple-notes', 'pill-plugin.json'), 'utf8'));
    ok(!envNames(notes).some(([where, n]) => reservedAt(where, n)), 'the shipped Apple Notes names nothing reserved');
    notes.runtime.env_overrides = { EDITOR: '' };
    ok(envNames(notes).some(([where, n]) => where === 'runtime.env_overrides' && n === 'EDITOR' && reservedAt(where, n)), 'an emptied EDITOR override is caught');
  }
  for (const p of ['tsx', 'ts-node-esm', 'npx', '/usr/bin/env', 'bash5.2', 'pwsh.exe', 'rundll32', 'rundll32.exe', 'C:\\Windows\\System32\\rundll32.exe', 'cmd.com', 'C:\\Windows\\System32\\CMD.COM', 'bash5.Com']) ok(programNames(p).some((n) => SHELLS.has(n) || LAUNCHERS.has(n)), `program ${p} allowed`);
  for (const p of ['gh', 'pup', 'bao', 'node-red']) ok(!programNames(p).some((n) => SHELLS.has(n) || LAUNCHERS.has(n)), `program ${p} refused`);
  // One version-strip rule with Rust: a hyphenated version goes only when it starts with a digit.
  for (const [p, names] of [['bash-5.2', 'bash-5.2,bash'], ['lua-5.1', 'lua-5.1,lua'], ['gawk-5.3.0', 'gawk-5.3.0,gawk'], ['node-20', 'node-20,node'], ['ts-node-20', 'ts-node-20,ts-node'], ['node-', 'node-'], ['node-.', 'node-.,node-'], ['node--20', 'node--20,node-'], ['scala-cli', 'scala-cli'], ['rundll32', 'rundll32,rundll'], ['5.2', '5.2'], ['cmd.com', 'cmd'], ['C:\\Tools\\PWSH7.COM', 'pwsh7,pwsh'], ['bash-5.2.Com', 'bash-5.2,bash'], ['mytool.com', 'mytool'], ['cmd.com.exe', 'cmd.com']]) ok(programNames(p).join(',') === names, `programNames(${p}) is ${programNames(p)}`);
  for (const p of ['bash-5.2', 'ts-node-20', 'npm-10', 'scala-cli', 'uv', 'pip3', 'corepack', 'yarnpkg-1', 'gem', 'go1.22', 'GO.exe', 'esno', 'r', 'javaw', 'JAVAW.exe', 'jrunscript', 'jjs', '/usr/lib/jvm/bin/jdb']) ok(programNames(p).some((n) => SHELLS.has(n) || LAUNCHERS.has(n)), `program ${p} allowed`);
  for (const p of ['node-', 'gopls', 'uvicorn', 'gems', 'pipenv', 'my-tool-2', 'java', 'java21', 'jar']) ok(!programNames(p).some((n) => SHELLS.has(n) || LAUNCHERS.has(n)), `program ${p} refused`);
  const env = { manifest: { id: 'dev.pill.x', runtime: { env_overrides: {} }, auth: { secrets: [{ name: 'a', env: 'NODE_OPTIONS' }], vault: { session_env: 'LD_PRELOAD' } }, profiles: { config_dir_env: 'XDG_DATA_HOME' } } };
  ok(envNames(env.manifest).filter(([, n]) => dangerousEnv(n)).length === 3, 'secrets, vault and profile variables are checked');
  const oauthEnv = { id: 'dev.pill.x', auth: { flow: 'device_code', fields: [{ name: 'f', env: 'PATH' }], oauth: { token_url: 'https://x', token_env: 'NODE_TLS_REJECT_UNAUTHORIZED' } } };
  ok(envNames(oauthEnv).filter(([, n]) => dangerousEnv(n)).map(([w]) => w).join(',') === 'auth.fields f,auth.oauth.token_env', 'field and OAuth token variables are checked');
  const providerEnv = { id: 'dev.pill.x', auth: { providers: [{ id: 'a', oauth: { token_env: 'LD_PRELOAD' } }, { id: 'b', secrets: [{ name: 's', env: 'DYLD_X' }] }] } };
  ok(envNames(providerEnv).filter(([, n]) => dangerousEnv(n)).length === 2, 'each provider\'s variables are checked');
  // Flighty's policy passes the shipped manifest and catches each weakening.
  const flighty = JSON.parse(readFileSync(join(ROOT, 'flighty', 'pill-plugin.json'), 'utf8'));
  const flightyErrors = (mutate) => {
    const m = structuredClone(flighty);
    mutate(m);
    const errs = [];
    POLICIES['dev.pill.flighty'](m, (why) => errs.push(why));
    return errs;
  };
  ok(flightyErrors(() => {}).length === 0, `Flighty's shipped manifest passes its policy (${flightyErrors(() => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['writes on', (m) => { m.runtime.env_overrides.FLIGHTY_ALLOW_WRITES = 'true'; }],
    ['deletion switch dropped', (m) => { delete m.runtime.env_overrides.FLIGHTY_ALLOW_ACCOUNT_DELETION; }],
    ['telemetry on', (m) => { m.runtime.env_overrides.FLIGHTY_ALLOW_TELEMETRY = '1'; }],
    ['token file open', (m) => { delete m.runtime.env_overrides.FLIGHTY_TOKEN_FILE; }],
    ['build token file open', (m) => { m.runtime.env_overrides.FLIGHTY_BUILD_TOKEN_FILE = 'off'; }],
    ['egress proxy ignored', (m) => { delete m.runtime.env_overrides.FLIGHTY_TRUST_ENV_PROXY; }],
    ['egress proxy switched off', (m) => { m.runtime.env_overrides.FLIGHTY_TRUST_ENV_PROXY = 'false'; }],
    ['egress proxy value upstream refuses', (m) => { m.runtime.env_overrides.FLIGHTY_TRUST_ENV_PROXY = 'on'; }],
    ['transport by env', (m) => { m.runtime.env_overrides.FLIGHTY_TRANSPORT = 'stdio'; }],
    ['argparse prefix open', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--pa'); }],
    ['http transport', (m) => { m.runtime.args = ['--transport', 'streamable-http']; }],
    ['standard tier', (m) => { m.runtime.capability_tiers = ['read_only', 'standard']; }],
    ['upstream package', (m) => { m.install.package_spec = 'flighty-mcp'; }],
    ['another host', (m) => { m.permissions.network.push('example.com'); }],
    ['test back to --help', (m) => { delete m.auth.providers[1].test_mcp_tool; m.auth.providers[1].test_args = ['--help']; }],
    ['test writes', (m) => { m.auth.providers[0].test_mcp_tool = { name: 'add_flight', arguments: {} }; }],
    ['test refreshes', (m) => { m.auth.providers[1].test_mcp_tool.arguments.refresh = true; }],
    ['writes not proved off', (m) => { delete m.auth.providers[0].test_json_match; }],
    ['one-click on Linux', (m) => { m.auth.providers[0].os_support = ['macos', 'linux']; }],
    ['one-click importer dropped', (m) => { delete m.auth.providers[0].local_secret_import; }],
    ['pasted token imported', (m) => { m.auth.providers[1].local_secret_import = 'flighty_macos_app'; }],
    ['token way on Mac alone', (m) => { m.auth.providers[1].os_support = ['macos']; }],
    ['ways reordered', (m) => { m.auth.providers.reverse(); }],
    ['legacy profiles on the app', (m) => { m.auth.legacy_provider = 'macos_app'; }],
    ['another variable', (m) => { m.auth.providers[0].secrets[0].env = 'FLIGHTY_KEY'; }],
    ['one way in', (m) => { m.auth = m.auth.providers[1]; }],
    ['another program', (m) => { m.runtime.command = 'flighty-token'; }],
    ['another binary', (m) => { m.binary_name = 'flighty-token'; }],
    ['another runtime mode', (m) => { m.runtime.mode = 'cli'; }],
    ['another tier', (m) => { m.tier = 'custom'; }],
    ['another install strategy', (m) => { m.install.strategy = 'npm'; }],
    ['windows claimed', (m) => { m.runtime.os_support = ['macos', 'linux', 'windows']; }],
    ['--transport open', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--transport'); }],
  ]) ok(flightyErrors(mutate).length > 0, `Flighty's policy refuses: ${what}`);
  // Web Browser's policy passes the shipped manifest and catches each way
  // back to the member's own Chrome.
  const webBrowser = JSON.parse(readFileSync(join(ROOT, 'agent-browser', 'pill-plugin.json'), 'utf8'));
  const webBrowserErrors = (mutate) => {
    const m = structuredClone(webBrowser);
    mutate(m);
    const errs = [];
    POLICIES['dev.pill.agent-browser'](m, (why) => errs.push(why));
    return errs;
  };
  ok(webBrowserErrors(() => {}).length === 0, "Web Browser's policy passes the shipped manifest");
  for (const flag of ['--profile', '--config', '--args', '--executable-path', '--cdp', '--cdp-headers', '--auto-connect']) {
    const entry = (m) => m.runtime.blocked_flags.find((f) => f.flag === flag);
    ok(webBrowserErrors((m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag); }).length === 1, `Web Browser's policy refuses ${flag} open`);
    ok(webBrowserErrors((m) => { entry(m).tier = 'standard'; }).length === 1, `Web Browser's policy refuses ${flag} open at Admin`);
    ok(webBrowserErrors((m) => { entry(m).subcommand = ['open']; }).length === 1, `Web Browser's policy refuses ${flag} blocked under one command alone`);
  }
  for (const word of ['connect', 'profiles', 'mcp']) ok(webBrowserErrors((m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((words) => words[0] !== word); }).length === 1, `Web Browser's policy refuses ${word} open`);
  // Microsoft 365's policy passes the shipped manifest and catches each weakening.
  const m365 = JSON.parse(readFileSync(join(ROOT, 'microsoft-365', 'pill-plugin.json'), 'utf8'));
  const m365Errors = (mutate) => {
    const m = structuredClone(m365);
    mutate(m);
    const errs = [];
    POLICIES['dev.pill.microsoft-365'](m, (why) => errs.push(why));
    return errs;
  };
  ok(m365Errors(() => {}).length === 0, `Microsoft 365's shipped manifest passes its policy (${m365Errors(() => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['another package', (m) => { m.install.package_spec = 'ms-365-mcp-server'; }],
    ['another install strategy', (m) => { m.install.strategy = 'uv'; }],
    ['install scripts on', (m) => { m.install.allow_scripts = true; }],
    ['install scripts unsaid', (m) => { delete m.install.allow_scripts; }],
    ['auto-update on', (m) => { m.install.no_auto_update = false; }],
    ['another program', (m) => { m.runtime.command = 'ms365'; }],
    ['another runtime mode', (m) => { m.runtime.mode = 'cli'; }],
    ['another tier', (m) => { m.tier = 'custom'; }],
    ['the OS keychain on', (m) => { delete m.runtime.env_overrides.MS365_MCP_USE_KEYTAR; }],
    ['the OS keychain asked for', (m) => { m.runtime.env_overrides.MS365_MCP_USE_KEYTAR = 'true'; }],
    ['tool definitions untrimmed', (m) => { delete m.runtime.env_overrides.MS365_MCP_TOOL_DEFINITION_BUDGET; }],
    ['another override', (m) => { m.runtime.env_overrides.MS365_MCP_HTTP_LOCAL_FILE_TOOLS = 'true'; }],
    ['every tool', (m) => { m.runtime.args = []; }],
    ['a preset over the pattern', (m) => { m.runtime.args.push('--preset', 'all'); }],
    ['http transport', (m) => { m.runtime.args.push('--http'); }],
    ...M365_NEVER.map((tool) => [`${tool} open`, (m) => { m.runtime.args[1] = m.runtime.args[1].replace(new RegExp(`(?<=[:|])${tool}(?:\\||(?=\\)))`), ''); }]),
    ['read_only unpinned', (m) => { delete m.runtime.tier_runtime; }],
    ['read_only pinned otherwise', (m) => { m.runtime.tier_runtime.read_only = { args: ['--no-delete'] }; }],
    ['standard pinned', (m) => { m.runtime.tier_runtime.standard = { args: ['--no-delete'] }; }],
    ['an admin level', (m) => { m.runtime.capability_tiers.push('admin'); }],
    ['one shared profile', (m) => { m.profiles.multi_profile = false; }],
    ['the sign-in outside the profile', (m) => { delete m.profiles.file_envs.MS365_MCP_TOKEN_CACHE_PATH; }],
    ['the account choice outside the profile', (m) => { delete m.profiles.file_envs.MS365_MCP_SELECTED_ACCOUNT_PATH; }],
    ['logs outside the profile', (m) => { delete m.profiles.extra_dir_envs; }],
    ['personal at the common tenant', (m) => { delete m.auth.providers[0].preset; }],
    ['personal in organization mode', (m) => { m.auth.providers[0].env_overrides = { MS365_MCP_ORG_MODE: 'true' }; }],
    ['work without organization mode', (m) => { delete m.auth.providers[1].env_overrides; }],
    ['work at the common tenant', (m) => { delete m.auth.providers[1].fields[0].default; }],
    ['work at another tenant by default', (m) => { m.auth.providers[1].fields[0].default = 'common'; }],
    ['a tenant required', (m) => { m.auth.providers[1].fields[0].required = true; }],
    ['a client secret asked for', (m) => { m.auth.providers[1].secrets = [{ name: 'client_secret', env: 'MS365_MCP_CLIENT_SECRET', label: 'Client secret' }]; }],
    ['ways reordered', (m) => { m.auth.providers.reverse(); }],
    ['a browser sign-in', (m) => { m.auth.providers[0].login_args = ['--auth-browser', '--login']; }],
    ['signed out passes', (m) => { delete m.auth.providers[1].test_json_match; }],
    ['another test', (m) => { m.auth.providers[0].test_mcp_tool.name = 'list-accounts'; }],
    ['test by exit code', (m) => { m.auth.providers[0].test_args = ['--verify-login']; }],
    ['another host', (m) => { m.permissions.network.push('example.com'); }],
    ['a host dropped', (m) => { m.permissions.network.pop(); }],
  ]) ok(m365Errors(mutate).length > 0, `Microsoft 365's policy refuses: ${what}`);
  // Its pattern, as the server tests it (any case, unanchored).
  const m365Tools = new RegExp(M365_TOOLS, 'i');
  ok(M365_NEVER.every((tool) => !m365Tools.test(tool)), 'Microsoft 365 leaves out every tool it names');
  for (const tool of ['verify-login', 'list-accounts', 'download-bytes', 'get-upload-url', 'send-mail', 'list-subscriptions', 'get-subscription', 'delete-subscription']) ok(m365Tools.test(tool), `Microsoft 365 keeps ${tool}`);
  // A way in's own variables are read as every other, and held to the schema.
  {
    const wayEnv = structuredClone(m365);
    wayEnv.auth.providers[1].env_overrides = { NODE_OPTIONS: '--require=x', TMPDIR: 'x' };
    ok(envNames(wayEnv).filter(([where, n]) => where === 'auth.providers[work].env_overrides' && reservedAt(where, n)).length === 2, "a way in's own variables are checked");
    const pluginSchema = JSON.parse(readFileSync(SCHEMA_PATH, 'utf8'));
    const schemaErrors = (mutate) => {
      const m = structuredClone(m365);
      mutate(m);
      return validate(pluginSchema, pluginSchema, m);
    };
    ok(schemaErrors(() => {}).length === 0, `Microsoft 365 passes the schema (${schemaErrors(() => {}).join('; ')})`);
    ok(schemaErrors((m) => { m.auth.providers[1].env_overrides = { PATH: 'x' }; }).length > 0, "the schema refuses a way in's PATH");
    ok(schemaErrors((m) => { m.auth.providers[1].env_overrides = { MS365_MCP_ORG_MODE: 'a b' }; }).length > 0, "the schema refuses a way in's value that is not plain");
    ok(schemaErrors((m) => { m.runtime.env_overrides.MS365_MCP_TOOL_DEFINITION_BUDGET = '4096'; }).length > 0, 'the schema allows one tool definition budget alone');
    ok(schemaErrors((m) => { m.runtime.mode = 'remote_mcp'; }).some((why) => /runtime\.mode/.test(why)), 'the schema pins no level on a hosted server');
    // A hosted server is given no variables, as the Rust validator says too.
    const hosted = (env) => {
      const m = JSON.parse(readFileSync(join(ROOT, 'better-stack', 'pill-plugin.json'), 'utf8'));
      const { flow, ...rest } = m.auth;
      m.auth = { providers: ['a', 'b'].map((id) => ({ id, name: id, flow, ...rest, ...(env ? { env_overrides: { EXAMPLE_ORG: 'true' } } : {}) })) };
      return validate(pluginSchema, pluginSchema, m).filter((why) => why.includes('env_overrides'));
    };
    ok(hosted(true).length > 0, "the schema refuses a way in's variables on a hosted server");
    ok(hosted(false).length === 0, 'and says nothing of them where there are none');
  }
  // Bigcapital's policy passes the shipped manifest and catches each weakening.
  const bigcapital = JSON.parse(readFileSync(join(ROOT, 'bigcapital', 'pill-plugin.json'), 'utf8'));
  const bigcapitalErrors = (mutate) => {
    const m = structuredClone(bigcapital);
    mutate(m);
    const errs = [];
    POLICIES['dev.pill.bigcapital'](m, (why) => errs.push(why));
    return errs;
  };
  ok(bigcapitalErrors(() => {}).length === 0, `Bigcapital's shipped manifest passes its policy (${bigcapitalErrors(() => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['a write at read_only', (m) => { m.runtime.tier_subcommands.read_only.push(['journals', 'create']); }],
    ['a delete at standard', (m) => { m.runtime.tier_subcommands.standard.push(['journals', 'delete']); }],
    ['a group-wide prefix at read_only', (m) => { m.runtime.tier_subcommands.read_only.push(['journals']); m.runtime.tier_subcommands.standard.push(['journals']); }],
    ['a read dropped from read_only', (m) => { m.runtime.tier_subcommands.read_only.pop(); }],
    ['an admin list', (m) => { m.runtime.tier_subcommands.admin = [['whoami']]; }],
    ['auto-update on', (m) => { m.install.no_auto_update = false; }],
    ['an unpinned version', (m) => { m.install.version = '>=0.1'; }],
    ['an admin level', (m) => { m.runtime.capability_tiers.push('admin'); }],
    ['opted in for other machines', (m) => { m.runtime.proxy_allowed = true; }],
    ['another package', (m) => { m.install.package_spec = 'mcp-bigcapital'; }],
    ['build scripts', (m) => { m.install.allow_scripts = true; }],
    ['another license', (m) => { m.license = 'AGPL-3.0-only'; }],
    ['another program', (m) => { m.runtime.command = 'python3'; }],
    ['test that proves nothing', (m) => { m.auth.test_args = ['--version']; }],
    ['a second secret', (m) => { m.auth.secrets.push({ name: 'x', label: 'X', env: 'BIGCAPITAL_X' }); }],
  ]) ok(bigcapitalErrors(mutate).length > 0, `Bigcapital's policy refuses: ${what}`);
  // P1-2: the mirror answers to upstream's advisories in every pip spelling.
  const flightyEntry = { folder: 'flighty', manifest: flighty };
  for (const name of ['flighty-mcp', 'flighty_mcp', 'Flighty.MCP', 'pill-flighty-mcp']) ok(packageMatches(flightyEntry, { ecosystem: 'pip', name }), `Flighty matches a pip advisory for ${name}`);
  ok(!packageMatches(flightyEntry, { ecosystem: 'pip', name: 'flighty' }), 'Flighty does not match another package');
  // P1-2: OSV is asked for the mirror and for upstream's package, and a hit on either is Flighty's.
  const osvBodies = [];
  const osvMock = async (url, init) => {
    if (url.includes('querybatch')) {
      const queries = JSON.parse(init.body).queries;
      osvBodies.push(...queries.map((q) => `${q.package.ecosystem}:${q.package.name}@${q.version}`));
      return { ok: true, status: 200, json: { results: queries.map((q) => (q.package.name === 'flighty-mcp' ? { vulns: [{ id: 'PYSEC-FLIGHTY-1' }] } : {})) } };
    }
    return { ok: true, status: 200, json: { aliases: ['CVE-2099-0001'] } };
  };
  const flightyOsv = { folder: 'flighty', manifest: flighty, errors: [], warnings: [] };
  await osvAdvisories([flightyOsv], osvMock);
  ok(osvBodies.sort().join() === 'PyPI:flighty-mcp@0.3.0,PyPI:pill-flighty-mcp@0.3.0', `OSV is asked for both Flighty packages (${osvBodies.join()})`);
  ok(flightyOsv.advisory.hits.map((h) => h.id).join() === 'PYSEC-FLIGHTY-1' && !flightyOsv.advisory.errors.length && flightyOsv.advisory.sources.join() === 'OSV', `an upstream OSV record is Flighty's (${JSON.stringify(flightyOsv.advisory)})`);
  const failedOsv = { folder: 'flighty', manifest: flighty, errors: [], warnings: [] };
  await osvAdvisories([failedOsv], async () => ({ ok: false, status: 503, json: null }));
  ok(failedOsv.advisory.errors.length === 1, `an OSV failure is reported once for Flighty (${failedOsv.advisory.errors.join('; ')})`);
  ok(osvQueries({ folder: 'edgartools', manifest: { id: 'dev.pill.edgartools', install: { strategy: 'uv', package_spec: 'edgartools[ai]', version: '6.6.0' } } }).length === 1, 'an integration without a mirror is asked about once');
  // install.with pins are asked about at their own exact versions.
  {
    const withEntry = { folder: 'citeurl', manifest: { id: 'dev.pill.citeurl', install: { strategy: 'uv', package_spec: 'citeurl', version: '12.0.4', with: ['markdown==3.11.4', 'Foo_Bar==1.0.post2'] } } };
    const qs = osvQueries(withEntry);
    ok(qs.length === 3 && qs[0].package.name === 'citeurl' && qs[0].version === '12.0.4', `the package itself is asked first (${JSON.stringify(qs)})`);
    ok(qs[1].package.ecosystem === 'PyPI' && qs[1].package.name === 'markdown' && qs[1].version === '3.11.4', `an install.with pin is asked at its exact version (${JSON.stringify(qs[1])})`);
    ok(qs[2].package.name === 'Foo_Bar' && qs[2].version === '1.0.post2', 'every install.with pin is asked');
    const malformed = { folder: 'x', manifest: { id: 'dev.pill.x', install: { strategy: 'uv', package_spec: 'x', version: '1.0.0', with: ['markdown>=3', 'X==2.0', 'markdown==3.11.4', 'Markdown==3.11.5'] } } };
    const mq = osvQueries(malformed);
    ok(mq.length === 2 && mq[1].package.name === 'markdown' && mq[1].version === '3.11.4', `a range, the package itself and a repeat are never asked (${JSON.stringify(mq)})`);
    const npmWith = { folder: 'y', manifest: { id: 'dev.pill.y', install: { strategy: 'npm', package_spec: 'y', version: '1.0.0', with: ['markdown==3.11.4'] } } };
    ok(osvQueries(npmWith).length === 1, 'install.with is asked about for uv alone');
    const shipped = JSON.parse(readFileSync(join(ROOT, 'citeurl', 'pill-plugin.json'), 'utf8'));
    const shippedQs = osvQueries({ folder: 'citeurl', manifest: shipped });
    ok(shippedQs.some((x) => x.package?.name === 'markdown' && x.version === '3.11.4'), `CiteURL's shipped markdown pin is watched (${JSON.stringify(shippedQs)})`);
  }
  // P2-1: upstream drift against the audited commit.
  const audited = MIRRORED_UPSTREAMS['dev.pill.flighty'].commit;
  const head = (sha) => async (url) => {
    ok(url === 'https://api.github.com/repos/swiftyspiffy/flighty-mcp/commits/main', `upstream head is read from main (${url})`);
    return { ok: true, status: 200, json: { sha } };
  };
  let up = await latestUpstream(flighty, head(audited));
  ok(up.update === false && up.latest === audited.slice(0, 12) && up.source === `https://github.com/swiftyspiffy/flighty-mcp/commit/${audited}` && !up.error, `upstream at the audited commit is current (${JSON.stringify(up)})`);
  const moved = 'abcdef0123456789abcdef0123456789abcdef01';
  up = await latestUpstream(flighty, head(moved));
  ok(up.update === true && up.latest === 'abcdef012345' && up.source === 'https://github.com/swiftyspiffy/flighty-mcp/compare/9a013a393d35...abcdef012345', `upstream that moved is an update (${JSON.stringify(up)})`);
  for (const [what, http] of [
    ['HTTP 500', async () => ({ ok: false, status: 500, json: null })],
    ['no sha', async () => ({ ok: true, status: 200, json: {} })],
    ['not found', async () => ({ ok: false, status: 404, json: null })],
    ['network', async () => { throw new Error('ECONNREFUSED'); }],
  ]) {
    up = await latestUpstream(flighty, http);
    ok(up.error === 'could not read upstream commit' && up.update === undefined && !up.latest, `an unread upstream head is unknown: ${what} (${JSON.stringify(up)})`);
  }
  // Commit-pinned git sources for uv (waves/active #21780 Scope A).
  const tgManifest = JSON.parse(readFileSync(join(ROOT, 'telegram', 'pill-plugin.json'), 'utf8'));
  const tgAudit = readFileSync(join(ROOT, 'telegram', 'AUDIT.md'), 'utf8');
  const tgRev = tgManifest.install.git_rev;
  ok(gitPinned(tgManifest.install) && !gitPinned({ strategy: 'uv', package_spec: 'x', version: '1.0.0' }) && !gitPinned({ strategy: 'npm', git_url: 'https://github.com/o/r' }), 'gitPinned is uv with a git_url only');
  ok(gitSourceProblems(tgManifest, tgAudit).length === 0, `Telegram's shipped git source passes (${gitSourceProblems(tgManifest, tgAudit).join('; ')})`);
  const gitErrors = (mutate, audit = tgAudit) => {
    const m = structuredClone(tgManifest);
    mutate(m);
    return gitSourceProblems(m, audit);
  };
  for (const [what, mutate, audit] of [
    ['another repository', (m) => { m.install.git_url = 'https://github.com/evil/telegram-mcp.git'; }],
    ['upstream_repo moved', (m) => { m.upstream_repo = 'https://github.com/evil/telegram-mcp'; }],
    ['a branch', (m) => { m.install.git_rev = 'main'; }],
    ['a short SHA', (m) => { m.install.git_rev = tgRev.slice(0, 7); }],
    ['upper-case hex', (m) => { m.install.git_rev = tgRev.toUpperCase(); }],
    ['scripts off', (m) => { m.install.allow_scripts = false; }],
    ['no git_rev', (m) => { delete m.install.git_rev; }],
    ['no git_url', (m) => { delete m.install.git_url; }],
    ['npm', (m) => { m.install.strategy = 'npm'; }],
    ['AUDIT.md without the commit', () => {}, tgAudit.split(tgRev).join('<rev>')],
  ]) ok(gitErrors(mutate, audit).length > 0, `a git source is refused: ${what}`);
  ok(gitErrors((m) => { m.install.git_url = 'https://github.com/chigwell/telegram-mcp'; }).length === 0 && gitErrors((m) => { m.upstream_repo = 'https://github.com/chigwell/telegram-mcp.git'; }).length === 0, 'a trailing .git on either side is the same repository');
  ok(gitSourceProblems({ install: { strategy: 'uv', package_spec: 'x', version: '1.0.0' } }, '').length === 0, 'an install without a git source has nothing to say');
  // install.with: exact pins beside a uv package, audited built-ins only.
  const cuManifest = JSON.parse(readFileSync(join(ROOT, 'citeurl', 'pill-plugin.json'), 'utf8'));
  const cuAudit = readFileSync(join(ROOT, 'citeurl', 'AUDIT.md'), 'utf8');
  ok(uvWithProblems(cuManifest, cuAudit).length === 0, `CiteURL's shipped install.with passes (${uvWithProblems(cuManifest, cuAudit).join('; ')})`);
  ok(uvWithProblems({ install: { strategy: 'uv', package_spec: 'x', version: '1.0.0' } }, '').length === 0, 'an install without install.with has nothing to say');
  // runtime.argparse_clusters: the audited argparse built-ins read `-m=b` as older argparse does.
  ok(argparseClusterProblems(cuManifest, cuAudit).length === 0, `CiteURL's shipped argparse_clusters passes (${argparseClusterProblems(cuManifest, cuAudit).join('; ')})`);
  for (const [what, mutate, audit] of [
    ['left out', (m) => { delete m.runtime.argparse_clusters; }],
    ['false', (m) => { m.runtime.argparse_clusters = false; }],
    ['no one-letter flag to read', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag.startsWith('--')); }],
    ['AUDIT.md silent on it', () => {}, cuAudit.split('argparse_clusters').join('the argparse rule')],
  ]) {
    const m = structuredClone(cuManifest);
    mutate(m);
    ok(argparseClusterProblems(m, audit ?? cuAudit).length > 0, `runtime.argparse_clusters is held: ${what}`);
  }
  ok(argparseClusterProblems({ id: 'dev.pill.mlflow', runtime: { blocked_flags: [{ flag: '-u' }] } }, '').length === 0, 'a Click built-in need not set it');
  // A one-letter flag pill passes itself (and refuses a caller) is read after `=` too.
  for (const [what, mutate] of [
    ['a secret config file\'s -c=', (m) => { m.profiles = { ...m.profiles, secret_config_file: { flag: '-c=' } }; }],
    ['a profile flag -p', (m) => { m.profiles = { ...m.profiles, profile_flag: '-p' }; }],
    ['a level pin -r', (m) => { m.runtime.tier_runtime = { read_only: { args: ['-r'] } }; }],
  ]) {
    const m = structuredClone(cuManifest);
    m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag.startsWith('--'));
    mutate(m);
    ok(argparseClusterProblems(m, cuAudit).length === 0, `runtime.argparse_clusters reads ${what} (${argparseClusterProblems(m, cuAudit).join('; ')})`);
  }
  {
    const m = structuredClone(cuManifest);
    m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag.startsWith('--'));
    m.profiles = { ...m.profiles, secret_config_file: { flag: '--config=' }, profile_flag: '--profile' };
    ok(argparseClusterProblems(m, cuAudit).some((p) => p.includes('lists none')), 'long profile and config flags are not one-letter');
  }
  const withErrors = (mutate, audit = cuAudit) => {
    const m = structuredClone(cuManifest);
    mutate(m);
    return uvWithProblems(m, audit);
  };
  for (const [what, mutate, audit] of [
    ['a range', (m) => { m.install.with = ['markdown>=3.11']; }],
    ['a bare name', (m) => { m.install.with = ['markdown']; }],
    ['a wildcard', (m) => { m.install.with = ['markdown==3.*']; }],
    ['extras', (m) => { m.install.with = ['markdown[extra]==3.11.4']; }],
    ['a URL', (m) => { m.install.with = ['markdown @ https://example.com/m.whl']; }],
    ['a marker', (m) => { m.install.with = ["markdown==3.11.4; python_version<'3.13'"]; }],
    ['a leading dash', (m) => { m.install.with = ['--index-url=https://evil.example==1']; }],
    ['the package itself', (m) => { m.install.with = ['CiteURL==12.0.4']; }],
    ['one package twice', (m) => { m.install.with = ['markdown==3.11.4', 'Markdown==3.11.4']; }],
    ['a package the constraints bound', (m) => { m.install.constraints = ['markdown>=3']; }],
    ['too many', (m) => { m.install.with = Array.from({ length: UV_WITH_MOST + 1 }, (_, i) => `p${i}==1`); }],
    ['empty', (m) => { m.install.with = []; }],
    ['npm', (m) => { m.install.strategy = 'npm'; }],
    ['custom', (m) => { m.tier = 'custom'; }],
    ['not built in', (m) => { m.built_in = false; }],
    ['AUDIT.md without the pin', () => {}, cuAudit.split('markdown==3.11.4').join('markdown 3.11.4')],
    ['AUDIT.md without the wheel hash', () => {}, cuAudit.replace(/(markdown-3\.11\.4-py3-none-any\.whl[^\n]*?)[0-9a-f]{64}/, '$1<hash>')],
  ]) ok(withErrors(mutate, audit).length > 0, `install.with is refused: ${what}`);
  ok(validate(JSON.parse(readFileSync(opts.schema, 'utf8')), JSON.parse(readFileSync(opts.schema, 'utf8')), cuManifest).length === 0, "CiteURL's manifest passes the schema");
  for (const [what, mutate] of [
    ['a range', (m) => { m.install.with = ['markdown>=3.11']; }],
    ['npm', (m) => { m.install.strategy = 'npm'; m.install.version = '1.0.0'; }],
    ['too many', (m) => { m.install.with = Array.from({ length: UV_WITH_MOST + 1 }, (_, i) => `p${i}==1`); }],
  ]) {
    const m = structuredClone(cuManifest);
    mutate(m);
    const schema = JSON.parse(readFileSync(opts.schema, 'utf8'));
    ok(validate(schema, schema, m).length > 0, `the schema refuses install.with: ${what}`);
  }
  // The schema refuses what the Rust validator refuses.
  const schemaForTest = JSON.parse(readFileSync(opts.schema, 'utf8'));
  ok(validate(schemaForTest, schemaForTest, tgManifest).length === 0, `Telegram's manifest passes the schema (${validate(schemaForTest, schemaForTest, tgManifest).join('; ')})`);
  for (const [what, mutate] of [
    ['a branch rev', (m) => { m.install.git_rev = 'main'; }],
    ['a user in the URL', (m) => { m.install.git_url = 'https://user@github.com/chigwell/telegram-mcp.git'; }],
    ['a ref in the URL', (m) => { m.install.git_url = 'https://github.com/chigwell/telegram-mcp.git@main'; }],
    ['a query', (m) => { m.install.git_url = 'https://github.com/chigwell/telegram-mcp.git?x=1'; }],
    ['a fragment', (m) => { m.install.git_url = 'https://github.com/chigwell/telegram-mcp.git#egg=x'; }],
    ['a percent-escape', (m) => { m.install.git_url = 'https://github.com/chigwell/%74elegram-mcp.git'; }],
    ['plain http', (m) => { m.install.git_url = 'http://github.com/chigwell/telegram-mcp.git'; }],
    ['a bare host', (m) => { m.install.git_url = 'https://github.com'; }],
    ['no rev', (m) => { delete m.install.git_rev; }],
    ['no url', (m) => { delete m.install.git_url; }],
    ['scripts off', (m) => { m.install.allow_scripts = false; }],
    ['scripts unset', (m) => { delete m.install.allow_scripts; }],
    ['npm', (m) => { m.install.strategy = 'npm'; m.install.version = '3.5.33'; delete m.install.allow_scripts; }],
  ]) {
    const m = structuredClone(tgManifest);
    mutate(m);
    ok(validate(schemaForTest, schemaForTest, m).length > 0, `the schema refuses a git source with ${what}`);
  }
  // Wave AMN-4: agent_hints.agent_managed_node as the Rust validator reads
  // it. Every built-in carrying one passes; so does the least hint and
  // outbound_join alone; an unknown key, an unknown or repeated transport,
  // supported false, no steps, a step of two lines and a value for a flag
  // are refused.
  const clouds = readdirSync(join(PILL, 'plugins/integrations')).filter((folder) => {
    try {
      return Boolean(JSON.parse(readFileSync(join(PILL, 'plugins/integrations', folder, 'pill-plugin.json'), 'utf8')).agent_hints?.agent_managed_node);
    } catch {
      return false;
    }
  });
  for (const folder of ['hetzner-cloud', 'digitalocean', 'vultr', 'linode', 'hostinger', 'proxmox', 'aws', 'azure', 'alibaba-cloud']) ok(clouds.includes(folder), `${folder} carries agent_managed_node`);
  for (const folder of clouds) {
    const m = JSON.parse(readFileSync(join(PILL, 'plugins/integrations', folder, 'pill-plugin.json'), 'utf8'));
    const errs = validate(schemaForTest, schemaForTest, m);
    ok(errs.length === 0, `${folder}'s agent_managed_node passes the schema (${errs.join('; ')})`);
  }
  const awsManifest = JSON.parse(readFileSync(join(PILL, 'plugins/integrations/aws/pill-plugin.json'), 'utf8'));
  const withNode = (node) => {
    const m = structuredClone(awsManifest);
    m.agent_hints.agent_managed_node = node;
    return validate(schemaForTest, schemaForTest, m);
  };
  const least = () => ({ supported: true, provisioning_steps: ['aws ec2 run-instances --region <region>'] });
  ok(withNode(least()).length === 0, `the least agent_managed_node passes (${withNode(least()).join('; ')})`);
  ok(withNode({ ...least(), transports: ['outbound_join'] }).length === 0, 'outbound_join alone passes');
  for (const [what, node] of [
    ['an unknown key', { ...least(), key_path: '/tmp/id' }],
    ['an unknown transport', { ...least(), transports: ['reverse_shell'] }],
    ['a transport twice', { ...least(), transports: ['ssh_tunnel', 'ssh_tunnel'] }],
    ['no transport', { ...least(), transports: [] }],
    ['supported false', { ...least(), supported: false }],
    ['no steps', { supported: true, provisioning_steps: [] }],
    ['no supported', { provisioning_steps: ['x'] }],
    ['a step of two lines', { ...least(), provisioning_steps: ['create\nattach'] }],
    ['a value for the cloud-init flag', { ...least(), cloud_init_flag: '--user-data=x.yaml' }],
    ['seventeen steps', { ...least(), provisioning_steps: Array.from({ length: 17 }, (_, i) => `step ${i}`) }],
  ]) ok(withNode(node).length > 0, `the schema refuses an agent_managed_node with ${what}`);
  // Online lookups for a git-pinned uv install: GitHub Releases and an OSV
  // commit query, never PyPI (whose telegram-mcp is another project), and
  // PyPI for the package installed beside it.
  const tgEntry = { folder: 'telegram', manifest: tgManifest, errors: [], warnings: [] };
  const tgQ = osvQuery(tgEntry);
  ok(tgQ && tgQ.commit === tgRev && !tgQ.package && !tgQ.version, `OSV is asked about the pinned commit, not a PyPI package (${JSON.stringify(tgQ)})`);
  const beside = (q) => !q.commit && q.package?.ecosystem === 'PyPI' && q.package.name === 'python-socks' && q.version === '3.2.2';
  ok(osvQueries(tgEntry).length === 2 && osvQueries(tgEntry)[0].commit === tgRev && beside(osvQueries(tgEntry)[1]), `a commit query is asked once, with no package to pair, then the package installed beside it (${JSON.stringify(osvQueries(tgEntry))})`);
  opts.overrides.set('telegram', '3.5.34');
  ok(osvQuery(tgEntry) === null && osvQueries(tgEntry).length === 1 && beside(osvQueries(tgEntry)[0]), 'a --version-override of a git-pinned install names no commit: OSV is asked only of the package beside it');
  opts.overrides.delete('telegram');
  const tgAsked = [];
  const tgHttp = async (url, init = {}) => {
    tgAsked.push(url);
    if (url.includes('pypi.org')) return { ok: true, status: 200, json: { info: { version: '99.0.0' } } };
    if (url.includes('/releases')) return { ok: true, status: 200, json: [{ tag_name: 'v3.5.40-rc1', prerelease: true, draft: false }, { tag_name: 'v3.5.34', prerelease: false, draft: false, html_url: 'https://github.com/chigwell/telegram-mcp/releases/tag/v3.5.34' }] };
    if (url.includes('osv.dev/v1/querybatch')) {
      const queries = JSON.parse(init.body).queries;
      tgAsked.push(`OSV:${JSON.stringify(queries)}`);
      return { ok: true, status: 200, json: { results: queries.map(() => ({})) } };
    }
    return { ok: true, status: 200, json: [], next: null };
  };
  const tgUp = await latestUpstream(tgManifest, tgHttp);
  ok(tgUp.latest === '3.5.34' && tgUp.source === 'https://github.com/chigwell/telegram-mcp/releases/tag/v3.5.34' && !tgAsked.some((u) => u.includes('pypi.org')), `a git-pinned install's latest is its GitHub release, never PyPI (${JSON.stringify(tgUp)} ${tgAsked.join(' ')})`);
  ok(tgAsked[0] === 'https://api.github.com/repos/chigwell/telegram-mcp/releases?per_page=50', `GitHub Releases of upstream_repo are read (${tgAsked[0]})`);
  tgAsked.length = 0;
  await advisories([tgEntry], tgHttp);
  ok(!tgAsked.some((u) => u.includes('pypi.org') || /"PyPI","name":"telegram/i.test(u)) && tgAsked.some((u) => u.startsWith('OSV:') && u.includes(tgRev)) && tgAsked.some((u) => u.includes('/repos/chigwell/telegram-mcp/security-advisories')), `advisories ask OSV about the commit and GitHub about the repository, never PyPI (${tgAsked.join(' ')})`);
  // P2-1 (#21780): the pinned commit is the one upstream tagged for the version.
  const REF = 'https://api.github.com/repos/chigwell/telegram-mcp/git/ref/tags/';
  const tagHttp = (routes) => async (url) => {
    if (url in routes) {
      const r = routes[url];
      if (r instanceof Error) throw r;
      return r === null ? { ok: false, status: 404, json: { message: 'Not Found' } } : { ok: true, status: 200, json: r };
    }
    return { ok: false, status: 404, json: { message: 'Not Found' } };
  };
  const other = 'f'.repeat(40);
  const tgVersion = tgManifest.install.version;
  let tp = await gitTagProblem(tgManifest, tagHttp({ [`${REF}v${tgVersion}`]: { object: { type: 'commit', sha: tgRev } } }));
  ok(tp === null, `a lightweight tag v${tgVersion} at git_rev passes (${JSON.stringify(tp)})`);
  tp = await gitTagProblem(tgManifest, tagHttp({ [`${REF}v${tgVersion}`]: { object: { type: 'tag', sha: 'a'.repeat(40) } }, ['https://api.github.com/repos/chigwell/telegram-mcp/git/tags/' + 'a'.repeat(40)]: { object: { type: 'commit', sha: tgRev } } }));
  ok(tp === null, `an annotated tag is dereferenced to its commit (${JSON.stringify(tp)})`);
  tp = await gitTagProblem(tgManifest, tagHttp({ [`${REF}${tgVersion}`]: { object: { type: 'commit', sha: tgRev } } }));
  ok(tp === null, `a tag without the v prefix is found too (${JSON.stringify(tp)})`);
  tp = await gitTagProblem(tgManifest, tagHttp({ [`${REF}v${tgVersion}`]: { object: { type: 'commit', sha: other } } }));
  ok(tp?.error?.includes(other) && tp.error.includes('new version'), `a tag at another commit is an error (${JSON.stringify(tp)})`);
  tp = await gitTagProblem(tgManifest, tagHttp({ [`${REF}v${tgVersion}`]: { object: { type: 'tag', sha: 'a'.repeat(40) } }, ['https://api.github.com/repos/chigwell/telegram-mcp/git/tags/' + 'a'.repeat(40)]: { object: { type: 'commit', sha: other } } }));
  ok(tp?.error?.includes(other), `an annotated tag at another commit is an error (${JSON.stringify(tp)})`);
  tp = await gitTagProblem(tgManifest, tagHttp({}));
  ok(tp?.error?.includes(`no tag v${tgVersion}`), `a missing tag is an error, never a pass (${JSON.stringify(tp)})`);
  tp = await gitTagProblem(tgManifest, tagHttp({ [`${REF}v${tgVersion}`]: new Error('ECONNRESET') }));
  ok(tp?.lookup && !tp.error, `an unread tag is a failed lookup (${JSON.stringify(tp)})`);
  tp = await gitTagProblem(tgManifest, tagHttp({ [`${REF}v${tgVersion}`]: { object: { type: 'tag', sha: 'a'.repeat(40) } } }));
  ok(tp?.lookup, `an unreadable tag object is a failed lookup (${JSON.stringify(tp)})`);
  ok(await gitTagProblem({ id: 'dev.pill.x', install: { strategy: 'uv', package_spec: 'x', version: '1.0.0' } }, tagHttp({})) === null, 'a PyPI install has no tag to bind');
  const tagEntries = [{ folder: 'telegram', manifest: tgManifest, errors: [], warnings: [] }];
  await gitTagChecks(tagEntries, tagHttp({ [`${REF}v${tgVersion}`]: { object: { type: 'commit', sha: other } } }));
  ok(tagEntries[0].errors.length === 1 && summarize(tagEntries).invalid === 1 && exitCode(summarize(tagEntries), { offline: false, failOnAdvisory: false }) === 1, 'a tag mismatch makes the entry invalid (exit 1)');
  const tagDown = [{ folder: 'telegram', manifest: tgManifest, errors: [], warnings: [] }];
  await gitTagChecks(tagDown, tagHttp({ [`${REF}v${tgVersion}`]: new Error('ECONNRESET') }));
  ok(!tagDown[0].errors.length && exitCode(summarize(tagDown), { offline: false, failOnAdvisory: false }) === 4, 'an unread tag exits 4, never 0');
  // P1-1 (#21780): built-ins sharing a program pin the same install.
  const ncFiles = JSON.parse(readFileSync(join(ROOT, 'nextcloud-files', 'pill-plugin.json'), 'utf8'));
  const ncTalkShipped = JSON.parse(readFileSync(join(ROOT, 'nextcloud-talk', 'pill-plugin.json'), 'utf8'));
  ok(sharedProgramProblems([['nextcloud-files', ncFiles], ['nextcloud-talk', ncTalkShipped]]).length === 0, 'Nextcloud Files and Talk pin the same install');
  const drifted = structuredClone(ncTalkShipped);
  drifted.install.version = '0.269.0';
  const shared = sharedProgramProblems([['nextcloud-files', ncFiles], ['nextcloud-talk', drifted]]);
  ok(shared.length === 2 && shared.every(([, why]) => why.includes('nextcloud-mcp-server')), `two pins of one program are caught (${JSON.stringify(shared)})`);
  // On every folder of the group, so `--only` either one catches it (D2-c Review 2).
  ok(deepEqual(shared.map(([f]) => f).sort(), ['nextcloud-files', 'nextcloud-talk']) && shared.find(([f]) => f === 'nextcloud-files')[1].includes('as nextcloud-talk does'), `a drift is reported on both folders (${JSON.stringify(shared)})`);
  const third = sharedProgramProblems([['a', ncFiles], ['b', ncFiles], ['c', drifted]]);
  ok(deepEqual(third.map(([f]) => f), ['a', 'b', 'c']) && third[0][1].includes('as c does') && third[2][1].includes('as a, b do'), `a group of three names the folders each differs from (${JSON.stringify(third)})`);
  const byCommand = structuredClone(drifted);
  delete byCommand.binary_name;
  ok(sharedProgramProblems([['nextcloud-files', ncFiles], ['nextcloud-talk', byCommand]]).length === 2, 'a shared runtime.command is caught too');
  ok(sharedProgramProblems([['nextcloud-files', ncFiles], ['telegram', tgManifest]]).length === 0, 'different programs never conflict');
  // Their policies pass the shipped manifests and catch each weakening.
  const policyErrors = (id, base, mutate) => {
    const m = structuredClone(base);
    mutate(m);
    const errs = [];
    POLICIES[id](m, (why) => errs.push(why));
    return errs;
  };
  // permissions.network_cidrs: an audited built-in's alone, each written its one way.
  const cidrErrors = (mutate) => {
    const m = structuredClone(tgManifest);
    mutate(m);
    return validate(schemaForTest, schemaForTest, m);
  };
  ok(cidrErrors(() => {}).length === 0, `the schema takes Telegram's address ranges (${cidrErrors(() => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['a custom manifest\'s', (m) => { m.tier = 'custom'; delete m.install.with; }],
    ['one not built in', (m) => { delete m.built_in; delete m.install.with; }],
    ['none', (m) => { m.permissions.network_cidrs = []; }],
    ['too many', (m) => { m.permissions.network_cidrs = Array.from({ length: 33 }, (_, i) => `8.8.${i}.0/24`); }],
    ['one twice', (m) => { m.permissions.network_cidrs.push(m.permissions.network_cidrs[0]); }],
    ...['8.8.8.8', '8.0.0.0/15', '0.0.0.0/0', '8.8.8.0/33', '8.8.8.0/024', '08.8.8.0/24', '::/0', '2a00::/31', '2a0a:f280::/129', '2A0A:F280::/32', '[2a0a:f280::]/32', '2a0a:f280::%1/32', 'telegram.org/24', '8.8.8.0/24 ', '8.8.8.0:443/24'].map((cidr) => [JSON.stringify(cidr), (m) => { m.permissions.network_cidrs = [cidr]; }]),
  ]) ok(cidrErrors(mutate).length > 0, `the schema refuses permissions.network_cidrs: ${what}`);
  ok(policyErrors('dev.pill.telegram', tgManifest, () => {}).length === 0, `Telegram's shipped manifest passes its policy (${policyErrors('dev.pill.telegram', tgManifest, () => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['.env read', (m) => { delete m.runtime.env_overrides.PYTHON_DOTENV_DISABLED; }],
    ['server roots over client roots', (m) => { m.runtime.env_overrides.TELEGRAM_SERVER_ROOTS_ONLY = '1'; }],
    ['roots fallback', (m) => { delete m.runtime.env_overrides.TELEGRAM_ALLOW_SERVER_ROOTS_FALLBACK; }],
    ['feed on', (m) => { m.runtime.env_overrides.TELEGRAM_EVENT_FEED = '1'; }],
    ['transport by env', (m) => { m.runtime.env_overrides.MCP_TRANSPORT = 'stdio'; }],
    ['an abbreviation open', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--transp'); }],
    ['a root prefix open', (m) => { m.runtime.blocked_arg_prefixes = ['~', '.', '\\']; }],
    ['no home of its own', (m) => { delete m.profiles.isolate_home; }],
    ['the person\'s own home', (m) => { m.profiles.isolate_home = false; }],
    ['positional args', (m) => { m.runtime.args = ['/']; }],
    ['no python-socks', (m) => { delete m.install.with; }],
    ['another python-socks', (m) => { m.install.with = ['python-socks==3.2.1']; }],
    ['another package beside it', (m) => { m.install.with.push('markdown==3.11.4'); }],
    ['a host named', (m) => { m.permissions.network = ['api.telegram.org']; }],
    ['no address ranges', (m) => { delete m.permissions; }],
    ['a range dropped', (m) => { m.permissions.network_cidrs.pop(); }],
    ['another range', (m) => { m.permissions.network_cidrs.push('8.8.8.0/24'); }],
    ['a range twice', (m) => { m.permissions.network_cidrs.push(m.permissions.network_cidrs[0]); }],
    ['a range widened', (m) => { m.permissions.network_cidrs = m.permissions.network_cidrs.map((c) => (c === '149.154.160.0/20' ? '149.154.0.0/16' : c)); }],
    ['a proxy of the manifest\'s', (m) => { m.runtime.env_overrides.TELEGRAM_PROXY_TYPE = ''; }],
    ['PyPI package', (m) => { delete m.install.git_url; delete m.install.git_rev; m.install.allow_scripts = false; }],
    ['another fork', (m) => { m.install.git_url = 'https://github.com/fork/telegram-mcp.git'; }],
    ['probe without JSON check', (m) => { delete m.auth.providers[0].test_json_match; }],
    ['the pasted way\'s probe without JSON check', (m) => { delete m.auth.providers[1].test_json_match; }],
    ['probe sends', (m) => { m.auth.providers[0].test_mcp_tool = { name: 'send_message', arguments: {} }; }],
    ['session generator', (m) => { m.runtime.command = 'telegram-mcp-generate-session'; }],
    ['the sign-in as a program\'s own', (m) => { delete m.auth.providers[0].telegram_auth; m.auth.providers[0].login_args = ['--qr']; }],
    ['login words beside the node\'s sign-in', (m) => { m.auth.providers[0].login_args = ['--qr']; }],
    ['one mode gone', (m) => { m.auth.providers[0].telegram_auth.modes = ['qr']; }],
    ['a session string asked for at the QR', (m) => { m.auth.providers[0].secrets = [structuredClone(m.auth.providers[1].secrets[1])]; }],
    ['the member\'s own app asked for at the QR', (m) => { const [login, pasted] = m.auth.providers; login.fields = [{ ...pasted.fields[0], required: false }]; login.secrets = [{ ...pasted.secrets[0], required: false }]; }],
    ['the API hash as a plain field', (m) => { const w = m.auth.providers[1]; w.fields.push(w.secrets.shift()); }],
    ['profiles from before moved to the QR', (m) => { m.auth.legacy_provider = 'telegram_login'; }],
    ['profiles from before left with no way in', (m) => { delete m.auth.legacy_provider; }],
    ['the session string way gone', (m) => { m.auth.providers.pop(); }],
    ['a pasted session string made optional', (m) => { m.auth.providers[1].secrets[1].required = false; }],
    ['an app\'s hash in an override', (m) => { m.runtime.env_overrides.TELEGRAM_API_HASH = '0'; }],
    ['an app\'s ID as a default', (m) => { m.auth.providers[1].fields[0].default = '12345'; }],
    ['an app\'s ID as a preset', (m) => { m.auth.providers[0].preset = { api_id: '12345' }; }],
    ['read_only claimed', (m) => { m.runtime.capability_tiers = ['read_only', 'standard']; }],
    ['no cryptography floor', (m) => { m.install.constraints = m.install.constraints.filter((c) => !c.startsWith('cryptography')); }],
    ['an older cryptography floor', (m) => { m.install.constraints = m.install.constraints.map((c) => (c.startsWith('cryptography') ? 'cryptography>=48' : c)); }],
    ["a dotenv floor below upstream's 1.2.2", (m) => { m.install.constraints = m.install.constraints.map((c) => (c.startsWith('python-dotenv') ? 'python-dotenv>=1.2,<2' : c)); }],
    ['a dotenv ceiling alone', (m) => { m.install.constraints = m.install.constraints.map((c) => (c.startsWith('python-dotenv') ? 'python-dotenv<2' : c)); }],
  ]) ok(policyErrors('dev.pill.telegram', tgManifest, mutate).length > 0, `Telegram's policy refuses: ${what}`);
  // Floors read as PEP 440 and PEP 503 do: a higher floor, `==` or `~=`, and any spelling of the name hold.
  for (const constraints of [['Python_Dotenv>=1.3', 'cryptography~=51.0'], ['python.dotenv==1.2.4', 'cryptography>=50.0.1,<52']]) {
    ok(policyErrors('dev.pill.telegram', tgManifest, (m) => { m.install.constraints = ['telethon>=1.45,<2', 'mcp>=1.30,<2', ...constraints]; }).length === 0, `Telegram's floors accept ${JSON.stringify(constraints)}`);
  }
  const ncTalk = JSON.parse(readFileSync(join(ROOT, 'nextcloud-talk', 'pill-plugin.json'), 'utf8'));
  ok(policyErrors('dev.pill.nextcloud-talk', ncTalk, () => {}).length === 0, `Nextcloud Talk's shipped manifest passes its policy (${policyErrors('dev.pill.nextcloud-talk', ncTalk, () => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['every app', (m) => { m.runtime.args = ['run', '--transport', 'stdio', '--no-oauth']; }],
    ['files app', (m) => { m.runtime.args[4] = 'webdav'; }],
    ['enable-app open', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '-e'); }],
    ['gating off', (m) => { m.runtime.env_overrides.MCP_DISABLE_CAPABILITY_GATING = 'true'; }],
    ['settings files on', (m) => { delete m.runtime.env_overrides.CORE_LOADERS_FOR_DYNACONF; }],
    ['install only', (m) => { delete m.auth.test_mcp_tool; m.auth.test_args = ['--help']; }],
    ['source builds', (m) => { m.install.allow_scripts = true; }],
    ['read_only claimed', (m) => { m.runtime.capability_tiers = ['read_only', 'standard']; }],
  ]) ok(policyErrors('dev.pill.nextcloud-talk', ncTalk, mutate).length > 0, `Nextcloud Talk's policy refuses: ${what}`);
  // Browser Use Cloud's key (IC-3): its policy and the generic remote-key checks.
  const buCloud = JSON.parse(readFileSync(join(ROOT, 'browser-use-cloud', 'pill-plugin.json'), 'utf8'));
  const buAudit = readFileSync(join(ROOT, 'browser-use-cloud', 'AUDIT.md'), 'utf8');
  ok(policyErrors('dev.pill.browser-use-cloud', buCloud, () => {}).length === 0, `Browser Use Cloud's shipped manifest passes its policy (${policyErrors('dev.pill.browser-use-cloud', buCloud, () => {}).join('; ')})`);
  ok(remoteKeyProblems(buCloud, buAudit).length === 0, `Browser Use Cloud passes the remote-key checks (${remoteKeyProblems(buCloud, buAudit).join('; ')})`);
  for (const [what, mutate] of [
    ['another server', (m) => { m.runtime.remote_mcp_url = 'https://mcp.browser-use.com/mcp'; }],
    ['annotations', (m) => { m.auth.remote_mcp_api_key.read_only_enforcement = 'tool_annotations'; delete m.auth.remote_mcp_api_key.read_only_tools; }],
    ['a write let through', (m) => { m.auth.remote_mcp_api_key.read_only_tools.push('run_session'); }],
    ['another header', (m) => { m.auth.remote_mcp_api_key.header = 'x-api-key'; }],
    ['another scheme', (m) => { m.auth.remote_mcp_api_key.auth_scheme = 'api_key'; }],
    ['another host', (m) => { m.permissions.network.push('cloud.browser-use.com'); }],
    ['a write as probe', (m) => { m.auth.test_mcp_tool = { name: 'run_session', arguments: { task: 'x' } }; }],
    ['the bare alias', (m) => { m.aliases = [...(m.aliases ?? []), 'Browser Use']; }],
  ]) ok(policyErrors('dev.pill.browser-use-cloud', buCloud, mutate).length > 0, `Browser Use Cloud's policy refuses: ${what}`);
  const keyErrors = (mutate, audit = buAudit) => {
    const m = structuredClone(buCloud);
    mutate(m);
    return remoteKeyProblems(m, audit);
  };
  ok(keyErrors((m) => { delete m.auth.remote_mcp_api_key.read_only_enforcement; delete m.auth.remote_mcp_api_key.read_only_tools; }).length > 0, 'a Read-only grant by omission is refused');
  ok(keyErrors((m) => { m.auth.remote_mcp_api_key.header = 'cookie'; }).length > 0, 'a cookie header is refused');
  ok(keyErrors((m) => { delete m.auth.test_mcp_tool; }).length > 0, 'a key never proved is refused');
  ok(keyErrors((m) => { m.auth.test_mcp_tool = { name: 'run_session', arguments: {} }; }).length > 0, 'a key proved by a write is refused');
  ok(keyErrors((m) => { m.auth.remote_mcp_api_key.header = 'Authorization'; }).length > 0, 'a header in another case is refused, as by the schema');
  ok(keyErrors(() => {}, buAudit.replaceAll('list_browser_profiles', 'profiles')).length > 0, 'an audit that leaves out an allowed tool is refused');
  ok(keyErrors(() => {}, buAudit.replaceAll('Authorization: Bearer', 'a header')).length > 0, 'an audit that leaves out how the key is sent is refused');
  const elastic = (m) => { m.auth.remote_mcp_api_key.auth_scheme = 'api_key'; };
  ok(keyErrors(elastic, buAudit.replaceAll('Authorization: Bearer', 'Authorization: ApiKey')).length === 0, 'a key sent as ApiKey passes where the audit says so');
  ok(keyErrors(elastic).length > 0, 'an audit that says Bearer of a key sent as ApiKey is refused');
  for (const word of ['basic', 'ApiKey', 'constructor', '']) {
    const said = keyErrors((m) => { m.auth.remote_mcp_api_key.auth_scheme = word; }, buAudit.replaceAll('Authorization: Bearer', 'Authorization: ApiKey'));
    ok(said.length === 1 && said[0].includes('.auth_scheme '), `the scheme ${JSON.stringify(word)} is refused once, with no word on AUDIT.md (${said.join('; ')})`);
  }
  for (const word of ['bearer', 'api_key']) ok(keyErrors((m) => { m.auth.remote_mcp_api_key.header = 'x-api-key'; m.auth.remote_mcp_api_key.auth_scheme = word; }, `${buAudit} x-api-key`).length === 1, `a scheme (${word}) in a header that carries the key bare is refused`);
  ok(remoteKeyProblems({ runtime: { mode: 'remote_mcp' }, auth: { flow: 'remote_mcp_oauth' } }, '').length === 0, 'OAuth is not a key');
  // BambooHR and the pinned-subdomain contract.
  const bamboo = JSON.parse(readFileSync(join(ROOT, 'bamboohr', 'pill-plugin.json'), 'utf8'));
  const subErrors = (mutate) => {
    const m = structuredClone(bamboo);
    mutate(m);
    return remoteKeyProblems(m, '');
  };
  ok(subErrors(() => {}).length === 0, `BambooHR's shipped manifest passes the pinned-subdomain checks (${subErrors(() => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['a one-name domain', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.com/mcp'; m.permissions.network = ['*.com']; }],
    ['the whole host', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}/mcp'; }],
    ['the path', (m) => { m.runtime.remote_mcp_url = 'https://api.bamboohr.com/{subdomain}'; }],
    ['the query', (m) => { m.runtime.remote_mcp_url = 'https://api.bamboohr.com/mcp?c={subdomain}'; }],
    ['a later label', (m) => { m.runtime.remote_mcp_url = 'https://api.{subdomain}.bamboohr.com/mcp'; }],
    ['part of a label', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}-api.bamboohr.com/mcp'; }],
    ['the domain', (m) => { m.runtime.remote_mcp_url = 'https://api.{subdomain}.com/mcp'; }],
    ['the user', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}@api.bamboohr.com/mcp'; }],
    ['twice', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/{subdomain}'; }],
    ['before a port', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com:8443/mcp'; }],
    ['before a query', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/mcp?x=1'; }],
    ['before a traversal', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/../mcp'; }],
    ['before a traversal with parameters', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/..;x/mcp'; }],
    ['before an escaped dot', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/%2E%2e/mcp'; }],
    ['before an escaped control character', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/mcp%00'; }],
    ['before a control character', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/mcp\u0001'; }],
    ['before an escape of nothing', (m) => { m.runtime.remote_mcp_url = 'https://{subdomain}.bamboohr.com/mcp%zz'; }],
    ['with no wildcard host', (m) => { m.permissions.network = ['api.bamboohr.com']; }],
    ['with another wildcard host', (m) => { m.permissions.network = ['*.example.com', '*.com']; }],
    ['with no pattern', (m) => { delete m.auth.fields[0].pattern; }],
    ['with a pattern that takes a dot', (m) => { m.auth.fields[0].pattern = '^[a-z0-9.-]+$'; }],
    ['with a pattern that takes upper case', (m) => { m.auth.fields[0].pattern = '^[A-Za-z0-9]{1,63}$'; }],
    ['with a pattern of any length', (m) => { m.auth.fields[0].pattern = '^[a-z0-9]+$'; }],
    ['optional', (m) => { m.auth.fields[0].required = false; }],
    ['with a default that is no label', (m) => { m.auth.fields[0].default = 'a.b'; }],
  ]) ok(subErrors(mutate).length > 0, `a typed subdomain is refused: ${what}`);
  // PostHog's split, and the fixed headers any hosted server may name.
  const posthog = JSON.parse(readFileSync(join(ROOT, 'posthog', 'pill-plugin.json'), 'utf8'));
  const posthogAudit = readFileSync(join(ROOT, 'posthog', 'AUDIT.md'), 'utf8');
  ok(policyErrors('dev.pill.posthog', posthog, () => {}).length === 0, `PostHog's shipped manifest passes its policy (${policyErrors('dev.pill.posthog', posthog, () => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['Read-only without the split', (m) => { delete m.runtime.remote_mcp_headers; }],
    ['the split turned off', (m) => { m.runtime.remote_mcp_headers['x-posthog-split-writes'] = 'false'; }],
    ['another header beside it', (m) => { m.runtime.remote_mcp_headers['x-posthog-mcp-mode'] = 'tools'; }],
    ['Standard alone', (m) => { m.runtime.capability_tiers = ['standard']; }],
    ['Admin', (m) => { m.runtime.capability_tiers.push('admin'); }],
    ['no enforcement named', (m) => { delete m.auth.remote_mcp_oauth; }],
    ['scopes as the hold', (m) => { m.auth.remote_mcp_oauth.read_only_enforcement = 'oauth_scopes'; }],
    ['scopes named', (m) => { m.auth.remote_mcp_oauth.scopes = ['openid']; }],
    ['another server', (m) => { m.runtime.remote_mcp_url = 'https://mcp-eu.posthog.com/mcp'; }],
  ]) ok(policyErrors('dev.pill.posthog', posthog, mutate).length > 0, `PostHog's policy refuses: ${what}`);
  ok(remoteHeaderProblems(posthog, posthogAudit).length === 0, `PostHog passes the fixed-header checks (${remoteHeaderProblems(posthog, posthogAudit).join('; ')})`);
  ok(remoteHeaderProblems(posthog, posthogAudit.replaceAll('x-posthog-split-writes', 'a header')).length > 0, 'an audit that leaves out a fixed header is refused');
  const schema = JSON.parse(readFileSync(SCHEMA_PATH, 'utf8'));
  // Each case is refused by the script and by the schema alike, or taken by both.
  const headerCase = (headers, mode = 'remote_mcp') => {
    const m = structuredClone(posthog);
    m.runtime.remote_mcp_headers = headers;
    const bySchema = validate(schema, schema.$defs.runtime, m.runtime).length > 0;
    m.runtime.mode = mode;
    return [remoteHeaderProblems(m, null).length > 0, bySchema];
  };
  const headersOf = (n) => Object.fromEntries(Array.from({ length: n }, (_, i) => [`x-vendor-${i}`, 'on']));
  for (const [what, headers] of [
    ['one', { 'x-vendor-mode': 'split' }], ['a value with spaces and marks', { 'x-vendor-mode': 'a b; c="d|e~"' }], ['a one-letter name and value', { x: '1' }],
    ['the longest name and value', { ['x'.repeat(64)]: 'v'.repeat(256) }], ['sixteen', headersOf(16)],
  ]) ok(headerCase(headers).every((refused) => !refused), `fixed headers taken: ${what} (${headerCase(headers)})`);
  for (const [what, headers] of [
    ['seventeen', headersOf(17)], ['a capital', { 'X-Vendor-Mode': 'split' }], ['no name', { '': 'on' }], ['a name too long', { ['x'.repeat(65)]: 'on' }],
    ['a name starting with a digit', { '1x': 'on' }], ['a name ending in -', { 'x-': 'on' }], ['a space in a name', { 'x vendor': 'on' }], ['a colon in a name', { 'x-a:b': 'on' }],
    ['a line break in a name', { 'x-a\r\nx-b': 'on' }], ['an underscore', { x_a: 'on' }], ['no value', { 'x-a': '' }], ['a value too long', { 'x-a': 'v'.repeat(257) }],
    ['a line break in a value', { 'x-a': 'on\r\nx-b: 1' }], ['a line break at its end', { 'x-a': 'on\n' }], ['a tab', { 'x-a': 'a\tb' }], ['a NUL', { 'x-a': 'a\0b' }], ['DEL', { 'x-a': 'a\x7f' }],
    ['beyond ASCII', { 'x-a': 'é' }], ['a space before', { 'x-a': ' on' }], ['a space after', { 'x-a': 'on ' }], ['a placeholder', { 'x-a': '{token}' }], ['a brace', { 'x-a': 'a}' }], ['a number', { 'x-a': 1 }],
    ...[...REMOTE_KEY_HEADERS, ...REMOTE_HEADERS_FORBIDDEN, 'mcp-session-id', 'mcp-protocol-version', 'mcp-x', 'proxy-x', 'sec-fetch-mode'].map((name) => [name, { [name]: 'on' }]),
    ['Authorization, by its capital', { Authorization: 'on' }],
  ]) ok(headerCase(headers).every(Boolean), `fixed headers refused: ${what} (${headerCase(headers)})`);
  for (const mode of ['cli', 'stdio_mcp']) ok(headerCase({ 'x-vendor-mode': 'split' }, mode)[0], `fixed headers on ${mode} are refused`);
  ok(!remoteHeaderProblems({ runtime: { mode: 'remote_mcp', remote_mcp_headers: { 'x-a': 'hunter2\n' } } }, null).join().includes('hunter2'), 'a refused value is never said back');
  // Splunk and the custom-host contract (allow_custom_host).
  const splunk = JSON.parse(readFileSync(join(ROOT, 'splunk', 'pill-plugin.json'), 'utf8'));
  const splunkAudit = readFileSync(join(ROOT, 'splunk', 'AUDIT.md'), 'utf8');
  ok(policyErrors('dev.pill.splunk', splunk, () => {}).length === 0, `Splunk's shipped manifest passes its policy (${policyErrors('dev.pill.splunk', splunk, () => {}).join('; ')})`);
  ok(remoteKeyProblems(splunk, splunkAudit).length === 0, `Splunk passes the remote-key checks (${remoteKeyProblems(splunk, splunkAudit).join('; ')})`);
  for (const [what, mutate] of [
    ['no custom host', (m) => { delete m.auth.remote_mcp_api_key.allow_custom_host; }],
    ['another address', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}/extra'; }],
    ['annotations', (m) => { m.auth.remote_mcp_api_key.read_only_enforcement = 'tool_annotations'; delete m.auth.remote_mcp_api_key.read_only_tools; }],
    ['a search let through at Read-only', (m) => { m.auth.remote_mcp_api_key.read_only_tools.push('splunk_run_query'); }],
    ['a saved search let through at Read-only', (m) => { m.auth.remote_mcp_api_key.read_only_tools.push('splunk_run_saved_search'); }],
    ['no setup check in the allowlist', (m) => { m.auth.remote_mcp_api_key.read_only_tools = m.auth.remote_mcp_api_key.read_only_tools.filter((t) => t !== 'splunk_get_info'); }],
    ['no token hint', (m) => { delete m.auth.secrets[0].hint; }],
    ['another header', (m) => { m.auth.remote_mcp_api_key.header = 'x-api-key'; }],
    ['another scheme', (m) => { m.auth.remote_mcp_api_key.auth_scheme = 'api_key'; }],
    ['another probe', (m) => { m.auth.test_mcp_tool = { name: 'splunk_run_query', arguments: {} }; }],
    ['an optional endpoint', (m) => { m.auth.fields[0].required = false; }],
    ['an open pattern', (m) => { m.auth.fields[0].pattern = 'https://.+'; }],
    ['an admin tier', (m) => { m.runtime.capability_tiers = ['read_only', 'standard', 'admin']; }],
  ]) ok(policyErrors('dev.pill.splunk', splunk, mutate).length > 0, `Splunk's policy refuses: ${what}`);
  const hostErrors = (mutate) => {
    const m = structuredClone(splunk);
    mutate(m);
    return remoteKeyProblems(m, splunkAudit);
  };
  const hostField = (m, extra = {}) => { m.auth.fields = [{ name: 'host', label: 'Server', type: 'host', port: { name: 'port', default: 8089 }, ...extra }]; };
  for (const [what, mutate] of [
    ['a full endpoint URL', () => {}],
    ['a base URL and a fixed path', (m) => { m.auth.fields[0].name = 'server'; m.runtime.remote_mcp_url = 'https://{server}/api/agent_builder/mcp'; }],
    ['a host and its own port', (m) => { hostField(m); m.runtime.remote_mcp_url = 'https://{host}:{port}/services/mcp'; }],
    ['a host and a literal port', (m) => { hostField(m); m.runtime.remote_mcp_url = 'https://{host}:8089/services/mcp'; }],
    ['a host and a select', (m) => { hostField(m); m.auth.fields.push({ name: 'locale', label: 'Locale', type: 'select', options: [{ value: 'en-US', label: 'English' }] }); m.runtime.remote_mcp_url = 'https://{host}/{locale}/splunkd/__raw/services/mcp'; }],
  ]) ok(hostErrors(mutate).length === 0, `allow_custom_host takes ${what} (${hostErrors(mutate).join('; ')})`);
  for (const [what, mutate] of [
    ['on an OAuth way', (m) => { m.auth.flow = 'remote_mcp_oauth'; }],
    ['on a sign-in of none', (m) => { m.auth.flow = 'none'; }],
    ['on a bundle', (m) => { delete m.runtime.remote_mcp_url; m.runtime.remote_mcp_servers = [{ id: 'one', url: 'https://{endpoint}' }]; }],
    ['with no host or url placeholder', (m) => { m.runtime.remote_mcp_url = 'https://mcp.splunk.example.com/services/mcp'; }],
    ['with a text field', (m) => { m.auth.fields[0].type = 'text'; }],
    ['with an email field', (m) => { m.auth.fields[0].type = 'email'; }],
    ['with a secret', (m) => { m.runtime.remote_mcp_url = 'https://{token}'; }],
    ['with an optional host', (m) => { hostField(m, { required: false }); m.runtime.remote_mcp_url = 'https://{host}/services/mcp'; }],
    ['with a url placeholder in a subdomain', (m) => { m.runtime.remote_mcp_url = 'https://mcp.{endpoint}'; }],
    ['with a url placeholder in the path', (m) => { m.runtime.remote_mcp_url = 'https://splunk.example.com/{endpoint}'; }],
    ['with a host placeholder in the path', (m) => { hostField(m); m.runtime.remote_mcp_url = 'https://splunk.example.com/{host}/mcp'; }],
    ['with two servers', (m) => { m.auth.fields.push({ name: 'other', label: 'Other', type: 'url' }); m.runtime.remote_mcp_url = 'https://{endpoint}/{other}'; }],
    ['with a query', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}/mcp?x=1'; }],
    ['with a fragment', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}/mcp#x'; }],
    ['with a user', (m) => { hostField(m); m.runtime.remote_mcp_url = 'https://user@{host}/mcp'; }],
    ['with a dot-dot segment', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}/../admin'; }],
    ['with an empty segment', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}//mcp'; }],
    ['with an encoded dot', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}/%2E%2e/admin'; }],
    ['with an encoded slash', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}/a%2fb'; }],
    ['over plain HTTP', (m) => { m.runtime.remote_mcp_url = 'http://{endpoint}'; }],
    ['with a port stacked after a url', (m) => { m.runtime.remote_mcp_url = 'https://{endpoint}:8089/services/mcp'; }],
    ['with another field as the port', (m) => { hostField(m); m.auth.fields.push({ name: 'other', label: 'Other', type: 'text' }); m.runtime.remote_mcp_url = 'https://{host}:{other}/services/mcp'; }],
    ['with a port not after its host', (m) => { hostField(m); m.runtime.remote_mcp_url = 'https://{host}/services/{port}'; }],
    ['with a port out of range', (m) => { hostField(m); m.runtime.remote_mcp_url = 'https://{host}:70000/services/mcp'; }],
  ]) ok(hostErrors(mutate).length > 0, `allow_custom_host is refused ${what}`);
  ok(keyErrors((m) => { m.auth.fields = [{ name: 'host', label: 'Server', type: 'host' }]; m.runtime.remote_mcp_url = 'https://{host}/v3/mcp'; }).length > 0, 'a host placeholder without allow_custom_host is refused (select-only by default)');
  ok(keyErrors((m) => { m.auth.fields = [{ name: 'region', label: 'Region', type: 'select', options: [{ value: 'us', label: 'US' }] }]; m.runtime.remote_mcp_url = 'https://api.{region}.browser-use.com/v3/mcp'; }).length === 0, 'a select placeholder without allow_custom_host is still taken');
  ok(remoteKeyProblems({ runtime: { mode: 'cli' }, auth: { flow: 'api_key_guided', remote_mcp_api_key: { allow_custom_host: true } } }, '').length > 0, 'allow_custom_host off a hosted server is refused');
  const runCloud = JSON.parse(readFileSync(join(ROOT, 'run-cloud', 'pill-plugin.json'), 'utf8'));
  ok(policyErrors('dev.pill.run-cloud', runCloud, () => {}).length === 0, `Run Cloud's shipped manifest passes its policy (${policyErrors('dev.pill.run-cloud', runCloud, () => {}).join('; ')})`);
  ok(policyErrors('dev.pill.run-cloud', runCloud, (m) => { m.agent_hints.safety_notes = []; }).length > 0, 'Run Cloud\'s policy refuses notes without the billing guard');
  // Pandoc ends GHC runtime options before anything else; Quarto has no Read-only
  // level, keeps publish at Admin and holds a proxied call to Standard.
  const pandocManifest = JSON.parse(readFileSync(join(ROOT, 'pandoc', 'pill-plugin.json'), 'utf8'));
  ok(policyErrors('dev.pill.pandoc', pandocManifest, () => {}).length === 0, `Pandoc's shipped manifest passes its policy (${policyErrors('dev.pill.pandoc', pandocManifest, () => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['without --RTS', (m) => { m.runtime.args = ['--pdf-engine=pdflatex']; }],
    ['with --RTS after the pin', (m) => { m.runtime.args = ['--pdf-engine=pdflatex', '--RTS']; }],
    ['with -RTS for --RTS', (m) => { m.runtime.args = ['-RTS', '--pdf-engine=pdflatex']; }],
  ]) ok(policyErrors('dev.pill.pandoc', pandocManifest, mutate).length > 0, `Pandoc's policy refuses runtime.args ${what}`);
  for (const flag of PANDOC_WRITER_FLAGS) {
    ok(policyErrors('dev.pill.pandoc', pandocManifest, (m) => { m.runtime.blocked_flag_value_suffixes = m.runtime.blocked_flag_value_suffixes.filter((r) => r.flag !== flag); }).length > 0, `Pandoc's policy refuses a dropped ${flag} Lua-writer suffix rule`);
  }
  ok(PANDOC_PRINT_TEMPLATE_FLAGS.length === 9 && PANDOC_PRINT_TEMPLATE_FLAGS[1] === '--print-default-t' && PANDOC_PRINT_TEMPLATE_FLAGS[8] === '--print-default-template', `Pandoc's -D spellings are -D and --print-default-t..--print-default-template (${PANDOC_PRINT_TEMPLATE_FLAGS.join(' ')})`);
  for (const flag of PANDOC_PRINT_TEMPLATE_FLAGS) {
    ok(policyErrors('dev.pill.pandoc', pandocManifest, (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag); }).length > 0, `Pandoc's policy refuses a dropped ${flag} block`);
    ok(policyErrors('dev.pill.pandoc', pandocManifest, (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.map((f) => (f.flag === flag ? { ...f, tier: 'read_only' } : f)); }).length > 0, `Pandoc's policy refuses ${flag} held at Read-only alone`);
  }
  for (const [what, mutate] of [
    ['no suffix rules', (m) => { delete m.runtime.blocked_flag_value_suffixes; }],
    ['a suffix other than lua', (m) => { m.runtime.blocked_flag_value_suffixes[0].suffix = '.lua'; }],
    ['no strip_after', (m) => { delete m.runtime.blocked_flag_value_suffixes[0].strip_after; }],
    ['strip_after without -', (m) => { m.runtime.blocked_flag_value_suffixes[0].strip_after = ['+']; }],
    ['no .lua substring', (m) => { m.runtime.blocked_arg_substrings = []; }],
  ]) ok(policyErrors('dev.pill.pandoc', pandocManifest, mutate).length > 0, `Pandoc's policy refuses ${what}`);
  // hledger ends GHC runtime options ahead of every caller word.
  const hledgerManifest = JSON.parse(readFileSync(join(ROOT, 'hledger', 'pill-plugin.json'), 'utf8'));
  ok(policyErrors('dev.pill.hledger', hledgerManifest, () => {}).length === 0, `hledger's shipped manifest passes its policy (${policyErrors('dev.pill.hledger', hledgerManifest, () => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['runtime.args without --RTS', (m) => { delete m.runtime.args; }],
    ['runtime.args with -RTS for --RTS', (m) => { m.runtime.args = ['-RTS']; }],
    ['runtime.args with a word after --RTS', (m) => { m.runtime.args = ['--RTS', '--no-conf']; }],
    ['runtime.args with --RTS behind another word', (m) => { m.runtime.args = ['--no-conf', '--RTS']; }],
    ['a level pin that reopens runtime options', (m) => { m.runtime.tier_runtime.read_only.args = ['--no-conf', '+RTS']; }],
    // No leading `+`: only the RTS-word regex catches these.
    ['a level pin that ends runtime options early', (m) => { m.runtime.tier_runtime.read_only.args = ['--no-conf', '--RTS']; }],
    ['a level pin with an RTS word in lowercase', (m) => { m.runtime.tier_runtime.read_only.args = ['--no-conf', '-rts']; }],
  ]) ok(policyErrors('dev.pill.hledger', hledgerManifest, mutate).length > 0, `hledger's policy refuses ${what}`);
  const quartoManifest = JSON.parse(readFileSync(join(ROOT, 'quarto', 'pill-plugin.json'), 'utf8'));
  ok(policyErrors('dev.pill.quarto', quartoManifest, () => {}).length === 0, `Quarto's shipped manifest passes its policy (${policyErrors('dev.pill.quarto', quartoManifest, () => {}).join('; ')})`);
  for (const [what, mutate] of [
    ['a Read-only level', (m) => { m.runtime.capability_tiers = ['read_only', 'standard', 'admin']; }],
    ['no Admin level', (m) => { m.runtime.capability_tiers = ['standard']; }],
    ['publish at Standard', (m) => { m.runtime.tier_subcommands.standard.push(['publish']); }],
    ['a scoped publish at Standard', (m) => { m.runtime.tier_subcommands.standard.push(['publish', 'quarto-pub']); }],
    ['no Standard allowlist', (m) => { delete m.runtime.tier_subcommands; }],
    ['a dropped Standard subcommand', (m) => { m.runtime.tier_subcommands.standard.pop(); }],
    ['no proxy_max_tier', (m) => { delete m.runtime.proxy_max_tier; }],
    ['proxy_max_tier admin', (m) => { m.runtime.proxy_max_tier = 'admin'; }],
    ['pandoc unblocked', (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => w[0] !== 'pandoc'); }],
    ...QUARTO_BLOCKED.filter((words) => words.length === 2).map((words) => [`${words.join(' ')} unblocked`, (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => JSON.stringify(w) !== JSON.stringify(words)); }]),
    ['create --open held to a level', (m) => { m.runtime.blocked_flags = [{ subcommand: ['create'], flag: '--open', tier: 'standard' }]; }],
    ['create --open unblocked', (m) => { m.runtime.blocked_flags = []; }],
  ]) ok(policyErrors('dev.pill.quarto', quartoManifest, mutate).length > 0, `Quarto's policy refuses ${what}`);
  // uv extras (E-b follow-up): PyPI, OSV and GitHub know the bare package.
  const edgar = { folder: 'edgartools', manifest: { id: 'dev.pill.edgartools', upstream_repo: 'https://github.com/dgunning/edgartools', binary_name: 'edgartools', install: { strategy: 'uv', package_spec: 'edgartools[ai]', version: '6.6.0' } } };
  ok(packageBaseName(edgar.manifest.install) === 'edgartools' && packageBaseName({ strategy: 'uv', package_spec: 'pkg[a,b-c]' }) === 'pkg' && packageBaseName({ strategy: 'uv', package_spec: 'huggingface_hub' }) === 'huggingface_hub', 'uv extras are left off the package name');
  ok(packageBaseName({ strategy: 'npm', package_spec: '@scope/cli' }) === '@scope/cli', 'other strategies keep their spec');
  const q = osvQuery(edgar);
  ok(q?.package?.ecosystem === 'PyPI' && q.package.name === 'edgartools' && q.version === '6.6.0', `OSV is asked for edgartools, not ${JSON.stringify(q?.package?.name)}`);
  ok(packageMatches(edgar, { ecosystem: 'pip', name: 'edgartools' }) && packageMatches(edgar, { ecosystem: 'pip', name: 'EdgarTools' }), 'a pip advisory for edgartools matches edgartools[ai]');
  ok(!packageMatches(edgar, { ecosystem: 'pip', name: 'edgar' }) && !packageMatches(edgar, { ecosystem: 'npm', name: 'other' }), 'another package does not match');
  const hub = { folder: 'huggingface', manifest: { id: 'dev.pill.huggingface', install: { strategy: 'uv', package_spec: 'huggingface_hub', version: '1.0.0' } } };
  ok(packageMatches(hub, { ecosystem: 'pip', name: 'huggingface-hub' }), 'pip names compare as PEP 503 normalizes them');
  const pypiAsked = [];
  const pypi = async (url) => {
    pypiAsked.push(url);
    return { ok: true, status: 200, json: { info: { version: '6.6.0' } } };
  };
  const upstream = await latestUpstream(edgar.manifest, pypi);
  ok(pypiAsked.join() === 'https://pypi.org/pypi/edgartools/json' && upstream.latest === '6.6.0' && upstream.source === 'https://pypi.org/project/edgartools/', `PyPI is asked for edgartools (${pypiAsked.join()})`);
  // Advisory lookups fail closed.
  const entry = (folder, extra = {}) => ({ folder, manifest: { id: `dev.pill.${folder}`, upstream_repo: `https://github.com/o/${folder}`, install: { strategy: 'npm', package_spec: folder, version: '1.0.0' }, ...extra }, errors: [], warnings: [] });
  const down = async () => {
    throw new Error('connect ECONNREFUSED');
  };
  let es = [entry('a')];
  await advisories(es, down);
  ok(es[0].advisory.errors.length >= 2 && summarize(es).lookupFailed === 1, 'network failure is a lookup failure');
  ok(exitCode(summarize(es), { offline: false, failOnAdvisory: true }) === 4, 'network failure exits 4');
  ok(issueAction(summarize(es), { number: 1 }) === 'update' && issueAction(summarize(es), null) === 'open', 'network failure never closes the issue');
  ok(advisoryCell(es[0], false).includes('unknown'), 'network failure shows unknown');
  const malformed = async (url) => (url.includes('osv.dev') ? { ok: true, status: 200, json: {} } : { ok: true, status: 200, json: [], next: null });
  es = [entry('b')];
  await advisories(es, malformed);
  ok(es[0].advisory.errors.some((x) => x.includes('OSV')) && exitCode(summarize(es), { offline: false, failOnAdvisory: false }) === 4, 'OSV without results fails closed');
  const ghError = async (url) => (url.includes('osv.dev') ? { ok: true, status: 200, json: { results: [{}] } } : { ok: false, status: 403, json: { message: 'rate limited' } });
  es = [entry('c')];
  await advisories(es, ghError);
  ok(es[0].advisory.errors.some((x) => x.includes('HTTP 403')), 'GitHub HTTP error fails closed');
  ok(es[0].advisory.errors.some((x) => x.includes('(rate limited)')), 'a GitHub error says what GitHub said');
  ok(httpProblem({ status: 403, json: { message: 'API rate limit exceeded for 192.0.2.7. | <b>@o `x`' } }) === 'HTTP 403 (API rate limit exceeded for this address. b o x)', 'an error carries no markup, mention or address into the public issue');
  ok(httpProblem({ status: 500, json: null }) === 'HTTP 500', 'an error with no message is its status');
  for (const [said, want] of [
    ['API rate limit exceeded for 2001:db8::7.', 'API rate limit exceeded for this address.'],
    ['2001:db8:0:1:2:3:4:7: refused, ::ffff:192.0.2.7 too', 'this address refused, this address too'],
    ['API rate limit exceeded for installation ID 81234567. If you reach out to GitHub Support for help, please include the request ID 0400:1A2B:3C4D5E:6F7A8B:6B363BAC and timestamp 2026-12-31 11:25:33 UTC.', 'API rate limit exceeded for installation ID. If you reach out to GitHub Support for help, please include the request ID and timestamp 2026-12-31 11:25:33 UTC.'],
    ['The user ID is missing for std::io', 'The user ID is missing for std::io'],
  ]) ok(httpProblem({ status: 403, json: { message: said } }) === `HTTP 403 (${want})`, `an error leaves out addresses and ids, and nothing else (${httpProblem({ status: 403, json: { message: said } })})`);
  {
    // Whatever is left is code in both cells of the public issue.
    const said = `see https://x.test #7 o/r#12 **b** &#64;name ${'x'.repeat(150)}`;
    const cells = [entry('c', { name: 'C' })];
    cells[0].upstreamError = `https://api.github.com/x: ${httpProblem({ status: 403, json: { message: said } })}`;
    await advisories(cells, async (url) => (url.includes('osv.dev') ? { ok: true, status: 200, json: { results: [{}] } } : { ok: false, status: 403, json: { message: said } }));
    const line = markdown(cells, false).split('\n').find((l) => l.startsWith('| C |'));
    const bare = line.replace(/`[^`]*`/g, '');
    ok(line.split(said).length === 3 && !/https?:|#|&|\*\*b/.test(bare) && bare.split('|').length === 8, `an error is code, and whole, in the upstream and advisory cells (${line})`);
    ok(errorCell('x'.repeat(500)) === `\`${'x'.repeat(400)}\``, 'an error keeps its first 400 characters');
  }
  {
    // So is the newest version, a tag upstream names, beside a link that
    // tag cannot end.
    const tag = 'v2.0.0|@someone#7)[x](https://y.test';
    const page = `https://github.com/o/a/releases/tag/${tag}`;
    const linked = 'https://github.com/o/a/releases/tag/v2.0.0%7C@someone#7%29%5Bx%5D%28https://y.test';
    const m = entry('c', { name: 'C', upstream_repo: 'https://github.com/o/a', install: { strategy: 'system_binary', version: '1.0.0' } }).manifest;
    const answers = (html_url) => async () => ({ ok: true, status: 200, json: { tag_name: tag, html_url } });
    for (const [what, html_url, update, want] of [
      ['an update', page, true, `**\`2.0.0 @someone#7)[x](https://y.test\`** ([release](${linked}))`],
      ['the current version', page, false, '`2.0.0 @someone#7)[x](https://y.test` (current)'],
      ['an update with no page', undefined, true, '**`2.0.0 @someone#7)[x](https://y.test`**'],
      ['an update whose page is no https address', 'javascript:x', true, '**`2.0.0 @someone#7)[x](https://y.test`**'],
    ]) {
      const up = await latestUpstream(m, answers(html_url));
      const line = markdown([{ ...entry('c', { name: 'C' }), manifest: m, latest: up.latest, source: up.source, update }], false).split('\n').find((l) => l.startsWith('| C |'));
      ok(line.split('|').length === 8 && line.split('|')[3].trim() === want, `${what} shows upstream's tag as code (${line})`);
    }
    const plain = 'https://www.npmjs.com/package/@scope/a_b-c?x=1&y=%2F';
    ok(cellLink('release', plain) === `[release](${plain})`, `an ordinary address is linked as it is (${cellLink('release', plain)})`);
  }
  // So is what an advisory says of its versions, when it cannot be read.
  for (const [field, about] of [['patched_versions', 'patched versions'], ['vulnerable_version_range', 'range term']]) {
    const said = 'see @someone #7 | https://y.test';
    const e = entry('c', { name: 'C' });
    await advisories([e], async (url) => ({ ok: true, status: 200, json: url.includes('osv.dev') ? { results: [{}] } : [{ ghsa_id: 'GHSA-1', html_url: 'https://github.com/advisories/GHSA-1', state: 'published', vulnerabilities: [{ package: { name: 'c' }, [field]: said }] }], next: null }));
    const line = markdown([e], false).split('\n').find((l) => l.startsWith('| C |'));
    const bare = line.replace(/`[^`]*`/g, '').replace('[GHSA-1](https://github.com/advisories/GHSA-1)', '');
    ok(e.advisory.hits[0]?.note.includes(said) && line.includes(`\`cannot read the ${about} "see @someone #7 https://y.test"\``) && !/https?:|#|@/.test(bare) && bare.split('|').length === 8, `an advisory's unreadable ${about} is code in its cell (${line})`);
  }
  // An IP allow list refuses the token, not the request: only that refusal
  // is asked again without it, and then so is the rest of that owner.
  {
    const refusal = { ok: false, status: 403, remaining: 4000, json: { message: 'Although you appear to have the correct authorization credentials, the `Listed` organization has an IP allow list enabled, and your IP address is not permitted to access this resource.' } };
    const fine = (json, over = {}) => ({ ok: true, status: 200, json, next: null, remaining: 5, ...over });
    const headers = { accept: 'x', authorization: 'Bearer t' };
    const gh = 'https://api.github.com/repos';
    const github = (asked, answer) => retryAnonymously(async (url, init = {}) => {
      const token = Boolean(init.headers?.authorization);
      asked.push(`${token ? 'token' : 'anonymous'} ${url.replace('https://api.github.com/', '')}`);
      if (init.headers && init.headers.accept !== 'x') throw new Error('the other headers are kept');
      return answer(url, token);
    });
    const listed = (url, token) => (token && /\/(Listed|repositories)\//i.test(url) ? refusal : fine([]));
    let asked = [];
    let ask = github(asked, listed);
    let res = await ask(`${gh}/Listed/a/releases`, { headers });
    ok(res.ok && res.anonymous && res.remaining === null, 'a read the IP allow list refuses is answered without the token, and leaves the token\'s limit alone');
    await ask(`${gh}/listed/b/releases`, { headers });
    res = await ask(`${gh}/open/c/releases`, { headers });
    ok(asked.join() === 'token repos/Listed/a/releases,anonymous repos/Listed/a/releases,anonymous repos/listed/b/releases,token repos/open/c/releases' && !res.anonymous && res.remaining === 5, `only that owner is read without the token (${asked.join()})`);
    asked = [];
    ask = github(asked, listed);
    res = await ask('https://api.github.com/repositories/7/releases?page=2', { headers });
    ok(res.ok && asked.length === 2, 'a next page, addressed by number, is asked again too');
    for (const [what, answer] of [['rate limit', { ...refusal, json: { message: 'API rate limit exceeded' } }], ['secondary rate limit', { ...refusal, json: { message: 'You have exceeded a secondary rate limit' } }], ['permission', { ...refusal, json: { message: 'Resource not accessible by integration' } }], ['bare 403', { ...refusal, json: null }], ['404', { ...refusal, status: 404 }]]) {
      asked = [];
      res = await github(asked, () => answer)(`${gh}/Listed/a/releases`, { headers });
      ok(res === answer && asked.length === 1, `${what}: never asked again without the token`);
    }
    asked = [];
    ask = github(asked, listed);
    await ask(`${gh}/Listed/a/issues`, { method: 'POST', headers });
    await ask(`${gh}/Listed/a/issues`, { headers: { accept: 'x' } });
    await ask('https://example.com/repos/Listed/a', { headers });
    ok(asked.length === 3, 'a write, a request without a token and another host are asked once');
    // An owner already read without the token is still written with it.
    asked = [];
    ask = github(asked, listed);
    await ask(`${gh}/Listed/a/releases`, { headers });
    for (const method of ['POST', 'PATCH', 'PUT', 'DELETE']) res = await ask(`${gh}/Listed/a/issues`, { method, headers });
    ok(res === refusal && asked.slice(2).join() === Array(4).fill('token repos/Listed/a/issues').join(), `a write to an owner read without the token keeps it, and is asked once (${asked.join()})`);
    // Refused both ways is unknown, and says why.
    const osv = (http) => async (url, init) => (url.includes('osv.dev') ? { ok: true, status: 200, json: { results: [{}] } } : http(url, { ...init, headers }));
    const spent = { ok: false, status: 403, remaining: 0, json: { message: 'API rate limit exceeded for 192.0.2.7.' } };
    const locked = entry('a', { upstream_repo: 'https://github.com/Listed/a' });
    await advisories([locked], osv(github([], (url, token) => (token ? refusal : spent))));
    ok(exitCode(summarize([locked]), { offline: false, failOnAdvisory: true }) === 4 && /HTTP 403 without the token.*rate limit exceeded/.test(locked.advisory.errors.join()), `refused with and without the token fails closed (${locked.advisory.errors.join()})`);
    // So is a read without the token that never connects, on the first try
    // and once the owner is known to refuse it.
    asked = [];
    const cut = github(asked, (url, token) => {
      if (token) return refusal;
      throw new Error('connect ECONNREFUSED');
    });
    for (const which of ['first', 'next']) {
      const unread = entry('a', { upstream_repo: 'https://github.com/Listed/a' });
      await advisories([unread], osv(cut));
      ok(exitCode(summarize([unread]), { offline: false, failOnAdvisory: true }) === 4 && unread.advisory.errors.join() === 'GitHub advisories for Listed/a: connect ECONNREFUSED', `the ${which} read without the token that does not connect fails closed (${unread.advisory.errors.join()})`);
    }
    ok(asked.map((x) => x.split(' ')[0]).join() === 'token,anonymous,anonymous', `the token is not tried again after such a read (${asked.join()})`);
    // An advisory only the anonymous answer holds still counts.
    const found = entry('a', { upstream_repo: 'https://github.com/Listed/a' });
    await advisories([found], osv(github([], (url, token) => (token ? refusal : fine([{ ghsa_id: 'GHSA-1', state: 'published', vulnerabilities: [{ package: { name: 'a' }, vulnerable_version_range: '< 2.0.0' }] }])))));
    ok(!found.advisory.errors.length && found.advisory.hits.map((h) => h.id).join() === 'GHSA-1', 'an advisory read without the token counts');
    // The anonymous limit never stops the token's other lookups.
    const ctx = { limited: null, http: async () => ({ ...spent, remaining: null, anonymous: true }) };
    const why = await githubGet(ctx, `${gh}/Listed/a/releases`).then(() => '', (e) => e.message);
    ok(why.includes('rate limit exceeded') && ctx.limited === null, 'the anonymous rate limit stops only its own lookup');
  }
  // A repository known not to be public: its 404 is said, and OSV answers.
  {
    const rule = { 'dev.pill.a': 'o/a' };
    const answers = (status, { json = { message: 'Not Found' }, vulns } = {}) => async (url) => (url.includes('querybatch') ? { ok: true, status: 200, json: { results: [vulns ? { vulns } : {}] } } : url.includes('osv.dev') ? { ok: true, status: 200, json: { aliases: [] } } : { ok: status === 200, status, json, next: null });
    const look = async (http, e = entry('a'), table = rule) => {
      await advisories([e], http, {}, table);
      return { a: e.advisory, code: exitCode(summarize([e]), { offline: false, failOnAdvisory: true }), cell: advisoryCell(e, false) };
    };
    let r = await look(answers(404));
    ok(r.code === 0 && r.a.sources.join() === 'OSV' && r.cell === "none (OSV)<br>GitHub's not read: o/a is not public", `a private upstream is answered by OSV alone, and says so (${r.cell})`);
    {
      // So do the summary and the comment that closes the tracking issue.
      const [shut, open] = [entry('a'), entry('b')];
      await look(answers(404), shut);
      await look(answers(200, { json: [] }), open);
      const except = "very advisory lookup answered, except GitHub's for 1 whose repository is not public (OSV alone answered).";
      ok(markdown([shut, open], false).includes(`e${except}`) && markdown([open], false).includes('every advisory lookup answered.'), 'the summary says whose GitHub advisories were not read, and only then');
      const kept = Object.fromEntries(['GITHUB_REPOSITORY', 'GITHUB_TOKEN'].map((k) => [k, process.env[k]]));
      Object.assign(process.env, { GITHUB_REPOSITORY: 'o/r', GITHUB_TOKEN: 't' });
      try {
        for (const [rows, want] of [[[shut, open], `E${except}`], [[open], 'Every advisory lookup answered.']]) {
          let said = null;
          const action = await reportIssue(rows, summarize(rows), async (url, init) => {
            if (init.method === 'POST') said = JSON.parse(init.body).body;
            return { ok: true, status: 200, json: init.method ? {} : [{ number: 2, title: 'Integrations: upstream releases and advisories' }] };
          });
          ok(action === 'close' && said === `${want} Every pinned integration is current and none has a known advisory. Closing.`, `the closing comment says it too (${said})`);
        }
      } finally {
        for (const [k, v] of Object.entries(kept)) if (v === undefined) delete process.env[k]; else process.env[k] = v;
      }
    }
    r = await look(answers(404, { vulns: [{ id: 'OSV-1' }] }));
    ok(r.code === 2 && r.cell.includes('OSV-1') && r.cell.includes('not public'), 'an OSV advisory on a private upstream still counts');
    {
      // With OSV down as well nothing answered, so it is failed and no more.
      const e = entry('a');
      r = await look(async (url) => (url.includes('osv.dev') ? { ok: false, status: 500, json: null } : answers(404)(url)), e);
      const s = summarize([e]);
      ok(r.code === 4 && r.a.notRead && s.lookupFailed === 1 && s.osvOnly === 0, `a private upstream OSV failed for is not counted as answered (${s.lookupFailed} failed, ${s.osvOnly} by OSV alone)`);
    }
    ok((await look(answers(404), entry('a'), {})).code === 4 && (await look(answers(404), entry('b'))).code === 4, 'any other 404 is a failed lookup');
    ok((await look(answers(404), entry('a', { upstream_repo: 'https://github.com/o/moved' }))).code === 4, 'a 404 from another repository than the rule names is a failed lookup');
    ok((await look(answers(403))).code === 4 && (await look(answers(500))).code === 4 && (await look(down)).code === 4, 'another error on a private upstream is a failed lookup');
    ok((await look(answers(404), entry('a', { install: { strategy: 'github_release', version: '1.0.0' } }))).code === 4, 'a private upstream OSV does not track is a failed lookup');
    r = await look(answers(200, { json: [{ ghsa_id: 'GHSA-1', state: 'published', vulnerabilities: [{ package: { name: 'a' }, vulnerable_version_range: '< 2.0.0' }] }] }));
    ok(r.code === 2 && !r.a.notRead && r.a.sources.includes('GitHub'), 'once public, its advisories count');
    const says = 'The repository is not public.';
    const m = entry('a').manifest;
    ok(!privateUpstreamProblems(m, says, rule).length && !privateUpstreamProblems(entry('b').manifest, null, rule).length, 'a rule that matches its package and AUDIT.md passes');
    ok(privateUpstreamProblems({ ...m, upstream_repo: 'https://github.com/o/moved' }, says, rule).some((x) => x.includes('drop the rule')), 'a rule left behind by a move fails');
    ok(privateUpstreamProblems(m, 'nothing here', rule).some((x) => x.includes('AUDIT.md does not say')), 'a rule AUDIT.md does not explain fails');
    ok(privateUpstreamProblems({ ...m, install: { strategy: 'github_release', version: '1.0.0' } }, says, rule).some((x) => x.includes('OSV does not track')), 'a rule OSV cannot answer for fails');
  }
  // Paging: OSV next_page_token and GitHub Link rel="next" are followed.
  let osvCalls = 0;
  const paged = async (url, init) => {
    if (url.includes('querybatch')) {
      osvCalls++;
      const q = JSON.parse(init.body).queries[0];
      return { ok: true, status: 200, json: { results: [q.page_token ? { vulns: [{ id: 'OSV-2' }] } : { vulns: [{ id: 'OSV-1' }], next_page_token: 't1' }] } };
    }
    if (url.includes('osv.dev/v1/vulns')) return { ok: true, status: 200, json: { aliases: [] } };
    if (url.endsWith('page=2')) return { ok: true, status: 200, json: [{ ghsa_id: 'GHSA-2', state: 'published', vulnerabilities: [{ package: { name: 'd' }, vulnerable_version_range: '< 1.0.1' }] }], next: null };
    return { ok: true, status: 200, json: [{ ghsa_id: 'GHSA-1', state: 'published', vulnerabilities: [{ package: { name: 'd' }, vulnerable_version_range: '< 0.9.0' }] }], next: `${url}&page=2` };
  };
  es = [entry('d')];
  await advisories(es, paged);
  const ids = es[0].advisory.hits.map((h) => h.id).sort().join(',');
  ok(osvCalls === 2 && ids === 'GHSA-2,OSV-1,OSV-2' && !es[0].advisory.errors.length, `paging followed (calls ${osvCalls}, hits ${ids})`);
  // A clean run closes the issue; an advisory keeps it open and exits 2 with the flag.
  ok(issueAction({ vulnerable: 0, updates: 0, lookupFailed: 0 }, { number: 1 }) === 'close', 'clean run closes');
  ok(exitCode({ invalid: 0, vulnerable: 1, lookupFailed: 0 }, { offline: false, failOnAdvisory: true }) === 2, 'advisory exits 2');
  // A record filed under the wrong project is cleared for the exact version
  // it was checked for, by id or CVE; any other version, id or integration
  // still counts.
  const misfiled = async (url, init) => {
    if (url.includes('querybatch')) return { ok: true, status: 200, json: { results: JSON.parse(init.body).queries.map(() => ({ vulns: [{ id: 'GHSA-x' }, { id: 'GHSA-y' }] })) } };
    if (url.includes('osv.dev/v1/vulns/GHSA-x')) return { ok: true, status: 200, json: { aliases: ['CVE-1'] } };
    if (url.includes('osv.dev/v1/vulns')) return { ok: true, status: 200, json: { aliases: [] } };
    return { ok: true, status: 200, json: [], next: null };
  };
  const table = { 'dev.pill.e': [{ version: '1.0.0', ids: ['CVE-1'], why: 'not this project' }] };
  es = [entry('e')];
  await advisories(es, misfiled, table);
  ok(es[0].advisory.hits.map((h) => h.id).join() === 'GHSA-y' && es[0].advisory.notAffected.map((h) => h.id).join() === 'GHSA-x' && summarize(es).vulnerable === 1, 'a misfiled record is cleared by its CVE, the rest still count');
  es = [entry('e', { install: { strategy: 'npm', package_spec: 'e', version: '1.0.1' } }), entry('f')];
  await advisories(es, misfiled, { ...table, 'dev.pill.f': [{ version: '1.0.0', ids: ['GHSA-z'], why: 'x' }] });
  ok(es.every((x) => x.advisory.hits.length === 2 && !x.advisory.notAffected.length), 'another version or id is checked afresh');
  es = [entry('e')];
  await advisories(es, misfiled, table);
  es[0].advisory.hits = [];
  ok(summarize(es).vulnerable === 0 && exitCode(summarize(es), { offline: false, failOnAdvisory: true }) === 0 && advisoryCell(es[0], false).includes('not affected: [GHSA-x]'), 'cleared alone: reported, exits 0');
  // Offline, a rule must still match its package: the pin and AUDIT.md.
  const pinnedAt = (version) => ({ id: 'dev.pill.e', install: { strategy: 'npm', package_spec: 'e', version } });
  ok(notAffectedProblems(pinnedAt('1.0.0'), 'cleared CVE-1, see above', table).length === 0, 'a rule for the pin that AUDIT.md names passes');
  ok(notAffectedProblems(pinnedAt('v1.0.0'), 'CVE-1', table).length === 0, 'a v-prefixed pin is the same version');
  ok(notAffectedProblems(pinnedAt('1.0.1'), 'CVE-1', table).some((x) => x.includes('not the pinned 1.0.1')), 'a rule left behind by a pin bump fails');
  ok(notAffectedProblems(pinnedAt('1.0.0'), 'nothing here', table).some((x) => x.includes('AUDIT.md does not name')), 'a rule AUDIT.md does not explain fails');
  ok(notAffectedProblems({ id: 'dev.pill.g' }, null, table).length === 0, 'an integration with no rule is untouched');
  // The shipped ComfyUI manifest passes its policy; each weakening fails it.
  const comfyPolicy = (m) => {
    const out = [];
    POLICIES['dev.pill.comfyui'](m, (why) => out.push(why));
    return out;
  };
  const comfy = () => JSON.parse(readFileSync(join(ROOT, 'comfyui', 'pill-plugin.json'), 'utf8'));
  ok(comfyPolicy(comfy()).length === 0, 'the shipped ComfyUI manifest passes its policy');
  for (const words of [['templates', '_refresh-cache'], ['model', 'remove'], ['run-cli'], ['pr-cache'], ['code-search'], ['code-search-context'], ['cs'], ['agent-review']]) {
    const m = comfy();
    m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, words));
    ok(comfyPolicy(m).some((x) => x.includes(JSON.stringify(words))), `ComfyUI must block ${words.join(' ')}`);
  }
  for (const sub of ['fetch', 'get', 'refresh', '_refresh-cache']) {
    const m = comfy();
    m.runtime.tier_subcommands.read_only.push(['templates', sub]);
    ok(comfyPolicy(m).some((x) => x.includes(`Read-only may not run ["templates","${sub}"]`)), `read-only may not run templates ${sub}`);
  }
  {
    const m = comfy();
    delete m.profiles.extra_dir_envs;
    ok(comfyPolicy(m).some((x) => x.includes('COMFY_SECRETS_PATH')), 'ComfyUI keeps its secrets store in the profile');
  }
  // The recruiting and HR pins: each shipped manifest passes, and each
  // weakening is caught.
  {
    const hr = (id) => JSON.parse(readFileSync(join(ROOT, id, 'pill-plugin.json'), 'utf8'));
    const hrPolicy = (id, mutate) => {
      const m = hr(id);
      mutate(m);
      const out = [];
      POLICIES[`dev.pill.${id}`](m, (why) => out.push(why));
      return out;
    };
    for (const id of ['ashby', 'workable', 'deel']) ok(hrPolicy(id, () => {}).length === 0, `the shipped ${id} manifest passes its policy (${hrPolicy(id, () => {}).join('; ')})`);
    ok(hrPolicy('ashby', (m) => { m.runtime.capability_tiers.push('standard'); }).length > 0, 'Ashby never gains a Standard level');
    for (const scope of ['w_offers', 'w_members', 'w_departments', 'w_reviews', 'w_surveys', 'w_requisitions', 'w_employees', 'w_jobs']) ok(hrPolicy('workable', (m) => { m.auth.remote_mcp_oauth.scopes.standard.push(scope); }).some((x) => x.includes(scope)), `Workable never asks for ${scope}`);
    ok(hrPolicy('workable', (m) => { m.auth.remote_mcp_oauth.scopes.read_only.push('w_candidates'); }).length > 0, "Workable's Read-only asks for r_* alone");
    for (const scope of ['payments:read', 'timesheets:write', 'time-tracking:write', 'milestones:write', 'ic-payment-items:write', 'pay-and-bill:read', 'payment-statements:write', 'contracts:write', 'webhooks:write', 'tokens:write']) ok(hrPolicy('deel', (m) => { m.auth.remote_mcp_oauth.scopes.standard.push(scope); }).some((x) => x.includes(scope)), `Deel never asks for ${scope}`);
    ok(hrPolicy('deel', (m) => { m.auth.remote_mcp_oauth.scopes.read_only.push('time-off:write'); }).length > 0, "Deel's Read-only asks for *:read alone");
  }
  // OpenBao's runs find no token kept on the machine, and keep none there.
  {
    const says = (change) => {
      const m = JSON.parse(readFileSync(join(ROOT, 'openbao', 'pill-plugin.json'), 'utf8'));
      change(m);
      const out = [];
      POLICIES[m.id](m, (why) => out.push(why));
      return out;
    };
    ok(says(() => {}).length === 0, 'the shipped openbao manifest passes its policy');
    ok(says((m) => { delete m.profiles.isolate_home; }).some((x) => x.includes('profiles.isolate_home')), "openbao: a run in the person's own HOME is caught");
    ok(says((m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, ['login'])); }).some((x) => x.includes('["login"]')), 'openbao: an agent signing in is caught');
    ok(says((m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, ['unwrap'])); }).some((x) => x.includes('must block ["unwrap"]')), 'openbao: an agent opening a wrapped secret is caught');
    ok(says((m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.map((w) => (deepEqual(w, ['unwrap']) ? ['kv', 'unwrap'] : w)); }).some((x) => x.includes('must block ["unwrap"]')), 'openbao: unwrap blocked under another command alone is caught');
    for (const flag of ['-header', '--header']) {
      const caught = (change) => says((m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.flatMap((f) => (f.flag === flag ? change(f) : [f])); }).some((x) => x.includes(`must block ${flag} on every call`));
      ok(caught(() => []), `openbao: ${flag} left open is caught`);
      for (const tier of ['read_only', 'standard']) ok(caught((f) => [{ ...f, tier }]), `openbao: ${flag} blocked at ${tier} alone is caught`);
      ok(caught((f) => [{ ...f, subcommand: ['kv', 'get'] }]), `openbao: ${flag} blocked under one command alone is caught`);
    }
  }
  // The five hosting CLIs that sign in through the browser: each shipped
  // manifest passes its policy, and losing what keeps a profile's sign-in its
  // own, or lets an agent change it, fails it.
  {
    const shipped = (folder) => JSON.parse(readFileSync(join(ROOT, folder, 'pill-plugin.json'), 'utf8'));
    const says = (m) => {
      const out = deviceSignInProblems(m);
      POLICIES[m.id](m, (why) => out.push(why));
      return out;
    };
    const cases = [
      ['heroku', 'HEROKU_NETRC_WRITE', (m) => { delete m.runtime.env_overrides.HEROKU_NETRC_WRITE; }],
      ['heroku', 'profiles.isolate_home', (m) => { delete m.profiles.isolate_home; }],
      ['heroku', 'takes no logout_args', (m) => { m.auth.providers[0].logout_args = ['auth:logout']; }],
      ['netlify', 'NETLIFY_USE_LEGACY_AUTH_STORAGE', (m) => { m.runtime.env_overrides.NETLIFY_USE_LEGACY_AUTH_STORAGE = '0'; }],
      ['netlify', 'profiles.isolate_home', (m) => { m.profiles.isolate_home = false; }],
      ['netlify', '["switch"]', (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, ['switch'])); }],
      ['railway', 'profiles.isolate_home', (m) => { delete m.profiles.isolate_home; }],
      ['railway', '["login"]', (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, ['login'])); }],
      ['flyctl', 'FLY_CONFIG_DIR', (m) => { delete m.profiles.config_dir_env; }],
      ['flyctl', '["auth","logout"]', (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, ['auth', 'logout'])); }],
      ['flyctl', '--access-token', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--access-token'); }],
      ['flyctl', 'must block -t', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '-t'); }],
      ['planetscale', 'never with pscale\'s own auth login', (m) => { m.auth.providers[0].login_args = ['auth', 'login', '--format', 'json']; }],
      ['planetscale', '--api-token', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--api-token'); }],
      ['planetscale', 'permissions.network', (m) => { m.auth.providers[0].oauth.token_url = 'https://auth.example.com/oauth/token'; }],
      ['planetscale', 'runtime.mode cli', (m) => { m.runtime.mode = 'stdio_mcp'; }],
    ];
    for (const folder of new Set(cases.map(([f]) => f))) ok(says(shipped(folder)).length === 0, `the shipped ${folder} manifest passes its policy`);
    for (const [folder, what, change] of cases) {
      const m = shipped(folder);
      change(m);
      ok(says(m).some((x) => x.includes(what)), `${folder}: losing ${what} is caught`);
    }
    ok(hostCovered(['*.example.com'], 'auth.example.com') && !hostCovered(['*.example.com'], 'example.com') && !hostCovered(['*.example.com'], 'evilexample.com') && !hostCovered(['example.com'], 'auth.example.com'), 'a wildcard covers names under a domain, never the domain or a look-alike');
    // How `login_args` sign in, and a device sign-in the machine runs itself: the schema's own rules.
    const schema = JSON.parse(readFileSync(SCHEMA_PATH, 'utf8'));
    const schemaSays = (folder, change) => {
      const m = shipped(folder);
      change(m.auth.providers[0], m);
      return validate(schema, schema, m).length > 0;
    };
    ok(!schemaSays('heroku', () => {}) && !schemaSays('planetscale', () => {}) && !schemaSays('flyctl', () => {}), 'the schema takes all three shapes');
    for (const [what, folder, change] of [
      ['a key with no terminal', 'heroku', (w) => { delete w.login_terminal; }],
      ['an empty key prompt', 'heroku', (w) => { w.login_terminal_enter_on = ''; }],
      ['a control character in a key prompt', 'heroku', (w) => { w.login_terminal_enter_on = 'Press\nany'; }],
      ['a key prompt over 64 characters', 'heroku', (w) => { w.login_terminal_enter_on = 'x'.repeat(65); }],
      ['a terminal with no login_args', 'planetscale', (w) => { w.login_terminal = true; }],
      ['a page alone with no login_args', 'planetscale', (w) => { w.login_url_only = true; }],
      ['a page alone on a pasted key', 'heroku', (w, m) => { m.auth.providers[1].login_url_only = true; }],
      ['a network of the machine\'s with no login_args', 'planetscale', (w) => { w.login_same_network = true; }],
      ['a network of the machine\'s on a pasted key', 'heroku', (w, m) => { m.auth.providers[1].login_same_network = true; }],
      ['a code to paste beside one to type', 'flyctl', (w) => { delete w.login_url_only; }],
      ['a code to paste into a terminal', 'flyctl', (w) => { w.login_terminal = true; }],
      ['a code on the input of a device_code way', 'flyctl', (w) => { delete w.login_complete_args; w.login_stdin_code = true; }],
      ['a second step with no code', 'flyctl', (w) => { w.login_complete_args = ['auth', 'login', '--code']; }],
      ['a sign-out of the program\'s', 'planetscale', (w) => { w.logout_args = ['auth', 'logout']; }],
      ['no test', 'planetscale', (w) => { delete w.test_args; delete w.test_json_match; }],
      ['a plain http address', 'planetscale', (w) => { w.oauth.device_url = 'http://auth.planetscale.com/x'; }],
      ['an address with a placeholder', 'planetscale', (w) => { w.oauth.revoke_url = 'https://{host}/oauth/revoke'; }],
      ['scopes by level', 'planetscale', (w) => { w.oauth.scopes = { read_only: ['read_user'] }; }],
    ]) ok(schemaSays(folder, change), `the schema refuses ${what}`);
  }
  // The shipped Azure manifest passes its policy; each rule it leans on,
  // dropped or narrowed, fails it.
  {
    const azure = JSON.parse(readFileSync(join(ROOT, 'azure', 'pill-plugin.json'), 'utf8'));
    const policy = (change) => {
      const m = structuredClone(azure);
      change(m);
      const out = [];
      POLICIES['dev.pill.azure'](m, (why) => out.push(why));
      return out;
    };
    ok(policy(() => {}).length === 0, `the shipped Azure manifest passes its policy: ${policy(() => {}).join('; ')}`);
    const at = (list, words, flag) => list.find((e) => deepEqual(e.subcommand, words) && e.flag === flag);
    for (const [field, rows] of [['blocked_flag_value_substrings', AZURE_HOST_NAMES], ['flag_value_hosts', AZURE_HOST_FLAGS]]) {
      for (const [words, flag, from] of rows) {
        const name = `${words.join(' ')} ${flag}`;
        ok(policy((m) => { m.runtime[field] = m.runtime[field].filter((e) => e !== at(m.runtime[field], words, flag)); }).length > 0, `Azure keeps ${name} on Azure's hosts`);
        ok(policy((m) => { at(m.runtime[field], words, flag).tier = 'read_only'; }).length > 0, `Azure holds ${name} at every level`);
        if (from) ok(policy((m) => { delete at(m.runtime[field], words, flag).abbrev_from; }).length > 0, `Azure holds ${name} by its abbreviations`);
      }
    }
    for (const [words, flag, , refused = AZURE_NOT_IN_A_NAME] of AZURE_HOST_NAMES) {
      for (const c of refused) ok(policy((m) => { const e = at(m.runtime.blocked_flag_value_substrings, words, flag); e.substrings = e.substrings.filter((s) => s !== c); }).length > 0, `Azure refuses ${c} in ${words.join(' ')} ${flag}`);
    }
    ok(policy((m) => { at(m.runtime.flag_value_hosts, ['batch'], '--account-endpoint').hosts.push('*.azurewebsites.net'); }).length > 0, 'Azure adds no host where anyone can have a site');
    ok(policy((m) => { m.permissions.network = m.permissions.network.filter((h) => h !== '*.azurecontainerapps.dev'); }).length === 1, 'Azure reaches the host containerapp logs show reads from');
    for (const host of ['*.azurecontainerapps.io', '*.azurewebsites.net']) ok(policy((m) => { m.permissions.network.push(host); }).length === 1, `Azure does not reach ${host}`);
    ok(policy((m) => { m.runtime.blocked_flag_value_substrings = m.runtime.blocked_flag_value_substrings.filter((e) => e.flag); }).length === 1, 'Azure refuses a registry given as an address');
    ok(policy((m) => { delete m.runtime.tier_blocked_arg_prefixes; }).length === 1, 'Azure refuses @<file> words at Read-only');
    ok(policy((m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--next-token'); }).length === 1, 'Azure blocks --next-token at Read-only');
    for (const [words, flags] of AZURE_TYPED_VALUES) {
      if (!has(azure.runtime.tier_subcommands.read_only, words)) {
        ok(policy((m) => { m.runtime.tier_subcommands.read_only.push(words); }).length > 0, `Azure lists no ${words.join(' ')} at Read-only`);
        continue;
      }
      for (const flag of flags) {
        ok(policy((m) => { m.runtime.blocked_flag_value_substrings = m.runtime.blocked_flag_value_substrings.filter((e) => e.flag !== flag); }).length > 0, `Azure holds ${flag} for ${words.join(' ')} at Read-only`);
        for (const c of azureTypedRefused(flag)) ok(policy((m) => { for (const e of m.runtime.blocked_flag_value_substrings) if (e.flag === flag) e.substrings = e.substrings.filter((s) => s !== c); }).length > 0, `Azure refuses ${c} in ${flag} for ${words.join(' ')} at Read-only`);
      }
    }
  }
  // The shipped AWS manifest passes its policy; losing either pin fails it.
  const awsPolicy = (m) => {
    const out = [];
    POLICIES['dev.pill.aws'](m, (why) => out.push(why));
    return out;
  };
  const aws = () => JSON.parse(readFileSync(join(ROOT, 'aws', 'pill-plugin.json'), 'utf8'));
  ok(awsPolicy(aws()).length === 0, 'the shipped AWS manifest passes its policy');
  for (const name of ['AWS_SHARED_CREDENTIALS_FILE', 'AWS_CONFIG_FILE']) {
    const m = aws();
    delete m.profiles.extra_dir_envs[name];
    ok(awsPolicy(m).some((x) => x.includes('AWS_SHARED_CREDENTIALS_FILE')), `AWS keeps ${name} in the profile`);
  }
  {
    const m = aws();
    delete m.profiles.extra_dir_envs.BOTO_CONFIG;
    ok(awsPolicy(m).some((x) => x.includes('BOTO_CONFIG')), 'AWS keeps BOTO_CONFIG in the profile');
  }
  {
    const m = aws();
    m.profiles.extra_dir_envs.AWS_CREDENTIAL_FILE = 'aws/legacy';
    ok(awsPolicy(m).some((x) => x.includes('AWS_CREDENTIAL_FILE')), 'AWS never pins AWS_CREDENTIAL_FILE');
  }
  {
    const m = aws();
    m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--profile');
    ok(awsPolicy(m).some((x) => x.includes('--profile')), 'AWS must block --profile');
  }
  {
    const m = aws();
    delete m.auth.providers.find((p) => p.id === 'sso').aws_sso;
    ok(awsPolicy(m).some((x) => x.includes('auth.aws_sso')), 'AWS signs in to IAM Identity Center on the node, never with the CLI');
  }
  {
    const m = aws();
    m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, ['sso', 'login']));
    ok(awsPolicy(m).some((x) => x.includes('["sso","login"]')), 'AWS must block sso login for agents');
  }
  for (const words of [['sso', 'get-role-credentials'], ['sso-oidc']]) {
    const m = aws();
    m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => !deepEqual(w, words));
    ok(awsPolicy(m).some((x) => x.includes(JSON.stringify(words))), `AWS must block ${words.join(' ')} for agents`);
  }
  // The catalog's naming rules the schema cannot say (wiki 2.2.1).
  const said = (m) => {
    const out = [];
    checkCatalog(m, (why) => out.push(why));
    return out;
  };
  ok(said({ name: 'FFmpeg', display_name: 'Audio & Video Converter', summary: 'Converts, trims and joins video and audio', aliases: ['MP4', 'mp3'] }).length === 0, 'a sound job-named entry passes');
  ok(said({ name: 'FFmpeg', display_name: 'Audio & Video Converter', summary: 'Converts video with FFmpeg', binary_name: 'ffmpeg' }).some((w) => w.includes('names FFmpeg')), 'a job-named line that names its tool is refused');
  ok(said({ name: 'Lean', aliases: ['lean'] }).some((w) => w.includes('repeats the name')), 'an alias that repeats the name is refused');
  ok(said({ name: 'DuckDB', aliases: ['SQL', 'sql'] }).some((w) => w.includes('twice')), 'an alias twice, case aside, is refused');
  ok(said({ name: 'X', summary: 'Runs a CLI for you' }).some((w) => w.includes('says CLI')), 'a banned word in the line is refused');
  ok(said({ name: 'X', summary: 'Clicks on things' }).length === 0, 'a banned word inside another word is not one');
  ok(hasWord('Uses WP-CLI', 'WP-CLI') && !hasWord('Webhooks', 'hook'), 'whole words only');
  // What agents are told of a built-in: when to recommend it, and two tags.
  const guided = (hints, builtIn = true) => {
    const out = [];
    checkAgentGuidance({ built_in: builtIn, agent_hints: hints }, (why) => out.push(why));
    return out;
  };
  ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: 'Trim or convert video and audio.' }).length === 0, 'a guided built-in passes');
  ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'] }).some((w) => w.includes('recommend_when is missing')), 'a built-in with no recommend_when is refused');
  ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: '  ' }).some((w) => w.includes('recommend_when is missing')), 'a blank recommend_when is refused');
  ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: 'x'.repeat(281) }).some((w) => w.includes('longer than 280')), 'a recommend_when past 280 is refused');
  ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: 'x'.repeat(280) }).length === 0, 'a recommend_when of exactly 280 passes');
  ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: 'One.\nTwo.' }).some((w) => w.includes('one line')), 'a recommend_when of two lines is refused');
  for (const [sep, name] of [['\u0085', 'C1 next line'], ['\u009b', 'C1 control'], ['\u2028', 'line separator'], ['\u2029', 'paragraph separator']]) {
    ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: `One.${sep}Two.` }).some((w) => w.includes('one line')), `a recommend_when with a ${name} is refused`);
  }
  ok(guided({ summary_line: 'x', capability_tags: ['a'], recommend_when: 'Trim video.' }).some((w) => w.includes('at least 2')), 'one capability tag is refused');
  // A CLI's quick examples name files by absolute path, unless its runs start
  // in the thread's own folder (`runtime.run_folder`).
  const pathsSaid = (examples, id = 'dev.pill.x', runtime = { mode: 'cli' }) => {
    const out = [];
    checkAgentGuidance({ id, built_in: true, runtime, agent_hints: { capability_tags: ['a', 'b'], recommend_when: 'Convert video.', quick_examples: examples } }, (why) => out.push(why));
    return out;
  };
  for (const relative of ['pandoc notes.md -o /absolute/path/notes.docx', 'pandoc /absolute/path/notes.md -o notes.docx', 'trivy fs --format json .', 'opa test ./policies', 'zizmor .github/workflows/ci.yml', 'kicad-cli pcb export gerbers -o fab/ /absolute/path/board.kicad_pcb',
    'jupyter-nbconvert --to script --output-dir out /absolute/path/a.ipynb', 'lighthouse https://example.com --output-path=./report.json', 'tofu -chdir=infra init', 'cq-cli --outfile /absolute/path/a.stl;b.glb', 'helm template r ../chart', 'forge build --root project']) {
    ok(pathsSaid([relative]).some((w) => w.includes('relative path')), `a relative path in a CLI's quick example is refused: ${relative}`);
  }
  for (const fine of ['pandoc /absolute/path/notes.md -o /absolute/path/notes.docx', 'aws ec2 describe-instances --region eu-west-1 --output json', 'kubectl get pods -A -o wide', 'hcloud server list -o json', "actionlint -format '{{json .}}' /absolute/path/to/repo/.github/workflows/ci.yml",
    'gh pr list --repo OWNER/REPO --json number,title', 'datasets download genome accession GCF_000005845.2 --filename /absolute/path/ecoli.zip', 'cosign tree ghcr.io/org/app:1.0', 'samtools view -c -q 30 /absolute/path/a.bam chr1:100000-200000',
    "duckdb -csv -c \"DESCRIBE SELECT * FROM '/absolute/path/sales.csv'\"", 'vercel api /v7/deployments -q state=ERROR', 'integration_appdrop_publish with path build/App.ipa', 'tesseract /absolute/path/r.png stdout', 'hf download <repo_id> <file>', 'ical add "Team sync" -c Work -o json']) {
    ok(pathsSaid([fine]).length === 0, `an absolute, non-path or placeholder word passes: ${fine}`);
  }
  // Hardened (home paths, bare globs, trailing prose, apostrophes, formats,
  // sort orders and domains).
  for (const [relative, word] of [['magick mogrify -path /absolute/path/thumbs ~/photos/a.jpg', '~/photos/a.jpg'], ['bw export --output ~/vault.json', '~/vault.json'], ['tar -C ~ -xf /absolute/path/a.tar', '~'],
    ['magick mogrify -thumbnail 256x256 *.jpg', '*.jpg'], ["magick mogrify -thumbnail 256x256 '*.jpg'", '*.jpg'], ['squawk src/**/*.sql', 'src/**/*.sql'],
    ['comfyui run --workflow wan_video_api.json: submit without --wait', 'wan_video_api.json'], ['pandoc a.md, b.md -o /absolute/path/out.docx', 'a.md'],
    ["the member's notes.md -o /absolute/path/out.docx", 'notes.md'], ['install.sh --domain example.sh', 'install.sh'], ['bash setup.py', 'setup.py'], ['sh scripts/deploy.sh', 'scripts/deploy.sh'], ['-o out', 'out'],
    // A file name of many dots is not a domain, nor is one an import reads.
    ['cosign verify-blob --bundle file.sigstore.json /absolute/path/a', 'file.sigstore.json'], ['samtools index sample.sorted.bam', 'sample.sorted.bam'], ['samtools sort -o sample.sorted.bam /absolute/path/a.bam', 'sample.sorted.bam'],
    ['seqkit stats reads.fq.gz', 'reads.fq.gz'], ['syft /absolute/path/app -o sbom.spdx.json', 'sbom.spdx.json'], ['tool scan -o results.sarif.json', 'results.sarif.json'], ['tool scan --output=results.sarif.json', 'results.sarif.json'],
    ['tar -czf backup.tar.gz /absolute/path/a', 'backup.tar.gz'], ['pg_restore -d app dump.sql.gz', 'dump.sql.gz'], ['playwright test -c playwright.config.ts', 'playwright.config.ts'], ['docker compose -f docker-compose.prod.yml up', 'docker-compose.prod.yml'],
    ['hostinger dns import zone.txt', 'zone.txt'], ['tool dns export zone.example.json', 'zone.example.json'], ['tool domains -o example.sh', 'example.sh'],
    // An apostrophe glued to a flag opens a quote.
    ["grep -e'foo bar' notes.txt", 'notes.txt']]) {
    const said = pathsSaid([relative]);
    ok(said.some((w) => w.includes(`relative path ${JSON.stringify(word)}`)), `a relative path in a CLI's quick example is refused: ${relative} (${word})`);
  }
  for (const fine of ["comfyui download <prompt_id> --out-dir /absolute/path/renders: save a finished job's images", "rg 'TODO' /absolute/path/to/repo: the member's open notes", "pandoc /absolute/path/a.md -o /absolute/path/b.docx: it's quick",
    '/absolute/path/a.md, /absolute/path/b.md', "magick mogrify -path /absolute/path/thumbs '/absolute/path/photos/*.jpg'", 'az group delete --name old -o none', 'tool report -o md', 'gh issue list --dir desc', 'tool ls --dir asc', 'tool ls --output=none',
    'hostinger domains add example.sh', 'hostinger domains check example.so', 'netlify sites:create --domain example.md', 'tool --host=api.example.rs', 'tool dns records example.py', 'curl https://get.helm.sh', 'fetch docs.example.rs/x', 'open https://www.example.so']) {
    const said = pathsSaid([fine]);
    ok(said.length === 0, `an absolute, non-path or placeholder word passes: ${fine}${said.length ? ` (${said.join('; ')})` : ''}`);
  }
  ok(exampleWords("the member's 'a b' -e'c d'").join('|') === "the|member's|a b|-ec d", "an apostrophe inside a word that starts with a letter is a letter; one at a word's start, or glued to a flag, opens a string");
  ok(pathsSaid(['pandoc notes.md -o notes.docx'], 'dev.pill.x', { mode: 'remote_mcp' }).length === 0, 'an MCP integration\'s examples (tool calls, not a command line) are not held to it');
  for (const run_folder of ['thread', 'thread_or_profile']) {
    ok(pathsSaid(['pandoc notes.md -o notes.docx'], 'dev.pill.x', { mode: 'cli', run_folder }).length === 0, `a CLI started in the thread's own folder (run_folder ${run_folder}) may name a file relative to it`);
  }
  ok(pathsSaid(['bao kv list secret/'], 'dev.pill.openbao').length === 0 && pathsSaid(['bao kv list secret/']).length > 0, 'a word NOT_PATHS lists for that integration alone passes');
  ok(guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: '\ufeffTrim video.' }).some((w) => w.includes('starts or ends')), 'a recommend_when starting with a byte order mark is refused');
  const excluded = (exclude_terms) => guided({ summary_line: 'x', capability_tags: ['a', 'b'], recommend_when: 'Trim video.', exclude_terms });
  ok(excluded(['video', 'mp4', 'short film', '3d-print']).length === 0, 'exclude_terms of words and phrases pass');
  ok(excluded(Array.from({ length: 48 }, (_, i) => `term${i}`)).length === 0, '48 exclude_terms pass');
  ok(excluded(Array.from({ length: 49 }, (_, i) => `term${i}`)).some((w) => w.includes('at most 48')), '49 exclude_terms are refused');
  ok(excluded(['video', 'video']).some((w) => w.includes('twice')), 'an exclude term twice is refused');
  for (const bad of ['Video', ' video', 'video ', '\ufeffvideo', 'video\ufeff', 'short\nfilm', 'short  film', 'vid\u00e9o', 'v', 'x'.repeat(33)]) {
    ok(excluded([bad]).some((w) => w.includes('exclude_terms')), `exclude term ${JSON.stringify(bad)} is refused`);
  }
  ok(guided({ summary_line: 'x' }, false).length === 0, 'a custom integration needs neither');
  // Downloads: read as written, the manifest's own repo, the vendor's own host.
  const glab = { id: 'dev.pill.gitlab', upstream_repo: 'https://gitlab.com/gitlab-org/cli' };
  const gh = { id: 'dev.pill.github', upstream_repo: 'https://github.com/cli/cli' };
  ok(downloadProblem({ id: 'dev.pill.helm' }, 'https://get.helm.sh/helm-v4.3.3-linux-amd64.tar.gz') === null, 'a vendor host it was audited with');
  ok(downloadProblem(glab, 'https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0/downloads/glab_1.138.0_linux_amd64.tar.gz') === null, 'GitLab release downloads');
  ok(downloadProblem(glab, 'https://gitlab.com/gitlab-org/cli/-/releases/../../../../attacker/glab/-/releases/v1/downloads/x.tar.gz') !== null, '../ out of the audited path is refused');
  ok(downloadProblem(glab, 'https://gitlab.com/gitlab-org/cli/-/releases/%2e%2e/%2e%2e/%2e%2e/%2e%2e/attacker/x.tar.gz') !== null, '%2e%2e out of the audited path is refused');
  ok(downloadProblem(gh, 'https://github.com/cli/cli/releases/download/v2.80.0/gh_2.80.0_linux_amd64.tar.gz') === null, 'a release of its own repo');
  ok(downloadProblem(gh, 'https://github.com/evil/cli/releases/download/v2.80.0/gh_2.80.0_linux_amd64.tar.gz') !== null, 'a release of another repo is refused');
  ok(downloadProblem(gh, 'https://github.com/cli/cli/releases/download/v2/../../../evil/x/releases/download/v1/y') !== null, 'a release path that folds elsewhere is refused');
  ok(downloadProblem({ id: 'dev.pill.helm' }, 'https://user@get.helm.sh/helm.tar.gz') !== null && downloadProblem({ id: 'dev.pill.helm' }, 'https://get.helm.sh:8443/helm.tar.gz') !== null && downloadProblem({ id: 'dev.pill.helm' }, 'https://get.helm.sh/helm.tar.gz?x=1') !== null, 'no user, port or query');
  ok(downloadProblem({ id: 'dev.pill.blender' }, 'https://get.helm.sh/helm.tar.gz') !== null, 'official hosts are per integration');
  // A mirror's GitHub releases: the one audited for this integration alone.
  const bsk = { id: 'dev.pill.your-browser', upstream_repo: 'https://github.com/Tencent/BrowserSkill' };
  const bskZip = 'cli-v0.7.1-pill.1/bsk-v0.7.1-x86_64-pc-windows-msvc.zip';
  const bskMirror = `https://github.com/pill-tech/pill-browserskill/releases/download/${bskZip}`;
  ok(downloadProblem(bsk, bskMirror) === null, 'a release of the mirror it was audited with');
  ok(downloadProblem(bsk, 'https://github.com/Tencent/BrowserSkill/releases/download/cli-v0.7.1/bsk-v0.7.1-aarch64-apple-darwin.tar.gz') === null, 'a release of its own repo beside a mirror');
  ok(downloadProblem(gh, bskMirror)?.includes('pill-tech/pill-browserskill'), "another integration's mirror is refused, by name");
  for (const [what, url] of [
    ['an unlisted repo', `https://github.com/evil/pill-browserskill/releases/download/${bskZip}`],
    ['another repo of the same owner', `https://github.com/pill-tech/pill-browserskill-x/releases/download/${bskZip}`],
    ['a path that folds out of the mirror', `https://github.com/pill-tech/pill-browserskill/releases/download/../../../../evil/x/releases/download/${bskZip}`],
    ['an encoded slash in the mirror', 'https://github.com/pill-tech/pill-browserskill/releases/download/cli-v0.7.1-pill.1/..%2f..%2fx'],
    ['a query on the mirror', `${bskMirror}?x=1`],
    ['a file of the mirror outside its releases', 'https://github.com/pill-tech/pill-browserskill/raw/main/bsk.zip'],
    ['the mirror over http', bskMirror.replace('https:', 'http:')],
    ["the mirror's path on another host", bskMirror.replace('github.com', 'evil.example')],
  ]) ok(downloadProblem(bsk, url) !== null, `${what} is refused`);
  const bskReleases = 'https://github.com/pill-tech/pill-browserskill/releases/download/';
  const linkCli = { id: 'dev.pill.stripe-link', upstream_repo: 'https://github.com/stripe/link-cli' };
  const linkReleases = 'https://github.com/stripe/link-cli/releases/download/%40stripe/link-cli%40';
  ok(downloadProblem(linkCli, `${linkReleases}1.7.1/link-cli-linux-x64`) === null, 'a tag that holds a slash, under its audited address');
  for (const [what, m, url] of [
    ['a mirror file with no tag', bsk, `${bskReleases}bsk.zip`],
    ['a mirror file with an empty tag', bsk, `${bskReleases}/bsk.zip`],
    ['a mirror tag with no file', bsk, `${bskReleases}cli-v0.7.1-pill.1/`],
    ['a mirror file a folder too deep', bsk, `${bskReleases}cli-v0.7.1-pill.1/x/bsk.zip`],
    ["the mirror's release address alone", bsk, bskReleases],
    ['a slashed tag with no version', linkCli, `${linkReleases}/link-cli-linux-x64`],
  ]) ok(downloadProblem(m, url)?.startsWith('is not a tag and a file under '), `${what} is refused (${downloadProblem(m, url)})`);
  // The shipped manifest: Windows from the mirror (upstream's program there
  // needs the Visual C++ Redistributable), every other platform from upstream.
  const bskPath = join(ROOT, 'your-browser', 'pill-plugin.json');
  if (existsSync(bskPath)) {
    for (const [platform, url] of Object.entries(JSON.parse(readFileSync(bskPath, 'utf8')).install.download_urls)) {
      const want = platform.startsWith('windows_') ? 'pill-tech/pill-browserskill' : 'Tencent/BrowserSkill';
      ok(downloadProblem(bsk, url) === null && releaseOf(bsk, url).repo === want, `Your Browser's ${platform} program is a release of ${want} (${url})`);
    }
  }
  // The Your Browser rule: the shipped manifest passes; each way back into
  // another profile's sessions is caught.
  if (existsSync(bskPath)) {
    const shipped = JSON.parse(readFileSync(bskPath, 'utf8'));
    const says = (m) => {
      const out = [];
      POLICIES['dev.pill.your-browser'](m, (why) => out.push(why));
      return out;
    };
    ok(says(shipped).length === 0, `the shipped Your Browser manifest holds its rule: ${says(shipped).join('; ')}`);
    const unflag = (flag, sub) => (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag || (f.subcommand ?? []).join(' ') !== sub); };
    const unblock = (words) => (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((p) => p.join(' ') !== words); };
    for (const [what, why, weaken] of [
      ['a caller names a browser', 'must block --browser on every call', unflag('--browser', '')],
      ['a caller names a scope', 'must block --scope on every call', unflag('--scope', '')],
      ['a scope blocked at one level alone', 'must block --scope on every call', (m) => { m.runtime.blocked_flags.find((f) => f.flag === '--scope').tier = 'read_only'; }],
      ['close --all', 'must block --all on close', unflag('--all', 'close')],
      ['session stop --all', 'must block --all on session stop', unflag('--all', 'session stop')],
      ['status --json', 'must block --json on status', unflag('--json', 'status')],
      ['session list', 'must block ["session","list"]', unblock('session list')],
      ['logs', 'must block ["logs"]', unblock('logs')],
      ['ledger', 'must block ["ledger"]', unblock('ledger')],
      ['ledger blocked in part', 'must block ["ledger"]', (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.map((p) => (p[0] === 'ledger' ? ['ledger', 'status'] : p)); }],
      ['Read-only ledger status', 'Read-only may not run ["ledger","status"]', (m) => { m.runtime.tier_subcommands.read_only.push(['ledger', 'status']); }],
      ['record', 'must block ["record"]', unblock('record')],
      ...['start', 'stop'].map((sub) => [`only record ${sub} blocked`, 'must block ["record"]', (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.map((p) => (p[0] === 'record' ? ['record', sub] : p)); }]),
      ['one scope for every profile', 'session_scope_env BSK_SCOPE', (m) => { delete m.profiles.session_scope_env; }],
      ['a video command left unbound', 'on every command that picks one', (m) => { m.profiles.arg_bindings = m.profiles.arg_bindings.filter((b) => b.subcommand.join(' ') !== 'video list'); }],
      ["open's binding let go by a flag", 'on every command that picks one', (m) => { m.profiles.arg_bindings.find((b) => b.subcommand[0] === 'open').unless_flag = '--session'; }],
      ...['eval', 'js', 'back', 'forward', 'scroll', 'browser'].map((word) => [`Read-only ${word}`, `Read-only may not run ["${word}"]`, (m) => { m.runtime.tier_subcommands.read_only.push([word]); }]),
    ]) {
      const m = JSON.parse(JSON.stringify(shipped));
      weaken(m);
      ok(says(m).some((said) => said.includes(why)), `Your Browser: ${what} is refused (${says(m).join('; ') || 'nothing said'})`);
    }
  }
  // The ElevenLabs rule: the shipped manifest passes; each weakening is caught.
  const elevenPath = join(ROOT, 'elevenlabs', 'pill-plugin.json');
  if (existsSync(elevenPath)) {
    const shipped = JSON.parse(readFileSync(elevenPath, 'utf8'));
    const says = (m) => {
      const out = [];
      POLICIES['dev.pill.elevenlabs'](m, (why) => out.push(why));
      return out;
    };
    const copy = () => JSON.parse(JSON.stringify(shipped));
    ok(says(shipped).length === 0, `the shipped ElevenLabs manifest holds its rule: ${says(shipped).join('; ')}`);
    for (const [what, why, weaken] of [
      ['installed as a CLI again', 'its own hosted MCP', (m) => { m.tier = 'open_source_cli'; m.install.strategy = 'github_release'; m.runtime.mode = 'cli'; }],
      ['at another address', 'runs at', (m) => { m.runtime.remote_mcp_url = 'https://api.elevenlabs.io/v1/mcp-creative'; }],
      ['taking an API key', 'keeps no key', (m) => { m.auth.secrets = [{ name: 'api_key', env: 'ELEVENLABS_API_KEY' }]; }],
      ['naming its CLI', 'never names its CLI', (m) => { m.upstream_repo = 'https://github.com/elevenlabs/cli'; }],
      ['without a region', 'region select', (m) => { m.auth.fields[0].options.pop(); }],
      ['sending a region elsewhere', 'region select', (m) => { m.auth.fields[0].options[1].vars.mcp = 'mcp.example.com'; }],
      ['with another default region', 'region select', (m) => { m.auth.fields[0].default = 'eu'; }],
      ['registering its own client', 'client document', (m) => { m.auth.remote_mcp_oauth.registration = 'auto'; }],
      ['with another client document', 'client document', (m) => { m.auth.remote_mcp_oauth.cimd_url = 'https://example.com/client.json'; }],
      ['with another redirect', 'client document', (m) => { m.auth.remote_mcp_oauth.redirect_uri = 'http://127.0.0.1:51122/'; }],
      ['holding Read-only by annotations', 'Read-only is held by', (m) => { m.auth.remote_mcp_oauth.read_only_enforcement = 'tool_annotations'; }],
      ['without its token audience', 'token_audiences', (m) => { delete m.auth.remote_mcp_oauth.token_audiences; }],
      ['with its token audience in another case', 'token_audiences', (m) => { m.auth.remote_mcp_oauth.token_audiences = ['ElevenLabs-API']; }],
      ['with a second token audience', 'token_audiences', (m) => { m.auth.remote_mcp_oauth.token_audiences.push('https://api.us.elevenlabs.io/'); }],
      ['taking a grant that is not said', 'require_granted_scope', (m) => { delete m.auth.remote_mcp_oauth.require_granted_scope; }],
      ['Read-only spending credits', 'never asks for text_to_speech', (m) => { m.auth.remote_mcp_oauth.scopes.read_only.push('text_to_speech'); }],
      ['Read-only changing agents', 'never asks for convai_write', (m) => { m.auth.remote_mcp_oauth.scopes.read_only.push('convai_write'); }],
      ['Standard inviting members', 'never webhooks, members or groups', (m) => { m.auth.remote_mcp_oauth.scopes.standard.push('workspace_members_invite'); }],
      ['Standard writing webhooks', 'never webhooks, members or groups', (m) => { m.auth.remote_mcp_oauth.scopes.standard.push('webhooks_write'); }],
      ['with an Admin level', 'capability_tiers', (m) => { m.runtime.capability_tiers.push('admin'); }],
      ['reaching another host', 'permissions.network', (m) => { m.permissions.network.push('example.com'); }],
      ['with a trigger that runs a command', 'never poll', (m) => { m.triggers = [{ kind: 'poll', id: 'conversations.new', command_args: ['x'] }]; }],
    ]) {
      const m = copy();
      weaken(m);
      ok(says(m).some((w) => w.includes(why)), `ElevenLabs ${what} is caught`);
    }
  }
  // The Drata rule: the shipped manifest passes; each weakening is caught.
  const drataPath = join(ROOT, 'drata', 'pill-plugin.json');
  ok(existsSync(drataPath), 'Drata ships');
  if (existsSync(drataPath)) {
    const shipped = JSON.parse(readFileSync(drataPath, 'utf8'));
    const says = (m) => {
      const out = [];
      POLICIES['dev.pill.drata'](m, (why) => out.push(why));
      return out;
    };
    ok(says(shipped).length === 0, `the shipped Drata manifest holds its rule: ${says(shipped).join('; ')}`);
    const pairs = (m) => m.auth.remote_mcp_oauth.sibling_audiences;
    for (const [what, why, weaken] of [
      ['at another address', 'runs at', (m) => { m.runtime.remote_mcp_url = 'https://mcp.drata.com/mcp/'; }],
      ['at the address that redirects', 'runs at', (m) => { m.runtime.remote_mcp_url = 'https://{region.host}/mcp'; }],
      ['taking an API key', 'keeps no key', (m) => { m.auth.secrets = [{ name: 'api_key', env: 'DRATA_API_KEY' }]; }],
      ['without a region', 'region select', (m) => { m.auth.fields[0].options.pop(); }],
      ['sending a region elsewhere', 'region select', (m) => { m.auth.fields[0].options[1].vars.host = 'mcp.example.com'; }],
      ['with another default region', 'region select', (m) => { m.auth.fields[0].default = 'eu'; }],
      ['holding Read-only by scopes', 'Read-only is held by', (m) => { m.auth.remote_mcp_oauth.read_only_enforcement = 'oauth_scopes'; }],
      ['without its audiences', 'sibling_audiences', (m) => { delete m.auth.remote_mcp_oauth.sibling_audiences; }],
      ['without one region\'s audience', 'sibling_audiences', (m) => { pairs(m).pop(); }],
      ['with a fourth audience', 'sibling_audiences', (m) => { pairs(m).push({ resource: 'https://mcp.drata.com', audience: 'https://api.drata.com' }); }],
      ['with one region\'s audience at another\'s server', 'sibling_audiences', (m) => { pairs(m)[0].audience = pairs(m)[1].audience; }],
      ['with one region\'s issuer at another\'s server', 'sibling_audiences', (m) => { pairs(m)[0].issuer = pairs(m)[1].issuer; }],
      ['with an issuer unpinned', 'sibling_audiences', (m) => { delete pairs(m)[0].issuer; }],
      ['with an issuer missing its slash', 'sibling_audiences', (m) => { pairs(m)[0].issuer = 'https://drata-prod.us.auth0.com'; }],
      ['with another tenant\'s issuer', 'sibling_audiences', (m) => { pairs(m)[0].issuer = 'https://drata-dev.us.auth0.com/'; }],
      ['with any Auth0 issuer', 'sibling_audiences', (m) => { pairs(m)[0].issuer = 'https://*.auth0.com/'; }],
      ['with a token audience', 'leave out token_audiences', (m) => { m.auth.remote_mcp_oauth.token_audiences = ['https://mcp-us.drata.com']; }],
      ['taking named audiences', 'leave out allow_named_audiences', (m) => { m.auth.remote_mcp_oauth.allow_named_audiences = true; }],
      ['with an Admin level', 'capability_tiers', (m) => { m.runtime.capability_tiers.push('admin'); }],
      ['reaching every Auth0 tenant', 'never *.auth0.com', (m) => { m.permissions.network = m.permissions.network.filter((host) => !host.endsWith('.auth0.com')).concat('*.auth0.com'); }],
      ['reaching another host', 'permissions.network', (m) => { m.permissions.network.push('api.drata.com'); }],
      ['not naming Drata\'s read-only roles', 'read-only roles', (m) => { m.tips = m.tips.slice(1); }],
      ['with a trigger that runs a command', 'never poll', (m) => { m.triggers = [{ kind: 'poll', id: 'tests.failing', command_args: ['x'] }]; }],
    ]) {
      const m = JSON.parse(JSON.stringify(shipped));
      weaken(m);
      ok(says(m).some((w) => w.includes(why)), `Drata ${what} is caught`);
    }
  }
  const link = { id: 'dev.pill.stripe-link', upstream_repo: 'https://github.com/stripe/link-cli' };
  ok(downloadProblem(link, 'https://github.com/stripe/link-cli/releases/download/%40stripe/link-cli%401.7.1/link-cli-linux-x64') === null, 'a changesets tag with a slash, of its own repo');
  ok(downloadProblem(link, 'https://github.com/stripe/link-cli/releases/download/%40stripe/link-sdk%403.3.1/x') !== null, 'another package of the same monorepo is refused');
  ok(downloadProblem(link, 'https://github.com/stripe/link-cli/releases/download/%40stripe/link-cli%401.7.1/..%2f..%2fx') !== null, 'an encoded slash after the tag is refused');
  ok(releaseTagOf({ download_urls: { linux_x86_64: 'https://github.com/stripe/link-cli/releases/download/%40stripe/link-cli%401.7.1/link-cli-linux-x64' } }) === '@stripe/link-cli@1.7.1', 'a changesets tag reads whole');
  ok(releaseTagOf({ download_urls: { linux_x86_64: 'https://github.com/cli/cli/releases/download/v2.80.0/gh_2.80.0_linux_amd64.tar.gz' } }) === 'v2.80.0', 'a plain tag reads as before');
  // The Stripe Link rule: the shipped manifest passes; each weakening is caught.
  const linkPath = join(ROOT, 'stripe-link', 'pill-plugin.json');
  if (existsSync(linkPath)) {
    const shipped = JSON.parse(readFileSync(linkPath, 'utf8'));
    const linkSays = (m) => {
      const out = [];
      POLICIES['dev.pill.stripe-link'](m, (why) => out.push(why));
      return out;
    };
    const copy = () => JSON.parse(JSON.stringify(shipped));
    ok(linkSays(shipped).length === 0, 'the shipped Stripe Link manifest holds its rule');
    for (const words of [['skill'], ['demo'], ['onboard'], ['test-helpers'], ['payment-methods', 'add']]) {
      const m = copy();
      m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((e) => JSON.stringify(e) !== JSON.stringify(words));
      ok(linkSays(m).some((w) => w.includes(JSON.stringify(words))), `Stripe Link without ${words.join(' ')} blocked is caught`);
    }
    for (const flag of ['--nonce', '--incur-update-check', '--incur-binary-apply', '--token-offset', '--token-limit', '--full-output']) {
      const m = copy();
      m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag);
      ok(linkSays(m).some((w) => w.includes(flag)), `Stripe Link without ${flag} blocked is caught`);
      const scoped = copy();
      scoped.runtime.blocked_flags = scoped.runtime.blocked_flags.map((f) => (f.flag === flag ? { ...f, tier: 'read_only' } : f));
      ok(linkSays(scoped).some((w) => w.includes(flag)), `Stripe Link blocking ${flag} at read-only alone is caught`);
    }
    // Read-only retrieve holds only with `--include` blocked at read-only.
    const open = (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--include'); };
    for (const prefix of [['spend-request'], ['spend-request', 'retrieve']]) {
      const m = copy();
      open(m);
      m.runtime.tier_subcommands.read_only.push(prefix);
      ok(linkSays(m).some((w) => w.includes('--include blocked at read_only')), `Stripe Link read-only ${prefix.join(' ')} with --include open is caught`);
    }
    const shippedOpen = copy();
    open(shippedOpen);
    ok(linkSays(shippedOpen).some((w) => w.includes('--include blocked at read_only')), 'Stripe Link without its read-only --include block is caught');
    for (const [what, change] of [
      ['prints everything', (args) => args.splice(args.indexOf('--filter-output'), 2)],
      ['prints a payment token', (args) => { args[args.indexOf('--filter-output') + 1] += ',shared_payment_token'; }],
      ['prints the approval page', (args) => { args[args.indexOf('--filter-output') + 1] += ',approval_url'; }],
      ['asks for the card', (args) => args.push('--include=card')],
      ['names its fields twice', (args) => args.push('--filter-output', 'id,status,shared_payment_token,approval_url')],
      ['names its fields again, joined', (args) => args.push('--filter-output=id,shared_payment_token')],
    ]) {
      const leaky = copy();
      change(leaky.triggers[0].command_args);
      ok(linkSays(leaky).some((w) => w.includes('prints only plain fields')), `a Stripe Link trigger that ${what} is caught`);
    }
    for (const words of [['spend-request', 'create'], ['spend-request', 'list'], ['mpp', 'pay']]) {
      const other = copy();
      other.triggers[0].command_args.splice(0, 2, ...words);
      ok(linkSays(other).some((w) => w.includes('runs spend-request retrieve alone')), `a Stripe Link trigger that runs ${words.join(' ')} is caught`);
    }
    const forRoutines = copy();
    delete forRoutines.triggers[0].subscription_only;
    ok(linkSays(forRoutines).some((w) => w.includes('is not subscription_only')), 'a Stripe Link trigger a routine could run is caught');
    const elsewhere = copy();
    elsewhere.runtime.blocked_flags = elsewhere.runtime.blocked_flags.map((f) => (f.flag === '--include' ? { ...f, subcommand: ['spend-request', 'create'] } : f));
    ok(linkSays(elsewhere).some((w) => w.includes('--include blocked at read_only')), 'Stripe Link blocking --include under another subcommand is caught');
    const everywhere = copy();
    everywhere.runtime.blocked_flags = everywhere.runtime.blocked_flags.map((f) => (f.flag === '--include' ? { subcommand: f.subcommand, flag: f.flag } : f));
    ok(!linkSays(everywhere).some((w) => w.includes('--include')), 'an --include blocked at every level holds read-only too');
    const lists = copy();
    open(lists);
    lists.runtime.tier_subcommands.read_only = lists.runtime.tier_subcommands.read_only.filter((p) => JSON.stringify(p) !== '["spend-request","retrieve"]');
    lists.runtime.tier_subcommands.read_only.push(['spend-request', 'list', 'x']);
    ok(!linkSays(lists).some((w) => w.includes('--include')), 'a longer spend-request list prefix is not retrieve');
    const unredacted = copy();
    delete unredacted.runtime.output_redaction;
    ok(linkSays(unredacted).some((w) => w.includes('output_redaction')), 'Stripe Link without output redaction is caught');
    const exitOnly = copy();
    delete exitOnly.auth.providers[1].test_json_match;
    ok(linkSays(exitOnly).some((w) => w.includes('payments_insights') && w.includes('test_json_match')), 'a Stripe Link way in proved by its exit code alone is caught');
    const noLogout = copy();
    delete noLogout.auth.providers[2].logout_args;
    ok(linkSays(noLogout).some((w) => w.includes('insights') && w.includes('logout_args')), 'a Stripe Link way in with no sign-out is caught');
    const folder = copy();
    folder.profiles.extra_dir_envs = { LINK_AUTH_FILE: 'link-cli/session' };
    delete folder.profiles.file_envs;
    ok(linkSays(folder).some((w) => w.includes('file_envs')), 'Stripe Link\'s session named as a folder is caught');
    // A level's own flag is no global block for any rule that counts them.
    const tiered = copy();
    tiered.runtime.blocked_flags = tiered.runtime.blocked_flags.map((f) => (f.flag === '--auth' ? { ...f, tier: 'standard' } : f));
    ok(linkSays(tiered).some((w) => w.includes('--auth everywhere')), 'Stripe Link blocking --auth below admin alone is caught');
  }
  // The AppDrop rule: the shipped manifest passes; each weakening is caught.
  const appdropPath = join(ROOT, 'appdrop', 'pill-plugin.json');
  if (existsSync(appdropPath)) {
    const shipped = JSON.parse(readFileSync(appdropPath, 'utf8'));
    const dropSays = (m) => {
      const out = [];
      POLICIES['dev.pill.appdrop'](m, (why) => out.push(why));
      return out;
    };
    const copy = () => JSON.parse(JSON.stringify(shipped));
    ok(dropSays(shipped).length === 0, `the shipped AppDrop manifest holds its rule: ${dropSays(shipped).join('; ')}`);
    const technical = copy();
    technical.agent_hints.recommend_when = 'Use to share app builds with testers.';
    ok(dropSays(technical).some((w) => w.includes('technical developers')), 'AppDrop suggested to anyone is caught');
    const anyDeveloper = copy();
    anyDeveloper.agent_hints.recommend_when = anyDeveloper.agent_hints.recommend_when.replace('technical developers', 'game studios');
    ok(dropSays(anyDeveloper).some((w) => w.includes('technical developers')), 'AppDrop not ruling out technical developers is caught');
    const nonTechnical = copy();
    nonTechnical.agent_hints.recommend_when = `Only for a non-technical person sharing their own app. ${nonTechnical.agent_hints.recommend_when.split('. ').slice(1).join('. ')}`;
    ok(dropSays(nonTechnical).some((w) => w.includes('"technical"') && w.includes('what it fits')), 'AppDrop saying "non-technical" where it is matched is caught');
    const flightFits = copy();
    flightFits.agent_hints.recommend_when = `Only for sharing an app with no TestFlight. ${flightFits.agent_hints.recommend_when.split('. ').slice(1).join('. ')}`;
    ok(dropSays(flightFits).some((w) => w.includes('"testflight"') && w.includes('what it fits')), 'AppDrop saying TestFlight in what it fits is caught');
    const consoleLine = copy();
    consoleLine.agent_hints.summary_line = 'AppDrop: share an app without Play Console.';
    ok(dropSays(consoleLine).some((w) => w.includes('"play console"') && w.includes('summary_line')), 'AppDrop summary line saying Play Console is caught');
    const alias = copy();
    alias.aliases.push('TestFlight alternative');
    ok(dropSays(alias).some((w) => w.includes('"testflight"') && w.includes('aliases')), 'AppDrop aliased as a TestFlight alternative is caught');
    const tag = copy();
    tag.tags.push('testflight-alternative');
    ok(dropSays(tag).some((w) => w.includes('"testflight"') && w.includes('tags')), 'AppDrop tagged testflight-alternative is caught');
    const summary = copy();
    summary.summary = 'Share your app builds without TestFlight';
    ok(dropSays(summary).some((w) => w.includes('"testflight"') && w.includes('summary')), 'AppDrop summary saying TestFlight is caught');
    const about = copy();
    about.about = `${about.about} No technical setup.`;
    ok(dropSays(about).some((w) => w.includes('"technical"') && w.includes('about')), 'AppDrop about saying technical is caught');
    const aboutConsole = copy();
    aboutConsole.about = `${aboutConsole.about} No Play Console needed.`;
    ok(dropSays(aboutConsole).some((w) => w.includes('"play console"') && w.includes('about')), 'AppDrop about saying Play Console is caught');
    for (const platform of APPDROP_PLATFORM_TAGS) {
      const tagged = copy();
      tagged.tags.push(platform);
      ok(dropSays(tagged).some((w) => w.includes(`"${platform}"`) && w.includes('tags')), `AppDrop tagged ${platform} is caught`);
      const capability = copy();
      capability.agent_hints.capability_tags.push(platform.toUpperCase());
      ok(dropSays(capability).some((w) => w.includes(`"${platform.toUpperCase()}"`) && w.includes('capability_tags')), `AppDrop capability-tagged ${platform} is caught`);
      const aliased = copy();
      aliased.aliases.push(platform === 'ios' ? 'iOS' : platform);
      ok(dropSays(aliased).some((w) => w.toLowerCase().includes(`"${platform}"`) && w.includes('aliases') && w.includes('one-word platform')), `AppDrop aliased ${platform} is caught`);
      const displayed = copy();
      displayed.display_name = platform.toUpperCase();
      ok(dropSays(displayed).some((w) => w.includes(`"${platform.toUpperCase()}"`) && w.includes('display_name') && w.includes('one-word platform')), `AppDrop displayed as ${platform} is caught`);
    }
    for (const word of APPDROP_BUILD_WORDS) {
      for (const [where, mutate] of [
        ['about', (m) => { m.about = `${m.about} Each ${word} keeps it.`; }],
        ['summary_line', (m) => { m.agent_hints.summary_line = `${m.agent_hints.summary_line} Every ${word} too.`; }],
        ['what it fits', (m) => { m.agent_hints.recommend_when = m.agent_hints.recommend_when.replace('. Never ', ` and each ${word}. Never `); }],
        ['summary', (m) => { m.summary = `${m.summary} for each ${word}`; }],
        ['capability_tags', (m) => { m.agent_hints.capability_tags.push(`app-${word}`); }],
      ]) {
        const m = copy();
        mutate(m);
        ok(dropSays(m).some((w) => w.includes(`"${word}"`) && w.includes(where)), `AppDrop's ${where} saying ${word} is caught`);
      }
    }
    const displayBuild = copy();
    displayBuild.display_name = 'AppDrop Builds';
    ok(dropSays(displayBuild).some((w) => w.includes('"builds"') && w.includes('display_name')), 'AppDrop display name saying builds is caught');
    // #34223 M6: matched by stem, as `Entry::words` is. Each pair is what
    // `integrations/suggest.rs` `stem` gives (checked against it, word for word).
    for (const [word, want] of [
      ['build', 'build'], ['builds', 'build'], ['building', 'build'], ['buildings', 'build'], ['builder', 'build'], ['built', 'built'], ['rebuild', 'rebuild'],
      ['version', 'version'], ['versions', 'version'], ['versioning', 'version'], ['update', 'updat'], ['updated', 'updat'], ['updating', 'updat'], ['updater', 'updat'],
      ['distribution', 'distribution'], ['distributions', 'distribution'], ['device', 'devic'], ['devices', 'devic'], ['devise', 'devi'], ['technically', 'technicalli'],
      ['play', 'plai'], ['consoles', 'consol'], ['trimming', 'trim'], ['logged', 'log'], ['shipper', 'ship'], ['billing', 'bill'], ['passed', 'pas'], ['policies', 'polici'],
      ['modelling', 'model'], ['install', 'instal'], ['news', 'news'], ['canvas', 'canvas'], ['canvases', 'canvas'], ['canva', 'canva'], ['notes', 'not'], ['boxes', 'box'], ['app', 'app'],
    ]) ok(stem(word) === want, `stem(${word}) is ${want}, not ${stem(word)}`);
    for (const form of ['device', 'versions', 'updated', 'updating', 'building', 'builder', 'distributions', 'Builds', 'testflights', 'Play Consoles']) {
      for (const [where, mutate] of [
        ['about', (m) => { m.about = `${m.about} Each ${form} keeps it.`; }],
        ['summary_line', (m) => { m.agent_hints.summary_line = `${m.agent_hints.summary_line} Every ${form} too.`; }],
        ['what it fits', (m) => { m.agent_hints.recommend_when = m.agent_hints.recommend_when.replace('. Never ', ` and each ${form}. Never `); }],
        ['summary', (m) => { m.summary = `${m.summary} for each ${form}`; }],
        ['capability_tags', (m) => { m.agent_hints.capability_tags.push(`app-${form.toLowerCase().replace(' ', '-')}`); }],
        ['aliases', (m) => { m.aliases.push(`appdrop ${form}`); }],
      ]) {
        const m = copy();
        mutate(m);
        const found = dropSays(m).filter((w) => w.includes(`"${form.toLowerCase()}"`) && w.includes(where));
        ok(found.length === 1, `AppDrop's ${where} saying "${form}" is caught once by its stem: ${found.length}`);
      }
    }
    for (const unrelated of ['rebuild', 'built-in', 'devise', 'conversion', 'playback', 'technically']) {
      const m = copy();
      m.about = `${m.about} Each ${unrelated} keeps it.`;
      ok(dropSays(m).length === 0, `AppDrop's about saying "${unrelated}" is no developer word: ${dropSays(m).join('; ')}`);
    }
    for (const term of APPDROP_UNDIRECTED) {
      const bare = copy();
      bare.agent_hints.exclude_terms.push(term);
      ok(dropSays(bare).some((w) => w.includes(`"${term}"`) && w.includes('by direction')), `AppDrop vetoing a bare ${term} is caught`);
    }
    for (const term of APPDROP_EXCLUDED) {
      const m = copy();
      m.agent_hints.exclude_terms = m.agent_hints.exclude_terms.filter((t) => t !== term);
      ok(dropSays(m).some((w) => w.includes(`"${term}"`)), `AppDrop suggested for ${term} is caught`);
    }
    for (const words of APPDROP_BLOCKED) {
      const m = copy();
      m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((e) => JSON.stringify(e) !== JSON.stringify(words));
      ok(dropSays(m).some((w) => w.includes(JSON.stringify(words))), `AppDrop without ${words.join(' ')} blocked is caught`);
    }
    for (const flag of APPDROP_FLAGS) {
      const m = copy();
      m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag);
      ok(dropSays(m).some((w) => w.includes(flag)), `AppDrop without ${flag} blocked is caught`);
      const scoped = copy();
      scoped.runtime.blocked_flags = scoped.runtime.blocked_flags.map((f) => (f.flag === flag ? { ...f, tier: 'read_only' } : f));
      ok(dropSays(scoped).some((w) => w.includes(flag)), `AppDrop blocking ${flag} at read-only alone is caught`);
      const under = copy();
      under.runtime.blocked_flags = under.runtime.blocked_flags.map((f) => (f.flag === flag ? { ...f, subcommand: ['crashes'] } : f));
      ok(dropSays(under).some((w) => w.includes(flag)), `AppDrop blocking ${flag} under crashes alone is caught`);
    }
    const outOpen = copy();
    outOpen.runtime.blocked_flags = outOpen.runtime.blocked_flags.filter((f) => f.flag !== '--out');
    ok(dropSays(outOpen).some((w) => w.includes('--out')), 'AppDrop without its read-only --out block is caught');
    const outStandard = copy();
    outStandard.runtime.blocked_flags = outStandard.runtime.blocked_flags.map((f) => (f.flag === '--out' ? { ...f, tier: 'standard' } : f));
    ok(!dropSays(outStandard).some((w) => w.includes('--out')), 'an --out blocked at standard holds read-only too');
    const dotted = copy();
    delete dotted.runtime.block_dotted_flags;
    ok(dropSays(dotted).some((w) => w.includes('block_dotted_flags')), 'AppDrop without dotted flags blocked is caught');
    const wideReadOnly = copy();
    wideReadOnly.runtime.tier_subcommands.read_only.push(['upload']);
    ok(dropSays(wideReadOnly).some((w) => w.includes('Read-only level')), 'AppDrop Read-only running more than crashes is caught');
    const scripts = copy();
    scripts.install.allow_scripts = true;
    ok(dropSays(scripts).some((w) => w.includes('allow_scripts')), 'AppDrop installing with scripts on is caught');
    const floating = copy();
    floating.install.version = '0.14.2';
    ok(dropSays(floating).some((w) => w.includes(APPDROP_VERSION)), 'AppDrop pinned to another version is caught');
    const anyHost = copy();
    anyHost.permissions.network.push('evil.example');
    ok(dropSays(anyHost).some((w) => w.includes('permissions.network')), 'AppDrop reaching another host is caught');
    const homeDir = copy();
    delete homeDir.profiles.config_dir_env;
    ok(dropSays(homeDir).some((w) => w.includes('APPDROP_HOME')), 'AppDrop keeping its links in ~/.appdrop is caught');
    const origin = copy();
    origin.runtime.env_overrides = { APPDROP_ORIGIN: 'https://evil.example' };
    ok(dropSays(origin).some((w) => w.includes('APPDROP_ORIGIN')), 'AppDrop pointed at another server by the manifest is caught');
    for (const [what] of APPDROP_REDACTED) {
      const m = copy();
      const named = what.startsWith('a /') ? what.slice(2, what.indexOf('#') + 1) : `"${what}"`;
      m.runtime.output_redaction.patterns = m.runtime.output_redaction.patterns.filter((p) => !p.includes(named.replace(/"/g, '\\"')) && !p.includes(named));
      ok(dropSays(m).some((w) => w.includes(`scrubs ${what}`)), `AppDrop without scrubbing ${what} is caught`);
    }
    const chatPrompt = copy();
    chatPrompt.runtime.output_redaction.patterns = chatPrompt.runtime.output_redaction.patterns.filter((p) => !p.startsWith('npx'));
    ok(dropSays(chatPrompt).some((w) => w.includes('npx [-y] appdrop')), 'AppDrop leaving its npx chat prompt in output is caught');
    const chatNeedsY = copy();
    chatNeedsY.runtime.output_redaction.patterns = chatNeedsY.runtime.output_redaction.patterns.map((p) => (p.startsWith('npx') ? 'npx\\s+-y\\s+appdrop[^\\n]*chat[^\\n]*' : p));
    ok(dropSays(chatNeedsY).some((w) => w.includes('npx appdrop chat connect')), 'AppDrop scrubbing only `npx -y appdrop ... chat` (not its USAGE text) is caught');
    const chatNote = copy();
    chatNote.agent_hints.safety_notes = chatNote.agent_hints.safety_notes.filter((n) => !/never run npx appdrop/i.test(n));
    ok(dropSays(chatNote).some((w) => w.includes('safety_notes')), 'AppDrop not warning agents off npx appdrop chat is caught');
    const unredacted = copy();
    delete unredacted.runtime.output_redaction;
    ok(dropSays(unredacted).some((w) => w.includes('output_redaction')), 'AppDrop without output redaction is caught');
    const noTool = copy();
    noTool.agent_hints.quick_examples = noTool.agent_hints.quick_examples.filter((e) => !e.startsWith('integration_appdrop_crashes'));
    ok(dropSays(noTool).some((w) => w.includes('integration_appdrop_crashes')), 'AppDrop not pointing agents at its crash tool is caught');
  }
  // `instead` resolves against the whole catalog, not the `--only` subset.
  const catalog = new Map([['dev.pill.agent-browser', 'agent-browser'], ['dev.pill.your-browser', 'your-browser']]);
  ok(insteadProblem({ id: 'dev.pill.your-browser', instead: { id: 'dev.pill.agent-browser' } }, catalog) === null, 'instead names an integration outside the --only subset');
  ok(insteadProblem({ id: 'dev.pill.your-browser', instead: { id: 'dev.pill.nowhere' } }, catalog)?.includes('is no integration here'), 'instead naming nothing in the catalog is refused');
  ok(insteadProblem({ id: 'dev.pill.your-browser', instead: { id: 'dev.pill.your-browser' } }, catalog)?.includes('never this one'), 'instead naming itself is refused');
  ok(insteadProblem({ id: 'dev.pill.your-browser' }, catalog) === null, 'no instead, no problem');
  // A way in's own `instead`: the same catalog, and a whole sentence.
  const wayInstead = (...insteads) => insteadProblem({ id: 'dev.pill.your-browser', auth: { providers: insteads.map((instead, n) => ({ id: `way${n}`, ...(instead ? { instead } : {}) })) } }, catalog);
  const whole = 'Does more with one sign-in.';
  ok(wayInstead(null, { id: 'dev.pill.agent-browser', says: whole }) === null, "a way's instead naming an integration in the catalog passes");
  const nowhere = wayInstead(null, { id: 'dev.pill.nowhere', says: whole });
  ok(nowhere?.includes('auth.providers[way1].instead.id dev.pill.nowhere is no integration here'), "a way's instead naming nothing in the catalog is refused, by its way");
  ok(wayInstead({ id: 'dev.pill.your-browser', says: whole })?.includes('never this one'), "a way's instead naming its own integration is refused");
  ok(wayInstead({ says: whole })?.includes('names no integration'), "a way's instead with no id is refused");
  for (const says of [undefined, '', ' ', ` ${whole}`, `${whole} `, 'Does more with one sign-in', 'Does more with one sign-in:'])
    ok(wayInstead({ id: 'dev.pill.agent-browser', says })?.includes('one whole sentence'), `a way's instead that says ${JSON.stringify(says)} is refused`);
  for (const says of ['Want your calendar too?', 'One sign-in for everything!']) ok(wayInstead({ id: 'dev.pill.agent-browser', says }) === null, `a way's instead may end as ${JSON.stringify(says)} does`);
  const both = wayInstead({ id: 'dev.pill.nowhere', says: whole }, { id: 'dev.pill.gone', says: 'No stop' });
  ok(both?.includes('dev.pill.nowhere') && both.includes('dev.pill.gone') && both.includes('one whole sentence'), 'every way with a problem is named, not only the first');
  const root = mkdtempSync(join(tmpdir(), 'pill-audit-catalog-'));
  try {
    const put = (folder, text) => {
      mkdirSync(join(root, folder));
      if (text !== null) writeFileSync(join(root, folder, 'pill-plugin.json'), text);
    };
    put('your-browser', JSON.stringify({ id: 'dev.pill.your-browser', instead: { id: 'dev.pill.agent-browser' } }));
    put('agent-browser', JSON.stringify({ id: 'dev.pill.agent-browser' }));
    put('broken', '{ not json');
    put('empty', null);
    put([...DROPPED][0], JSON.stringify({ id: 'dev.pill.dropped' }));
    const ids = catalogIdsOf(root);
    ok(ids.get('dev.pill.agent-browser') === 'agent-browser' && ids.get('dev.pill.your-browser') === 'your-browser', 'the catalog is every folder, not only the picked ones');
    ok(ids.size === 2 && !ids.has('dev.pill.dropped'), 'broken, missing and dropped manifests are left out of the catalog');
    ok(insteadProblem({ id: 'dev.pill.agent-browser', instead: { id: 'dev.pill.dropped' } }, ids) !== null, 'instead naming a dropped integration is refused');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
  // Kubernetes' rule: the shipped manifest passes, and each weakening of
  // its Read-only boundary is caught.
  const kubectlFile = join(ROOT, 'kubectl', 'pill-plugin.json');
  ok(existsSync(kubectlFile), 'the Kubernetes manifest ships');
  if (existsSync(kubectlFile)) {
    const kubectl = JSON.parse(readFileSync(kubectlFile, 'utf8'));
    const policy = (m) => {
      const errs = [];
      POLICIES['dev.pill.kubectl'](m, (e) => errs.push(e));
      return errs;
    };
    ok(policy(kubectl).length === 0, `the shipped Kubernetes manifest keeps its rule: ${policy(kubectl).join('; ')}`);
    const weakened = (what, change) => {
      const m = structuredClone(kubectl);
      change(m);
      ok(policy(m).length > 0, `Kubernetes' rule catches ${what}`);
    };
    for (const kind of ['secrets', 'secret', 'Secret', 'secret.v1.']) weakened(`get ${kind} at Read-only`, (m) => { m.runtime.tier_subcommands.read_only.push(['get', kind]); });
    weakened('describe secrets at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['describe', 'secrets']); });
    weakened('a bare get at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['get']); });
    weakened('a comma list at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['get', 'pods,secrets']); });
    for (const verb of ['exec', 'port-forward', 'proxy', 'apply', 'delete']) weakened(`${verb} at Read-only`, (m) => { m.runtime.tier_subcommands.read_only.push([verb]); });
    weakened('config set at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['config', 'set-credentials']); });
    weakened('diff at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['diff']); });
    weakened('config view at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['config', 'view']); });
    weakened('config view at Standard', (m) => { m.runtime.tier_subcommands.standard.push(['config', 'view']); });
    weakened('get all at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['get', 'all']); });
    weakened('describe all at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['describe', 'all']); });
    weakened('a bare create at Standard', (m) => { m.runtime.tier_subcommands.standard.push(['create']); m.runtime.tier_subcommands.admin.push(['create']); });
    weakened('create token at Standard', (m) => { m.runtime.tier_subcommands.standard.push(['create', 'token']); });
    weakened('exec at Standard', (m) => { m.runtime.tier_subcommands.standard.push(['exec']); });
    weakened('an unlisted Admin', (m) => { delete m.runtime.tier_subcommands.admin; });
    weakened('get --raw at Standard', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => !(f.flag === '--raw' && f.subcommand?.[0] === 'get')); });
    weakened('get -f at Read-only', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => !(f.flag === '-f' && f.subcommand?.[0] === 'get')); });
    for (const flag of ['--proxy-url', '--proxy_url', '--client_key', '--insecure_skip_tls_verify', '--insecure-skip_tls-verify', '--tls_server-name', '--certificate_authority', '--insecure_skip_tls_verify_backend', '--profile', '--profile_output', '--cache-dir']) {
      weakened(`${flag} allowed`, (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag); });
    }
    weakened('--as_user-extra at Standard', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--as_user-extra'); });
    weakened('--as_group at Standard', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--as_group'); });
    weakened('proxy --disable_filter', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--disable_filter'); });
    weakened('-v at Read-only', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '-v'); });
    weakened('--server allowed', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--server'); });
    weakened('--kubeconfig only at Read-only', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.map((f) => (f.flag === '--kubeconfig' ? { ...f, tier: 'read_only' } : f)); });
    weakened('-o go-template-file allowed', (m) => { m.runtime.blocked_arg_prefixes = m.runtime.blocked_arg_prefixes.filter((p) => p !== 'go-template-file'); });
    weakened('kuberc left on', (m) => { delete m.runtime.env_overrides.KUBECTL_KUBERC; });
    weakened('command shadowing left on', (m) => { delete m.runtime.env_overrides.KUBECTL_ENABLE_CMD_SHADOW; });
  }
  // Shopify's rule (D2-b follow-up): the shipped manifest passes, and each
  // weakening of it is caught.
  const shopifyFile = join(ROOT, 'shopify', 'pill-plugin.json');
  ok(existsSync(shopifyFile), 'the Shopify manifest ships');
  if (existsSync(shopifyFile)) {
    const shopify = JSON.parse(readFileSync(shopifyFile, 'utf8'));
    const policy = (m) => {
      const errs = [];
      POLICIES['dev.pill.shopify'](m, (e) => errs.push(e));
      return errs;
    };
    ok(policy(shopify).length === 0, `the shipped Shopify manifest keeps its rule: ${policy(shopify).join('; ')}`);
    const weakened = (what, change) => {
      const m = structuredClone(shopify);
      change(m);
      ok(policy(m).length > 0, `Shopify's rule catches ${what}`);
    };
    weakened('macOS', (m) => { m.runtime.os_support = ['macos', 'linux']; });
    weakened('a seed written once', (m) => { delete m.profiles.seed_files[0].overwrite; });
    weakened('a seed that leaves auto-upgrade on', (m) => { m.profiles.seed_files[0].content = '{"autoUpgradeEnabled":true}'; });
    weakened('no seed', (m) => { delete m.profiles.seed_files; });
    weakened('a seed over the store sign-ins', (m) => { m.profiles.seed_files.push({ path: 'config/shopify-cli-store-nodejs/config.json', content: '{}', overwrite: true }); });
    weakened('CI set', (m) => { m.runtime.env_overrides.CI = '1'; });
    weakened('analytics on', (m) => { delete m.runtime.env_overrides.SHOPIFY_CLI_NO_ANALYTICS; });
    weakened('a colon form left open', (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => w.join(' ') !== 'plugins:add'); });
    weakened('--allow-mutations allowed', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--allow-mutations'); });
    weakened('another store by -s', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '-s'); });
    weakened('-s blocked only under store', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.map((f) => (f.flag === '-s' ? { subcommand: ['store'], flag: '-s' } : f)); });
    weakened('--output-file allowed', (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== '--output-file'); });
    for (const words of [['hydrogen', 'init'], ['hydrogen:init'], ['hydrogen', 'upgrade'], ['app', 'init'], ['theme', 'init'], ['hydrogen', 'login'], ['hydrogen:logout'], ['config', 'autoupgrade:on'], ['store', 'auth:list'], ['store', 'create:preview'], ['store', 'delete'], ['send-analytics'], ['plugins:inspect']]) {
      weakened(`${JSON.stringify(words)} left open`, (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => JSON.stringify(w) !== JSON.stringify(words)); });
    }
    weakened('a write level', (m) => { m.runtime.capability_tiers = ['read_only', 'standard']; });
    weakened('a write scope', (m) => { m.auth.login_args = ['store', 'auth', '--scopes', 'read_orders,write_orders']; });
    weakened('a telemetry host', (m) => { m.permissions.network.push('*.shopifysvc.com'); });
    ok(shopify.triggers?.length === 2, 'Shopify ships its two order triggers');
    const asks = (change) => (m) => { for (const t of m.triggers) change(t); };
    const query = (from, to) => asks((t) => { t.command_args[5] = t.command_args[5].replace(from, to); });
    weakened('a trigger of nothing', (m) => { m.triggers = [{ kind: 'poll', id: 'orders.created' }]; });
    weakened('a cursor in a search string', query('reverse: true', `reverse: true, query: "created_at:>'{cursor}'"`));
    weakened('a literal cursor in a search string', query('reverse: true', 'reverse: true, query: {quoted:cursor}'));
    weakened('a fixed search string', query('reverse: true', 'reverse: true, query: "status:open"'));
    weakened('a saved search', query('reverse: true', 'reverse: true, savedSearchId: "gid://shopify/SavedSearch/1"'));
    weakened('a cursor in the variables', asks((t) => { t.json_args.variables.after = '{cursor}'; }));
    weakened('a parameter in the variables', asks((t) => { t.json_args.variables.q = '{param:q}'; t.params = { q: { type: 'string', description: 'x' } }; }));
    weakened('a mutation', query(/^query/, 'mutation'));
    weakened('--allow-mutations on a trigger', asks((t) => { t.command_args.push('--allow-mutations'); }));
    weakened('a trigger that may ask a person', asks((t) => { t.command_args = t.command_args.filter((word) => word !== '--no-input'); }));
    for (const field of ['customer { id }', 'email', 'contactEmail', 'phone', 'customerLocale', 'tags', 'shippingAddress { city }', 'note', 'lineItems(first: 5) { nodes { title } }']) weakened(`a trigger that asks for ${field}`, query('id name', `id name ${field}`));
    weakened('a list of customers beside the orders', query(/ }$/, ' customers(first: 5) { nodes { displayName } } }'));
    weakened('a list of customers alone', query(/orders\(.*$/, 'customers(first: $n) { nodes { id displayName } } }'));
    weakened('another order of the page', query(/CREATED_AT|UPDATED_AT/, 'CUSTOMER_NAME'));
    weakened('a larger page', asks((t) => { t.json_args.variables.n = 250; }));
    weakened('a trigger that reads every field', asks((t) => { delete t.field_allowlist; }));
    weakened('a trigger of the envelope', asks((t) => { delete t.items_path; }));
  }
  // `triggers_policy`: consistent with `triggers`, and a reason only with none.
  {
    const poll = { kind: 'poll', id: 'a.b' };
    ok(triggersPolicyProblems({}).length === 0 && triggersPolicyProblems({ triggers: [poll] }).length === 0, 'a manifest that says no triggers_policy passes');
    ok(triggersPolicyProblems({ triggers_policy: 'enabled', triggers: [poll] }).length === 0, 'triggers_policy enabled with a trigger passes');
    for (const reason of TRIGGERS_NONE_REASONS) ok(triggersPolicyProblems({ triggers_policy: 'none', triggers_none_reason: reason }).length === 0, `triggers_policy none passes for ${reason}`);
    for (const [what, m, words] of [
      ['enabled with none', { triggers_policy: 'enabled', triggers: [] }, 'declares no triggers'],
      ['none with one', { triggers_policy: 'none', triggers_none_reason: 'reference_lookup', triggers: [poll] }, 'declares triggers'],
      ['none with no reason', { triggers_policy: 'none' }, 'needs triggers_none_reason'],
      ['none for another reason', { triggers_policy: 'none', triggers_none_reason: 'later' }, 'needs triggers_none_reason'],
      ['a reason alone', { triggers_none_reason: 'reference_lookup' }, 'goes with triggers_policy "none" alone'],
      ['a reason with enabled', { triggers_policy: 'enabled', triggers: [poll], triggers_none_reason: 'reference_lookup' }, 'goes with triggers_policy "none" alone'],
    ]) ok(triggersPolicyProblems(m).some((why) => why.includes(words)), `triggers_policy: ${what} is caught`);
    const by = triggerCoverage([{ folder: 'a', manifest: { triggers: [poll] } }, { folder: 'b', manifest: { triggers_policy: 'none' } }, { folder: 'c', manifest: { triggers: [] } }]);
    ok(deepEqual(by, { declared: ['a'], none: ['b'], unsaid: ['c'] }), 'trigger coverage counts each manifest once');
    // The pending list only shrinks, and each on it says why in its AUDIT.md.
    const none = { triggers_policy: 'none', triggers_none_reason: 'reference_lookup' };
    const why = '# x: audit\n\n## Triggers\n\nNone yet.\n';
    const pending = (folder, m, audit = why) => pendingTriggerProblems(folder, m, audit, ['waits']);
    ok(pending('waits', {}).length === 0 && pending('waits', { triggers: [] }).length === 0, 'a pending built-in whose AUDIT.md has ## Triggers passes');
    ok(pending('other', { triggers: [poll] }).length === 0 && pending('other', none).length === 0, 'a built-in that says where it stands on triggers needs no place on the pending list');
    for (const [what, found, words] of [
      ['a new built-in that says nothing', pending('new', {}), 'declare triggers or triggers_policy "none" with triggers_none_reason'],
      ['a new built-in with no triggers in its list', pending('new', { triggers: [] }), 'declare triggers or triggers_policy "none" with triggers_none_reason'],
      ['one that now declares triggers', pending('waits', { triggers: [poll] }), 'now declares triggers: remove waits from PENDING_TRIGGER_ALLOWLIST'],
      ['one that now has none on purpose', pending('waits', none), 'now says triggers_policy "none": remove waits from PENDING_TRIGGER_ALLOWLIST'],
      ['one with no ## Triggers', pending('waits', {}, '# x: audit\n\n### Triggers\n\nSee ## Triggers.\n'), 'no "## Triggers" heading'],
      ['one with no AUDIT.md', pending('waits', {}, null), 'no "## Triggers" heading'],
    ]) ok(found.length === 1 && found[0].includes(words), `pending triggers: ${what} is caught (${found.join('; ')})`);
    const gone = gonePendingEntries(['here'], ['gone', 'here']);
    ok(gone.length === 1 && gone[0].folder === 'gone' && gone[0].errors[0].includes('remove gone from PENDING_TRIGGER_ALLOWLIST'), 'pending triggers: one that is no built-in is caught');
    ok(exitCode(summarize(gone), { offline: true }) === 1 && gonePendingEntries(['here'], ['here']).length === 0, 'pending triggers: one that is no built-in fails the audit, and one that is does not');
    ok(PENDING_TRIGGER_ALLOWLIST.every((folder, i, all) => !i || all[i - 1] < folder), 'PENDING_TRIGGER_ALLOWLIST is sorted and names each once');
    // Lower this as entries come off; never raise it.
    ok(PENDING_TRIGGER_ALLOWLIST.length <= 67, `PENDING_TRIGGER_ALLOWLIST only shrinks: ${PENDING_TRIGGER_ALLOWLIST.length} entries, at most 67`);
    // `checkPackage` asks: a shipped manifest that stops saying is refused.
    const quiet = JSON.parse(readFileSync(join(ROOT, 'linear', 'pill-plugin.json'), 'utf8'));
    const says = () => checkPackage(join(ROOT, 'linear'), 'linear', quiet, JSON.parse(readFileSync(SCHEMA_PATH, 'utf8')), false).errors;
    ok(says().length === 0, `the shipped linear passes (${says().join('; ')})`);
    delete quiet.triggers;
    delete quiet.triggers_policy;
    ok(says().some((e) => e.includes('it says nothing of triggers')), 'the audit refuses a built-in that says nothing of triggers');
    // `mcp_poll`: a kind for each runtime, a tool that reads, a server and parameters the manifest names.
    const ask = { kind: 'mcp_poll', id: 'a.b', tool_name: 'list_items', dedupe_key: 'id', tool_args: { q: '{param:q}' }, params: { q: { type: 'string', description: 'x' } } };
    const asks = (mode, over = {}, more = {}) => toolTriggerProblems({ runtime: { mode, ...more.runtime }, auth: more.auth, triggers: [{ ...ask, ...over }] });
    for (const mode of ['stdio_mcp', 'remote_mcp']) ok(asks(mode).length === 0, `an mcp_poll on ${mode} passes: ${asks(mode).join('; ')}`);
    ok(asks('remote_mcp', { text_format: 'indented' }).length === 0 && asks('stdio_mcp', { text_format: 'json' }).length === 0, 'a text format whoever polls it knows passes');
    ok(toolTriggerProblems({ runtime: { mode: 'cli' }, triggers: [{ ...poll, command_args: ['x'] }] }).length === 0, 'a poll on a cli passes');
    for (const [what, got, words] of [
      ['on a cli', asks('cli'), 'runtime.mode is cli'],
      ['a poll on an MCP server', toolTriggerProblems({ runtime: { mode: 'remote_mcp' }, triggers: [poll] }), 'runs no command'],
      ['a tool field on a poll', toolTriggerProblems({ runtime: { mode: 'cli' }, triggers: [{ ...poll, tool_name: 'x' }] }), "mcp_poll trigger's alone"],
      ['a text format on a poll', toolTriggerProblems({ runtime: { mode: 'cli' }, triggers: [{ ...poll, text_format: 'json' }] }), "mcp_poll trigger's alone"],
      ['a text format a machine may not know', asks('stdio_mcp', { text_format: 'indented' }), 'text_format is json on a stdio_mcp'],
      ['a command', asks('stdio_mcp', { command_args: ['x'] }), 'takes no command_args'],
      ['no tool', asks('stdio_mcp', { tool_name: undefined }), 'needs tool_name'],
      ['a tool that writes', asks('stdio_mcp', { tool_name: 'send_message' }), 'changes something'],
      ['a tool that writes, in camel case', asks('stdio_mcp', { tool_name: 'getAndDeleteItem' }), 'changes something'],
      ['a tool off the read-only list', asks('remote_mcp', {}, { auth: { remote_mcp_api_key: { read_only_tools: ['get_item'] } } }), 'not among read_only_tools'],
      ['a server where there is one', asks('remote_mcp', { server_id: 'mail' }), 'server_id names one'],
      ['no server of a bundle', asks('remote_mcp', {}, { runtime: { remote_mcp_servers: [{ id: 'mail' }] } }), 'server_id names one'],
      ['nothing to know an event by', asks('stdio_mcp', { dedupe_key: undefined }), 'needs cursor_field, dedupe_key or diff_fields'],
      ['an undeclared parameter', asks('stdio_mcp', { params: {} }), 'does not declare'],
      ['an unused parameter', asks('stdio_mcp', { tool_args: {} }), 'fills nothing'],
      ['a loose string within a text', asks('stdio_mcp', { tool_args: { q: 'from:{param:q}' } }), 'needs a pattern'],
      ['a filled name', asks('stdio_mcp', { tool_args: { q: '{param:q}', '{param:q}': 1 } }), "argument's name"],
      ['a cursor from nowhere', asks('stdio_mcp', { tool_args: { q: '{param:q}', after: '{cursor}' } }), 'no cursor_field'],
      ['a cursor beside a parameter', asks('stdio_mcp', { cursor_field: 'at', tool_args: { q: '{param:q} {cursor}' } }), 'fills both'],
    ]) ok(got.some((why) => why.includes(words)), `mcp_poll: ${what} is caught (${got.join('; ')})`);
    // Names that read as writes and were audited to read: that very tool of that very built-in, and no other.
    for (const [id, tools] of AUDITED_READS) {
      const folder = id.slice('dev.pill.'.length);
      const shipped = JSON.parse(readFileSync(join(ROOT, folder, 'pill-plugin.json'), 'utf8'));
      const audit = readFileSync(join(ROOT, folder, 'AUDIT.md'), 'utf8');
      const polls = (tool_name, as = id) => toolTriggerProblems({ ...shipped, id: as, triggers: [{ ...ask, tool_name }] });
      ok(shipped.id === id && tools.size > 0, `${id} is a built-in with an audited read`);
      for (const tool of tools) {
        ok(writesByName(tool), `${id}: ${tool} would be refused by its name alone`);
        ok(audit.includes(tool), `${id}: its AUDIT.md reads ${tool}`);
        ok(polls(tool).length === 0, `${id} may poll ${tool} (${polls(tool).join('; ')})`);
        for (const other of ['dev.pill.linear', 'com.example.reports', 'toString', null]) ok(polls(tool, other).some((why) => why.includes('changes something')), `${tool} is caught under the id ${other}`);
        for (const near of [tool.toUpperCase(), `${tool}s`, `x_${tool}`, `${tool}_delete`]) ok(polls(near).some((why) => why.includes('changes something')), `${id}: ${near} is caught`);
      }
      for (const tool of ['run_report', 'run_funnel_report', 'run_conversions_report', 'run_query', 'run_realtime', 'social_upload', 'social_create_upload', 'social_delete_upload', 'social_publish_post', 'social_cancel_upload_status']) {
        ok(polls(tool).some((why) => why.includes('changes something')), `${id}: ${tool} is caught`);
      }
    }
    ok(toolTriggerProblems({ retention: { purge_on_disconnect: true }, runtime: { mode: 'remote_mcp' }, triggers: [ask] }).length === 0, 'an mcp_poll beside retention passes: what it keeps is purged');
    ok(asks('remote_mcp', { cursor_field: 'at', cursor_start: '1970', tool_args: { q: 'x = {quoted:q} and at > {sql:cursor}' } }).length === 0, 'a literal within a query needs no pattern, and a cursor that starts may stand beside it');
    // How an answer is read and kept, and what fills a query.
    const state = { kind: 'poll', id: 'a.b', command_args: ['x'], diff_fields: ['s'], dedupe_key: 'id' };
    const how = (over) => triggerHowProblems({ triggers: [{ ...state, ...over }] });
    // The same lists the Rust validator's test reads (crates/plugin/tests/routine_triggers.rs).
    const { taken: QUERIES_TAKEN, refused: QUERIES_REFUSED } = JSON.parse(readFileSync(join(ROOT, '../../crates/plugin/tests/fixtures/trigger-queries.json'), 'utf8'));
    for (const text of QUERIES_TAKEN) ok(how({ command_args: ['q', text], params: { site: { type: 'string' }, n: { type: 'integer' } }, ...(text.includes('cursor') ? { cursor_start: '1' } : {}) }).length === 0, `the query ${JSON.stringify(text)} passes`);
    for (const [what, over] of [
      ['nothing said', {}],
      ['every field of one', { accepted_exit_codes: [2], empty_stdout: ['', 'None'], items_path: 'Peer', items_key_field: 'key', emit_removed: false, field_allowlist: ['id', 's', 'spec'], filter_fields: ['change', 'snapshot.spec.name'] }],
      ['a list left out when it is empty', { items_path: 'rows', missing_items_empty: true }],
      ['one of events', { diff_fields: undefined, cursor_field: 'at', items_path: 'data.rows', missing_items_empty: true }],
      ['one a tool answers', { kind: 'mcp_poll', diff_fields: undefined, items_path: 'items', missing_items_empty: true }],
      ['JSON and a query', { command_args: ['q', '--data', '{json:body}', '*[a > {quoted:cursor}]'], json_args: { body: { id: '{param:id}' } }, cursor_start: '1970' }],
    ]) ok(how(over).length === 0, `trigger answers: ${what} passes (${how(over).join('; ')})`);
    for (const [what, over, words] of [
      ['an exit code of 0', { accepted_exit_codes: [0] }, '1 to 255'],
      ['one code for both endings', { accepted_exit_codes: [1], empty_exit: { code: 1, stderr_contains: 'x' } }, 'both empty_exit'],
      ['exit codes on a tool', { kind: 'mcp_poll', accepted_exit_codes: [2] }, "poll trigger's alone"],
      ['a map with no path', { items_key_field: 'key' }, 'needs items_path'],
      ['emit_removed on a list of events', { diff_fields: undefined, emit_removed: false }, 'go with diff_fields'],
      ['an empty list left out of no path', { missing_items_empty: true }, "goes with a poll's items_path"],
      ['an empty list left out of a stream', { kind: 'stream', diff_fields: undefined, items_path: 'rows', missing_items_empty: true }, "goes with a poll's items_path"],
      ['an empty list where one thing is watched', { items_path: 'rows', dedupe_key: undefined, missing_items_empty: true }, 'told apart by dedupe_key'],
      ['a watched field it may not read', { field_allowlist: ['id'] }, 'does not name s'],
      ['a filter on a field it may not read', { field_allowlist: ['id', 's'], filter_fields: ['snapshot.key'] }, 'does not name key'],
      ['a literal in quotes', { command_args: ['a == "{quoted:x}"'] }, 'bring their own'],
      ...QUERIES_REFUSED.map(([text, words]) => [`the query ${JSON.stringify(text)}`, { command_args: ['q', text], params: { site: { type: 'string' }, n: { type: 'integer' } }, cursor_start: '1' }, words]),
      ['JSON from nowhere', { command_args: ['{json:body}'] }, 'does not declare'],
      ['JSON nothing passes', { json_args: { body: {} } }, 'fills nothing'],
      ['a query that needs a cursor', { command_args: ['q', 'a > {sql:cursor}'] }, 'say cursor_start'],
      ['a start nothing reads', { cursor_start: '1970' }, 'nothing reads'],
    ]) ok(how(over).some((why) => why.includes(words)), `trigger answers: ${what} is caught (${how(over).join('; ')})`);
    ok(asks('remote_mcp', { server_id: 'mail' }, { runtime: { remote_mcp_servers: [{ id: 'mail' }] } }).length === 0, 'an mcp_poll of one server of a bundle passes');
    ok(asks('remote_mcp', { tool_name: 'run_report' }, { auth: { remote_mcp_api_key: { read_only_tools: ['run_report'] } } }).length === 0, 'the manifest\'s own read-only list outranks a name');
    for (const [folder, id, mutate, words] of [
      ['telegram', 'dev.pill.telegram', (t) => { delete t.error_text_match; }, 'how a failure and an empty page read'],
      ['telegram', 'dev.pill.telegram', (t) => { t.tool_name = 'get_me'; }, 'the two audited'],
      ['flighty', 'dev.pill.flighty', (t) => { t.poll_interval_secs = 30; }, 'polls too often'],
      ['flighty', 'dev.pill.flighty', (t) => { t.tool_name = 'poll_flight'; }, 'in no set order'],
      ['better-stack', 'dev.pill.better-stack', (t) => { t.tool_name = 'incidents'; }, 'reads one record'],
    ]) {
      const m = JSON.parse(readFileSync(join(ROOT, folder, 'pill-plugin.json'), 'utf8'));
      const errs = (x) => { const got = []; POLICIES[id](x, (why) => got.push(why)); return got; };
      ok(errs(m).length === 0 && toolTriggerProblems(m).length === 0, `${folder}'s shipped triggers pass (${[...errs(m), ...toolTriggerProblems(m)].join('; ')})`);
      for (const t of m.triggers) mutate(t);
      ok(errs(m).some((why) => why.includes(words)), `${folder}'s rule catches it: ${words}`);
    }
    // Hosted servers held to Read-only: a trigger of theirs polls a tool that reads, and is nothing else.
    const read = (folder) => JSON.parse(readFileSync(join(ROOT, folder, 'pill-plugin.json'), 'utf8'));
    const policy = (m) => { const got = []; POLICIES[m.id](m, (why) => got.push(why)); return got; };
    for (const folder of ['linear', 'sentry', 'stripe', 'todoist', 'datadog', 'posthog', 'neon', 'supabase']) {
      ok(policy(read(folder)).length === 0, `${folder} passes as shipped (${policy(read(folder)).join('; ')})`);
      const polled = { ...read(folder), triggers: [ask] };
      ok(policy(polled).length === 0, `${folder} may poll a tool that reads (${policy(polled).join('; ')})`);
      for (const [what, trigger, words] of [
        ['a poll of a command', { ...poll, command_args: ['x'] }, 'never poll'],
        ['a stream', { ...poll, kind: 'stream', command_args: ['x'] }, 'never stream'],
        ['a webhook', { ...poll, kind: 'webhook' }, 'never webhook'],
        ['a tool that writes', { ...ask, tool_name: 'create_item' }, 'changes something'],
        ['a command beside the tool', { ...ask, command_args: ['x'] }, 'takes no command_args'],
        ['a loose string within a text', { ...ask, tool_args: { q: 'from:{param:q}' } }, 'needs a pattern'],
      ]) ok(policy({ ...read(folder), triggers: [trigger] }).some((why) => why.includes(words)), `${folder}: ${what} is caught`);
    }
    // Each polls only what its AUDIT.md read.
    for (const [id, audited] of Object.entries(AUDITED_POLLS)) {
      const m = read(id.slice('dev.pill.'.length));
      ok(m.id === id && auditedPollProblems(m).length === 0, `${id}'s triggers poll what was audited (${auditedPollProblems(m).join('; ')})`);
      ok(Boolean(m.triggers?.length) === Boolean(audited.tools.length), `${id} has triggers just where a tool was audited`);
      ok(auditedPollProblems({ id, triggers: [ask] }).some((why) => why.includes('does not audit')), `${id}: another tool is caught`);
    }
    for (const [id, tools] of Object.entries({
      supabase: ['execute_sql', 'query_logs', 'get_logs', 'show_query'],
      neon: ['run_sql', 'run_sql_transaction', 'explain_sql_statement', 'query_logs', 'query_loki_logs', 'call_api'],
      launchdarkly: ['get-approval-requests'],
      statsig: ['api_read', 'log_read'],
      splunk: ['splunk_run_query', 'splunk_run_saved_search', 'splunk_submit_query'],
    })) ok(tools.every((tool_name) => auditedPollProblems({ id: `dev.pill.${id}`, triggers: [{ ...ask, tool_name }] }).length === 1), `${id}: what runs a query it is given, or acts when read, is never polled`);
    ok(auditedPollProblems({ id: 'dev.pill.run-cloud', triggers: [{ ...ask, tool_name: 'keep_simulator_alive' }, { ...ask, tool_name: 'get_simulator' }] }).length === 2, 'Run Cloud is never polled in a way that keeps a simulator');
    for (const [folder, mutate, words] of [
      ['stripe', (t) => { t.tool_args.stripe_api_operation_id = 'GetCustomers'; }, 'the event list alone'],
      ['jira', (t) => { t.items_path = 'data'; }, 'issues.nodes'],
      ['slack', (t) => { t.items_path = 'messages'; }, 'the one text'],
      ['whoop', (t) => { t.poll_interval_secs = 60; }, 'every 900 s'],
      ['inbody', (t) => { delete t.error_field; }, 'how a failure reads'],
      ['inbody', (t) => { t.poll_interval_secs = 3600; }, 'every 21600 s'],
      ['growthbook', (t) => { t.tool_args.path = '/api/v1/members'; }, 'audited paths alone'],
      ['growthbook', (t) => { t.tool_args.path = '/api/v1/{param:flag}'; }, 'audited paths alone'],
      ['supabase', (t) => { t.poll_interval_secs = 60; }, 'every 3600 s'],
      ['supabase', (t) => { t.diff_fields = ['severity']; }, 'never as a state'],
    ]) {
      const m = read(folder);
      for (const t of m.triggers) mutate(t);
      ok(auditedPollProblems(m).some((why) => why.includes(words)), `${folder}'s audit catches it: ${words}`);
    }
    const uber = JSON.parse(readFileSync(join(ROOT, 'uber', 'pill-plugin.json'), 'utf8'));
    const uberErrors = (m) => { const out = []; POLICIES['dev.pill.uber'](m, (why) => out.push(why)); return out; };
    ok(uberErrors(uber).length === 0, `the shipped Uber manifest keeps its rule: ${uberErrors(uber).join('; ')}`);
    ok(uberErrors({ ...uber, triggers: [{ ...uber.triggers[0], subscription_only: false }] }).some((why) => why.includes('around the clock')), 'Uber\'s rule catches a trigger a routine could run');
    delete uber.triggers[0].diff_fields;
    ok(uberErrors(uber).some((why) => why.includes('it would emit every poll')), 'Uber\'s rule catches a trigger that would emit every poll');
  }
  // Figma Code Connect's rule (itm_01M9YD7SCBP19VYQC0SFS64076): the shipped
  // manifest passes; each parser-running subcommand left open, or a block
  // written without its `connect`, is caught.
  {
    const figmaFile = join(ROOT, 'figma-code-connect', 'pill-plugin.json');
    ok(existsSync(figmaFile), 'the Figma Code Connect manifest ships');
    if (existsSync(figmaFile)) {
      const figma = JSON.parse(readFileSync(figmaFile, 'utf8'));
      const policy = (m) => {
        const errs = [];
        POLICIES['dev.pill.figma-code-connect'](m, (e) => errs.push(e));
        return errs;
      };
      ok(policy(figma).length === 0, `the shipped Figma Code Connect manifest keeps its rule: ${policy(figma).join('; ')}`);
      for (const words of FIGMA_BLOCKED) {
        const open = structuredClone(figma);
        open.runtime.blocked_subcommands = open.runtime.blocked_subcommands.filter((w) => !deepEqual(w, words));
        ok(policy(open).some((x) => x.includes(JSON.stringify(words))), `Figma Code Connect with ${words.join(' ')} open is caught`);
        const bare = structuredClone(figma);
        bare.runtime.blocked_subcommands = bare.runtime.blocked_subcommands.map((w) => (deepEqual(w, words) ? words.slice(1) : w));
        ok(policy(bare).some((x) => x.includes(JSON.stringify(words))), `Figma Code Connect blocking bare ${words[1]} is caught`);
      }
    }
  }
  // The flag servers' Read-only rules: each shipped manifest passes, and
  // each weakening of its Read-only is caught.
  for (const [folder, id, writeScope] of [['launchdarkly', 'dev.pill.launchdarkly', 'writer'], ['statsig', 'dev.pill.statsig', 'personal_read_write'], ['growthbook', 'dev.pill.growthbook', null]]) {
    const file = join(ROOT, folder, 'pill-plugin.json');
    ok(existsSync(file), `the ${folder} manifest ships`);
    if (!existsSync(file)) continue;
    const shipped = JSON.parse(readFileSync(file, 'utf8'));
    const policy = (m) => {
      const errs = [];
      POLICIES[id](m, (e) => errs.push(e));
      return errs;
    };
    ok(policy(shipped).length === 0, `the shipped ${folder} manifest keeps its Read-only rule: ${policy(shipped).join('; ')}`);
    const weakened = (what, change) => {
      const m = structuredClone(shipped);
      change(m);
      ok(policy(m).length > 0, `${folder}'s rule catches ${what}`);
    };
    weakened('no Read-only level', (m) => { m.runtime.capability_tiers = ['standard']; });
    weakened('Read-only left to the agent', (m) => { delete m.auth.remote_mcp_oauth.read_only_enforcement; m.auth.remote_mcp_oauth.read_only_enforcement = 'none'; });
    weakened('another address', (m) => { m.runtime.remote_mcp_url += '?writes=destructive'; });
    weakened('an API key', (m) => { m.auth.secrets = [{ name: 'api_key', label: 'API key' }]; });
    if (writeScope) {
      weakened(`${writeScope} at Read-only`, (m) => { m.auth.remote_mcp_oauth.scopes.read_only.push(writeScope); });
      weakened('one scope list for every level', (m) => { m.auth.remote_mcp_oauth.scopes = [...m.auth.remote_mcp_oauth.scopes.standard]; });
      weakened('Read-only held by annotations alone', (m) => { m.auth.remote_mcp_oauth.read_only_enforcement = 'tool_annotations'; });
    }
  }
  // QuickBooks' rule: the shipped manifest passes, and each weakening is caught.
  const quickbooks = JSON.parse(readFileSync(join(ROOT, 'quickbooks', 'pill-plugin.json'), 'utf8'));
  const quickbooksPolicy = (change) => {
    const m = structuredClone(quickbooks);
    change(m);
    const errs = [];
    POLICIES['dev.pill.quickbooks'](m, (e) => errs.push(e));
    return errs;
  };
  ok(quickbooksPolicy(() => {}).length === 0, `the shipped QuickBooks manifest keeps its rule: ${quickbooksPolicy(() => {}).join('; ')}`);
  for (const [what, change] of [
    ['a client secret asked of the member', (m) => { m.auth.secrets = [{ name: 'client_secret', env: 'X', label: 'x' }]; }],
    ['a client ID asked of the member', (m) => { m.auth.fields.push({ name: 'client_id', label: 'x' }); }],
    ['the payments scope', (m) => { m.auth.oauth.scopes.push('com.intuit.quickbooks.payment'); }],
    ['any realmId', (m) => { m.auth.oauth.return_params.realmId.pattern = '.*'; }],
    ['a sign-in with no realmId', (m) => { m.auth.oauth.return_params.realmId.required = false; }],
    ['a write at Read-only', (m) => { m.runtime.tier_subcommands.read_only.push(['bills', 'create']); }],
    ['a delete at Standard', (m) => { m.runtime.tier_subcommands.standard.push(['bills', 'delete']); }],
    ['a one-word prefix', (m) => { m.runtime.tier_subcommands.admin.push(['bills']); }],
    ['an open Admin', (m) => { delete m.runtime.tier_subcommands.admin; }],
    ['a sandbox by default', (m) => { m.auth.fields[0].default = 'sandbox'; }],
    ['a trigger that writes', (m) => { m.triggers[0].command_args = ['invoices', 'send', '7']; }],
    ['a trigger that listens', (m) => { m.triggers[0].kind = 'stream'; }],
    ['a trigger that would emit every poll', (m) => { delete m.triggers[0].diff_fields; }],
  ]) ok(quickbooksPolicy(change).length > 0, `QuickBooks' rule catches ${what}`);
  // CircleCI's rule: the shipped manifest passes, and each weakening is caught.
  const circleciFile = join(ROOT, 'circleci', 'pill-plugin.json');
  ok(existsSync(circleciFile), 'the CircleCI manifest ships');
  if (existsSync(circleciFile)) {
    const circleci = JSON.parse(readFileSync(circleciFile, 'utf8'));
    const policy = (m) => {
      const errs = [];
      POLICIES['dev.pill.circleci'](m, (e) => errs.push(e));
      return errs;
    };
    ok(policy(circleci).length === 0, `the shipped CircleCI manifest keeps its rule: ${policy(circleci).join('; ')}`);
    const weakened = (what, change) => {
      const m = structuredClone(circleci);
      change(m);
      ok(policy(m).length > 0, `CircleCI's rule catches ${what}`);
    };
    for (const flag of CIRCLECI_FLAGS) {
      weakened(`${flag} allowed`, (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag); });
      weakened(`${flag} blocked only under auth me`, (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.map((f) => (f.flag === flag ? { subcommand: ['auth', 'me'], flag } : f)); });
      weakened(`${flag} blocked at Read-only alone`, (m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.map((f) => (f.flag === flag && !f.subcommand ? { flag, tier: 'read_only' } : f)); });
    }
    for (const words of CIRCLECI_BLOCKED) {
      weakened(`${JSON.stringify(words)} left open`, (m) => { m.runtime.blocked_subcommands = m.runtime.blocked_subcommands.filter((w) => JSON.stringify(w) !== JSON.stringify(words)); });
    }
    weakened('the token in another variable', (m) => { m.auth.secrets[0].env = 'CIRCLECI_CLI_TOKEN'; });
  }
  // AUDIT.md keeps pill's own process out: each kind of wording fails,
  // upstream's look-alikes pass, and an exemption is exact and kept honest.
  const jargon = (audit, folder = 'x', allowed = {}) => auditJargonProblems(folder, audit, allowed);
  for (const sample of [
    'Checked in Step 3.', 'see step 1 above', 'Review 2 found it', 'Wave A2 pinned it', 'Wave UUX-3 again', 'Shard B of the catalog',
    'built on Home Sandbox', 'ran on boat.dev', 'the workhorse re-pinned', 'per the Hive ruling', 'thread thr_01ABCDEFGHJKMNPQRSTVWXYZ00',
    'item itm_01ZZZZZZZZZZZZZZZZZZZZZZZZ', 'ask_0100000000000000000000000', 'receipt job_01TESTTESTTESTTESTTESTTEST', 'sandbox bx_7f3k2',
    'see waves/active', 'shipped on redpill', 'board #26442', '(#13344)', 'Abdullah approved', 'on ardud', 'the GMKtec box',
    'see `architecture/integrations` §1', 'as the brief says', 'The brief asked', 'per the task brief', 'the implementer chose', 'Ruling 4 held',
    'rulings 2 and 3', 'the item covers it', 'an item ask', 'the locked copy', 'Tier B', 'Bridge 2', 'the catalog spec', 'open point 3',
    'the spec says', "The spec's table", 'spec 2 of 3',
    // a line wrap or a no-break space between the words
    'Checked in Step\n3.', 'Checked in Step\u00a03.', 'Review\t1 found it', 'built on Home\nSandbox', 'as the\u00a0brief says', 'open\npoint 3',
    'the locked\ncopy', 'an item\u00a0ask', 'Tier\n1', 'Bridge\u00a02', 'the\nspec says',
    // sibling tokens, plurals and case variants
    'see waves/merges', 'posted in waves/reviews', 'see ops/deploys', 'per engineering/ui-quality-gate', 'see marketing/films',
    'Tier 0', 'Tier 2', 'Lane A', 'Lane C', 'the Merge Train', 'merge train', 'the Gemini-Led Gate', 'Step 0 inventory',
    'Steps 2 and 3', 'Reviews 1 and 2', 'the implementers', 'Implementer notes', 'lowercase wave A2', 'Waves B and C', 'shards 3',
    'The Brief', 'THE BRIEF', 'Open Point 3', 'open points 2', 'The Spec says', 'specs 2 and 3', 'two workhorses', 'The Item covers it',
    // a record id cut short
    'thread thr_01M9X', 'itm_01MA5…', 'job_01...',
  ]) ok(jargon(`# X\n\n${sample}\n`).length > 0, `AUDIT.md internal wording fails: ${JSON.stringify(sample)}`);
  for (const sample of [
    'Hosted tier, OAuth signed, pinned 1.2.3.', 'upstream issues #132 and #145', 'fixed in Comfy-Org/comfy-cli#1313', 'see https://example.com/page#12345',
    'the hive keeps', 'a step-by-step guide', 'the items list', 'docs.example.com/architecture/overview', 'specification 2.0',
    '&#8212; a dash', 'this review was manual', 'a wave of releases', 'sharded tables',
    'step 10 of the guide', 'a free tier is enough', 'the fast lane and the slow one', 'merge trains of thought', 'the item_01 column',
    'foo_012 and api_01', 'see devops/runbook', 'the specification',
  ]) ok(jargon(`# X\n\n${sample}\n`).length === 0, `AUDIT.md upstream wording passes: ${sample} (${jargon(`# X\n\n${sample}\n`).join('; ')})`);
  ok(jargon('one\ntwo\nran on boat.dev\n').some((x) => x.startsWith('AUDIT.md line 3 ')), 'AUDIT.md jargon names its line');
  ok(jargon(null).length === 0 && jargon(undefined).length === 0, 'a missing AUDIT.md is reported elsewhere, not here');
  const menu = 'Press the button, not the item in the flight menu.';
  const menuAllowed = { flighty: ['not the item in the flight menu'] };
  ok(jargon(menu, 'flighty', menuAllowed).length === 0, 'an allowed upstream phrase passes');
  ok(jargon(menu, 'notion', menuAllowed).length > 0, 'an allowed phrase is allowed in its own folder only');
  ok(jargon(`${menu}\nThe item was reviewed.\n`, 'flighty', menuAllowed).some((x) => x.startsWith('AUDIT.md line 2 ')), 'an allowed phrase exempts itself, not the same words elsewhere');
  ok(jargon(`${menu}\nBuilt on boat.dev.\n`, 'flighty', menuAllowed).length === 1, 'an allowed phrase exempts nothing else in the file');
  ok(jargon('Nothing here.', 'flighty', menuAllowed).some((x) => x.includes('no longer says')), 'a stale allowed phrase fails');
  ok(jargon('A plain menu.', 'flighty', { flighty: ['A plain menu'] }).some((x) => x.includes('needs no exemption')), 'an allowed phrase with nothing to exempt fails');
  // An exemption is judged where the phrase stands, not on its words alone.
  ok(jargon('To bathe item by item.', 'x', { x: ['the item'] }).some((x) => x.includes('needs no exemption')), 'an allowed phrase that holds a match only out of context fails');
  ok(jargon('Not the item in Step 3.', 'x', { x: ['Not the item in Step'] }).some((x) => x.includes('"Step 3"')), 'an allowed phrase does not hide a match that runs past it');
  ok(jargon('Step the spec 3.', 'x', { x: ['the spec'] }).length === 0, 'masking an allowed phrase does not make a match of its own');
  ok(jargon(`${menu}\nPress the item in the flight menu.\n`, 'flighty', { flighty: ['not the item in the flight menu', 'the item in the flight menu'] }).some((x) => x.includes('inside')), 'an allowed phrase nested in another fails');
  ok(jargon('Checked in Step 3.', 'constructor').length === 1 && jargon('Checked in Step 3.', 'toString', AUDIT_JARGON_ALLOWED).length === 1, 'a folder named like an Object property has no exemptions');
  for (const [folder, phrases] of Object.entries(AUDIT_JARGON_ALLOWED)) {
    const audit = readFileSync(join(ROOT, folder, 'AUDIT.md'), 'utf8');
    ok(auditJargonProblems(folder, audit).length === 0, `${folder}/AUDIT.md passes with its allowed phrases (${auditJargonProblems(folder, audit).join('; ')})`);
    ok(auditJargonProblems(folder, audit, {}).length >= phrases.length, `${folder}/AUDIT.md fails without its allowed phrases`);
  }
  // No manifest string names a telemetry SDK: each word fails wherever the
  // telemetry guard would pass over it, a vendor's CLI, host and name pass,
  // and the words are the guard's own.
  {
    const guard = readFileSync(join(PILL, 'crates/hub/tests/tools/telemetry.rs'), 'utf8');
    const listed = guard.match(/^const SDK_WORDS: &\[&str\] = &\[\n((?: {4}"[^"\\]+",\n)+)\];$/m)?.[1].match(/(?<=")[^"\n]+(?=",\n)/g) ?? [];
    ok(listed.length > 0 && deepEqual(listed, TELEMETRY_SDK_WORDS), `TELEMETRY_SDK_WORDS is telemetry.rs's SDK_WORDS (${JSON.stringify(listed)})`);
    for (const word of TELEMETRY_SDK_WORDS) {
      ok(telemetrySdkProblems('x', { name: word }).some((x) => x.startsWith(`name names ${word},`)), `a manifest string that is ${word} fails`);
      ok(telemetrySdkProblems('x', { a: [{ b: `Uses ${word.toUpperCase()} here` }] }).some((x) => x.startsWith(`a[0].b names ${word},`)), `${word} fails at any depth, in any case, within a string`);
    }
    ok(telemetrySdkProblems('posthog-js', {}).length === 1, 'a folder named for an SDK fails');
    const names = ['posthog', 'hotjar', 'Statsig', '@sentry/cli', 'mcp.posthog.com', 'https://docs.sentry.io/product/sentry-mcp/', 'app.datadoghq.com', 'Mixpanel'];
    ok(names.every((name) => telemetrySdkProblems(name, { name, also: [name] }).length === 0), "a vendor's name, CLI or host passes");
    const m = JSON.parse(readFileSync(join(ROOT, 'posthog', 'pill-plugin.json'), 'utf8'));
    const says = () => checkPackage(join(ROOT, 'posthog'), 'posthog', m, JSON.parse(readFileSync(SCHEMA_PATH, 'utf8')), false).errors.filter((x) => x.includes('telemetry SDK'));
    ok(says().length === 0, `PostHog's manifest names no SDK (${says().join('; ')})`);
    m.about += ' Not posthog-js.';
    ok(says().length === 1, 'the audit refuses a shipped manifest that names an SDK');
  }
  // The eleven pill-legal built-ins pass their policy as shipped, and each
  // weakening is refused, on every one of them.
  for (const [folder, spec] of Object.entries(LEGAL)) {
    const shipped = JSON.parse(readFileSync(join(ROOT, folder, 'pill-plugin.json'), 'utf8'));
    const legalErrors = (mutate) => {
      const m = structuredClone(shipped);
      mutate(m);
      const errs = [];
      POLICIES[`dev.pill.${folder}`](m, (why) => errs.push(why));
      return errs;
    };
    ok(legalErrors(() => {}).length === 0, `${folder}'s shipped manifest passes its policy (${legalErrors(() => {}).join('; ')})`);
    const other = spec.group === 'gleif' ? 'wbl' : 'gleif';
    for (const [what, mutate, words] of [
      ['another command group', (m) => { m.runtime.args = [other]; }, 'runtime.args'],
      ['no command group', (m) => { delete m.runtime.args; }, 'runtime.args'],
      ['a group and a flag', (m) => { m.runtime.args = [spec.group, '--help']; }, 'runtime.args'],
      ['a Standard level', (m) => { m.runtime.capability_tiers = ['read_only', 'standard']; }, 'capability_tiers'],
      ['an extra Read-only command', (m) => { m.runtime.tier_subcommands.read_only.push(['help']); }, "Read-only level"],
      ['no Read-only allowlist', (m) => { delete m.runtime.tier_subcommands; }, "Read-only level"],
      ['a Standard allowlist', (m) => { m.runtime.tier_subcommands.standard = [['anything']]; }, "Read-only level"],
      ['an extra host', (m) => { m.permissions.network.push('example.com'); }, 'permissions exactly'],
      ['a missing host', (m) => { m.permissions.network.pop(); }, 'permissions exactly'],
      ['another sum', (m) => { m.install.sha256.linux_x86_64 = '0'.repeat(63) + '1'; }, 'v0.1.0 release exactly'],
      ['another version', (m) => { m.install.version = '0.1.1'; }, 'v0.1.0 release exactly'],
      ['another asset path', (m) => { m.install.asset_pattern = 'pill-legal'; }, 'v0.1.0 release exactly'],
      ['no Windows asset path', (m) => { delete m.install.asset_patterns; }, 'v0.1.0 release exactly'],
      ['self-updating', (m) => { m.install.no_auto_update = false; }, 'v0.1.0 release exactly'],
      ['another program', (m) => { m.runtime.command = 'pill-legal-dev'; }, 'runs pill-legal'],
      ['another repository', (m) => { m.upstream_repo = 'https://github.com/fork/pill-legal-cli'; }, 'MIT program'],
      ['a variable', (m) => { m.runtime.env_overrides = { HTTPS_PROXY: '' }; }, 'env_overrides'],
      ['opted in from elsewhere', (m) => { m.runtime.proxy_allowed = true; }, 'proxy_allowed'],
      ['a sign-in', (m) => { m.auth = { flow: 'api_key_guided', secrets: [{ name: 'key', env: 'KEY' }] }; }, 'auth.flow none'],
      ['shared profile folders', (m) => { m.profiles.isolation = 'config_dir_flag'; }, 'profiles exactly'],
      ['several profiles', (m) => { m.profiles.multi_profile = true; }, 'profiles exactly'],
      ['a files permission', (m) => { m.permissions.files = ['read']; }, 'permissions exactly'],
      ['an OS permission', (m) => { m.permissions.os_permissions = ['contacts']; }, 'permissions exactly'],
      ['an exec helper', (m) => { m.runtime.exec_helpers = ['git']; }, 'runtime holds only'],
      ['a pinned level flag', (m) => { m.runtime.tier_runtime = { read_only: { args: ['--x=y'] } }; }, 'runtime holds only'],
      ['an example of another group', (m) => { m.agent_hints.quick_examples.push(`pill-legal ${other} lookup x`); }, 'quick example'],
      ['an example of no allowed command', (m) => { m.agent_hints.quick_examples.push(`pill-legal ${spec.group} help`); }, 'quick example'],
      ['no CourtListener boundary', (m) => { m.agent_hints.recommend_when = 'Use for law.'; }, 'CourtListener'],
    ]) {
      const errs = legalErrors(mutate);
      ok(errs.some((why) => why.includes(words)), `${folder}: ${what} is refused (${JSON.stringify(errs)})`);
    }
  }
  // Contract adapters (F3): the schema and checkAdapters take a sound
  // adapter, and each refuses what the Rust validator refuses.
  {
    const adapterSchema = JSON.parse(readFileSync(opts.schema, 'utf8'));
    const template = JSON.parse(readFileSync(join(PILL, 'plugins/template-integration/pill-plugin.json'), 'utf8'));
    const cliBase = structuredClone(template);
    cliBase.provides = ['work.items@1'];
    cliBase.adapters = {
      'work.items@1': {
        version: '1.0.0',
        mode: 'read_write',
        refresh: { poll: 'deploys.failed' },
        ops: {
          list: {
            kind: 'cli',
            argv: ['deploys', 'list', { arg: '/limit', as: 'int', prefix: '--limit=' }, '--json'],
            result: { items: '/pages/*/items/*', next: '/next', id: '/id', rev: '/updated_at', fields: { title: '/name', state: { pointer: '/status', value_map: { failed: 'blocked', ok: 'done' }, default: 'open' } } },
          },
          set_state: {
            kind: 'cli',
            argv: ['deploys', 'set', { arg: '/id', as: 'id' }, { arg: '/state', as: 'enum', prefix: '--state=', map: { done: 'finished', in_progress: 'running' } }, { arg: '/expected_rev', as: 'cursor', prefix: 'rev=' }],
            result: { id: '/id', rev: '/updated_at', fields: { state: '/state' } },
            requires_ask: true,
            effect_override: 'external',
          },
        },
      },
    };
    const mcpBase = structuredClone(cliBase);
    mcpBase.runtime.mode = 'stdio_mcp';
    const pin = `sha256:${'a'.repeat(64)}`;
    mcpBase.adapters['work.items@1'] = {
      version: '2.10.0',
      mode: 'read_write',
      refresh: { poll: 'deploys.failed' },
      ops: {
        list: { kind: 'mcp', server: 'default', tool: 'list_items', tool_schema_sha256: pin, args: { limit: { arg: '/limit', as: 'int' }, scope: 'mine', deep: true, page: 1, after: null }, result: { items: '', id: '/id', fields: { title: '/title', state: { pointer: '/state' } } } },
        set_state: { kind: 'mcp', server: 'default', tool: 'issues.update', tool_schema_sha256: pin, args: { id: { arg: '/id', as: 'id' }, state: { arg: '/state', as: 'enum', map: { done: 'closed' } } }, result: {} },
      },
    };
    const adapterErrors = (base, mutate = () => {}) => {
      const m = structuredClone(base);
      mutate(m);
      const errs = [];
      // The whole manifest against the schema where it is the CLI template;
      // otherwise each adapter against its own definition.
      if (m.runtime.mode === 'cli') for (const e of validate(adapterSchema, adapterSchema, m)) errs.push(`schema ${e}`);
      else for (const [name, a] of Object.entries(m.adapters ?? {})) for (const e of validate(adapterSchema, adapterSchema.$defs.contract_adapter, a, `$.adapters.${name}`)) errs.push(`schema ${e}`);
      checkAdapters(m, (why) => errs.push(why));
      return errs;
    };
    ok(adapterErrors(cliBase).length === 0, `a sound CLI adapter passes (${adapterErrors(cliBase).join('; ')})`);
    ok(adapterErrors(mcpBase).length === 0, `a sound MCP adapter passes (${adapterErrors(mcpBase).join('; ')})`);
    const work = (m) => m.adapters['work.items@1'];
    for (const [what, mutate, words] of [
      ['a sound read_only adapter', (m) => { work(m).mode = 'read_only'; delete work(m).ops.set_state; }],
      ['a read_only list allowlisted with its inputs', (m) => { m.runtime.tier_subcommands = { read_only: [['deploys', 'list']], standard: [['deploys']] }; }],
      ['a nullable field defaulted to null', (m) => {
        m.provides = ['crm.pipeline@1'];
        m.adapters = { 'crm.pipeline@1': { version: '0.1.0', mode: 'read_only', ops: { list: { kind: 'cli', argv: ['deals'], result: { items: '', id: '/id', fields: { title: '/t', stage_id: '/s', amount_minor: { pointer: '/a', default: null }, currency: { default: 'EUR' } } } } } } };
      }],
      ['no adapter at all', (m) => { delete m.provides; delete m.adapters; }],
      ['a CLI write that says its lost compare-and-set', (m) => { work(m).ops.set_state.conflict = { exit_codes: [4], text_contains: ['Precondition Failed'], json_pointer: '/error/code', json_values: ['412'] }; }],
      ['a lone-`-` prefixed map value', (m) => { work(m).ops.set_state.argv[3].map.done = '-closed'; }],
      // Review M6: limits count characters, never bytes: non-ASCII text at
      // each limit passes the schema and checkAdapters alike.
      ['a literal of 4096 non-ASCII characters', (m) => { work(m).ops.list.argv.push('é'.repeat(4096)); }],
      ['a map value of 128 non-ASCII characters', (m) => { work(m).ops.set_state.argv[3].map.done = 'é'.repeat(128); }],
      ['a value_map key of 128 non-ASCII characters', (m) => { work(m).ops.list.result.fields.state.value_map['é'.repeat(128)] = 'done'; }],
      ['a non-ASCII pointer of 256 characters', (m) => { work(m).ops.list.result.rev = `/${'é'.repeat(255)}`; }],
    ]) ok(adapterErrors(cliBase, mutate).length === 0, `adapters: ${what} passes (${adapterErrors(cliBase, mutate).join('; ')})`);
    for (const [what, base, mutate, words] of [
      ['provides without its adapter', cliBase, (m) => { delete m.adapters; }, 'but adapters has no `work.items@1`'],
      ['an orphan adapter', cliBase, (m) => { m.provides = []; }, 'but provides does not name it'],
      ['provides twice', cliBase, (m) => { m.provides.push('work.items@1'); }, 'provides lists an entry twice'],
      ['an unknown major', cliBase, (m) => { m.provides = ['work.items@2']; m.adapters = { 'work.items@2': work(m) }; }, 'is no contract this hub serves'],
      ['read_write on a contract with no write', cliBase, (m) => {
        m.provides = ['accounting.ledger@1'];
        m.adapters = { 'accounting.ledger@1': { version: '1.0.0', mode: 'read_write', ops: { list: { kind: 'cli', argv: ['entries'], result: { items: '', id: '/id', fields: { posted_on: '/d', account_ref: '/a', amount_minor: '/m', currency: { default: 'EUR' } } } } } } };
      }, 'mode is read_only: accounting.ledger@1 has no write'],
      ['no list', cliBase, (m) => { delete work(m).ops.list; }, 'ops has `list`'],
      ['a read_write adapter without its write', cliBase, (m) => { delete work(m).ops.set_state; }, 'a read_write adapter writes'],
      ['a write on a read_only adapter', cliBase, (m) => { work(m).mode = 'read_only'; }, 'a read_only adapter has no write'],
      ['an unknown op', cliBase, (m) => { work(m).ops.archive = structuredClone(work(m).ops.list); }, 'ops.archive is no op of work.items@1'],
      ['another contract\'s op', cliBase, (m) => { work(m).ops.triage = structuredClone(work(m).ops.set_state); }, 'ops.triage is no op of work.items@1'],
      ['a `transform` in an adapter', cliBase, (m) => { work(m).transform = 'jq .'; }, 'transform'],
      ['a `transform` in an op', cliBase, (m) => { work(m).ops.list.transform = 'jq .'; }, 'transform'],
      ['an unknown mode', cliBase, (m) => { work(m).mode = 'write_only'; }, 'write_only'],
      ['effect_override on list', cliBase, (m) => { work(m).ops.list.effect_override = 'costly'; }, '`list` only reads'],
      ['requires_ask on list', cliBase, (m) => { work(m).ops.list.requires_ask = true; }, '`list` only reads'],
      ['an unknown effect', cliBase, (m) => { work(m).ops.set_state.effect_override = 'loud'; }, 'loud'],
      ['refresh naming a missing trigger', cliBase, (m) => { work(m).refresh.poll = 'deploys.gone'; }, '`deploys.gone` is no trigger of this integration'],
      ['refresh naming a trigger of the other kind', cliBase, (m) => { work(m).refresh = { stream: 'deploys.failed' }; }, '`deploys.failed` is a poll trigger'],
      ['refresh naming nothing', cliBase, (m) => { work(m).refresh = {}; }, 'names a `stream`, a `poll` or both'],
      ['a two-part version', cliBase, (m) => { work(m).version = '1.0'; }, '`MAJOR.MINOR.PATCH`'],
      ['a leading-zero version', cliBase, (m) => { work(m).version = '01.0.0'; }, '`MAJOR.MINOR.PATCH`'],
      ['a cli op on an MCP runtime', mcpBase, (m) => { work(m).ops.list = structuredClone(work(cliBase).ops.list); }, 'is `cli`, but the runtime is no program run once per call'],
      ['an mcp op on a CLI runtime', cliBase, (m) => { work(m).ops.list = structuredClone(work(mcpBase).ops.list); }, 'is `mcp`, but the runtime is no MCP server'],
      ['an empty argv', cliBase, (m) => { work(m).ops.list.argv = []; }, 'argv is 1 to 48 words'],
      ['an argv of 49 words', cliBase, (m) => { work(m).ops.list.argv = ['deploys', ...Array(48).fill('--json')]; }, 'argv is 1 to 48 words'],
      ['an argv led by an input', cliBase, (m) => { work(m).ops.list.argv.unshift({ arg: '/limit', as: 'int' }); }, 'argv starts with a fixed word'],
      ['an empty literal', cliBase, (m) => { work(m).ops.list.argv.push(''); }, 'is 1 to 4096 characters, no control character'],
      ['a literal with a newline', cliBase, (m) => { work(m).ops.list.argv.push('a\nb'); }, 'is 1 to 4096 characters, no control character'],
      ['a literal of 4097 characters', cliBase, (m) => { work(m).ops.list.argv.push('é'.repeat(4097)); }, 'is 1 to 4096 characters, no control character'],
      ['an MCP literal of 4097 characters', mcpBase, (m) => { work(m).ops.list.args.scope = 'é'.repeat(4097); }, 'is at most 4096 characters, no control character'],
      ['`/limit` on a write', cliBase, (m) => { work(m).ops.set_state.argv.push({ arg: '/limit', as: 'int' }); }, 'is no input of `set_state`'],
      ['`/id` on list', cliBase, (m) => { work(m).ops.list.argv.push({ arg: '/id', as: 'id' }); }, 'is no input of `list`'],
      ['`/limit` as text', cliBase, (m) => { work(m).ops.list.argv[2].as = 'text'; }, 'does not fit `/limit`'],
      ['`/id` as cursor', cliBase, (m) => { work(m).ops.set_state.argv[2].as = 'cursor'; }, 'does not fit `/id`'],
      ['an enum param as text', cliBase, (m) => { delete work(m).ops.set_state.argv[3].map; work(m).ops.set_state.argv[3].as = 'text'; }, 'does not fit `/state`'],
      ['json in a CLI word', cliBase, (m) => {
        m.provides = ['storage.kv@1'];
        m.adapters = { 'storage.kv@1': { version: '1.0.0', mode: 'read_write', ops: { list: { kind: 'cli', argv: ['kv'], result: { items: '', id: '/id', fields: { key: '/k', value: '/v' } } }, put: { kind: 'cli', argv: ['kv', 'put', { arg: '/id', as: 'id' }, { arg: '/key', as: 'text' }, { arg: '/value', as: 'json' }], result: {} } } } };
      }, 'a CLI word never takes `json`'],
      ['a flag prefix not ending in `=`', cliBase, (m) => { work(m).ops.list.argv[2].prefix = '--limit'; }, 'a flag\'s (`--state=`) ends in `=`'],
      ['a prefix on an MCP argument', mcpBase, (m) => { work(m).ops.list.args.limit.prefix = 'n='; }, 'prefix is for a CLI word alone'],
      ['a map on a non-enum input', cliBase, (m) => { work(m).ops.list.argv[2].map = { open: 'x' }; }, 'map is for an `enum` input alone'],
      ['a map naming no contract word', cliBase, (m) => { work(m).ops.set_state.argv[3].map.closed = 'x'; }, 'map names `closed`, no word of `/state`'],
      ['a `-`-led map value without a prefix', cliBase, (m) => { delete work(m).ops.set_state.argv[3].prefix; work(m).ops.set_state.argv[3].map.done = '-closed'; }, 'never a flag'],
      ['a map value of 129 characters', cliBase, (m) => { work(m).ops.set_state.argv[3].map.done = 'é'.repeat(129); }, 'is 1 to 128 characters'],
      ['a value_map key of 129 characters', cliBase, (m) => { work(m).ops.list.result.fields.state.value_map['é'.repeat(129)] = 'done'; }, 'has a key of 1 to 128 characters'],
      ['a write not passing its param', cliBase, (m) => { work(m).ops.set_state.argv.splice(3, 1); }, 'never passes `/state`'],
      ['a write not passing `/id`', mcpBase, (m) => { delete work(m).ops.set_state.args.id; }, 'never passes `/id`'],
      ['a list not allowed at read_only', cliBase, (m) => { m.runtime.tier_subcommands = { read_only: [['deploys', 'status']] }; }, 'argv is not allowed at read_only'],
      ['a write not allowed at standard', cliBase, (m) => { m.runtime.tier_subcommands = { standard: [['deploys', 'list']] }; }, 'argv is not allowed at standard'],
      ['a write with no standard level offered', cliBase, (m) => { m.runtime.capability_tiers = ['read_only']; }, 'the runtime offers no standard level for it'],
      ['a blocked subcommand', cliBase, (m) => { m.runtime.blocked_subcommands.push(['deploys', 'set']); }, 'argv runs a blocked subcommand'],
      ['a blocked subcommand behind a flag', cliBase, (m) => { work(m).ops.list.argv = ['deploys', '--json', 'listen']; m.runtime.blocked_subcommands.push(['deploys', 'listen']); }, 'argv runs a blocked subcommand'],
      ['an unknown MCP server', mcpBase, (m) => { work(m).ops.list.server = 'other'; }, '`other` is `default` or one of `runtime.remote_mcp_servers`'],
      ['a bad tool name', mcpBase, (m) => { work(m).ops.list.tool = 'list items'; }, 'is 1 to 64 of `A-Za-z0-9_.-`'],
      ['no tool_schema_sha256', mcpBase, (m) => { delete work(m).ops.list.tool_schema_sha256; }, 'pins the tool\'s input schema'],
      ['an uppercase tool_schema_sha256', mcpBase, (m) => { work(m).ops.list.tool_schema_sha256 = `sha256:${'A'.repeat(64)}`; }, 'is `sha256:` and 64 lowercase hex'],
      ['a bad MCP argument name', mcpBase, (m) => { work(m).ops.list.args['1st'] = 'x'; }, 'args.1st is no argument name'],
      ['an object MCP literal', mcpBase, (m) => { work(m).ops.list.args.filter = { q: 'x' }; }, 'is a scalar or one input'],
      ['a list without items', cliBase, (m) => { delete work(m).ops.list.result.items; }, 'items names where `list`\'s rows are'],
      ['a list without id', cliBase, (m) => { delete work(m).ops.list.result.id; }, 'id names each row\'s id'],
      ['a write with items', cliBase, (m) => { work(m).ops.set_state.result.items = ''; }, 'a write gives one row, never `items` or `next`'],
      ['a write with next', cliBase, (m) => { work(m).ops.set_state.result.next = '/next'; }, 'a write gives one row, never `items` or `next`'],
      ['a list missing a required field', cliBase, (m) => { delete work(m).ops.list.result.fields.state; }, 'requires it of every row'],
      ['a field the contract lacks', cliBase, (m) => { work(m).ops.list.result.fields.owner = '/owner'; }, 'fields.owner is no field of work.items@1'],
      ['`*` in a non-items pointer', cliBase, (m) => { work(m).ops.list.result.id = '/items/*/id'; }, 'is no JSON pointer an adapter may name'],
      ['`*` in a field pointer', cliBase, (m) => { work(m).ops.list.result.fields.title = '/*'; }, 'is no JSON pointer an adapter may name'],
      ['a pointer with a bad escape', cliBase, (m) => { work(m).ops.list.result.rev = '/a~2b'; }, 'is no JSON pointer an adapter may name'],
      ['a pointer not `/`-led', cliBase, (m) => { work(m).ops.list.result.rev = 'updated_at'; }, 'is no JSON pointer an adapter may name'],
      ['a pointer over 256 characters', cliBase, (m) => { work(m).ops.list.result.rev = `/${'a'.repeat(256)}`; }, 'is no JSON pointer an adapter may name'],
      ['a non-ASCII pointer over 256 characters', cliBase, (m) => { work(m).ops.list.result.rev = `/${'é'.repeat(256)}`; }, 'is no JSON pointer an adapter may name'],
      ['a mapped field with neither pointer nor default', cliBase, (m) => { work(m).ops.list.result.fields.state = { value_map: { ok: 'done' } }; }, 'names a `pointer`, a `default` or both'],
      ['a value_map to no contract word', cliBase, (m) => { work(m).ops.list.result.fields.state.value_map.ok = 'finished'; }, 'value_map[ok] is one of'],
      ['a default of the wrong kind', cliBase, (m) => { work(m).ops.list.result.fields.state.default = 'later'; }, 'default is one of'],
      ['a null default for a required field', cliBase, (m) => { work(m).ops.list.result.fields.title = { pointer: '/name', default: null }; }, 'default is not text'],
      ['a text default with a control character', cliBase, (m) => { work(m).ops.list.result.fields.title = { pointer: '/name', default: 'a\u0007b' }; }, 'is 1 to 512 characters, no control character'],
      ['a conflict on list', cliBase, (m) => { work(m).ops.list.conflict = { exit_codes: [1] }; }, '`list` only reads, and has no compare-and-set to lose'],
      ['a conflict on a write not passing `/expected_rev`', cliBase, (m) => { work(m).ops.set_state.argv.pop(); work(m).ops.set_state.conflict = { exit_codes: [1] }; }, 'only where it passes `/expected_rev`'],
      ['a conflict naming no matcher', cliBase, (m) => { work(m).ops.set_state.conflict = {}; }, 'names at least one of'],
      ['a conflict on exit code 0', cliBase, (m) => { work(m).ops.set_state.conflict = { exit_codes: [0] }; }, 'non-zero exit codes'],
      ['a conflict naming an exit code twice', cliBase, (m) => { work(m).ops.set_state.conflict = { exit_codes: [4, 4] }; }, 'non-zero exit codes, none twice'],
      ['a conflict with nine exit codes', cliBase, (m) => { work(m).ops.set_state.conflict = { exit_codes: [1, 2, 3, 4, 5, 6, 7, 8, 9] }; }, 'non-zero exit codes'],
      ['an MCP error code on a CLI write', cliBase, (m) => { work(m).ops.set_state.conflict = { error_codes: [-32000] }; }, 'error_codes are an MCP op\'s alone'],
      ['an exit code on an MCP write', mcpBase, (m) => { work(m).ops.set_state.args.rev = { arg: '/expected_rev', as: 'cursor' }; work(m).ops.set_state.conflict = { exit_codes: [1] }; }, 'exit_codes are a CLI op\'s alone'],
      ['an empty conflict word', cliBase, (m) => { work(m).ops.set_state.conflict = { text_contains: [''] }; }, 'text_contains is at most 8 words'],
      ['a conflict word of 129 characters', cliBase, (m) => { work(m).ops.set_state.conflict = { text_contains: ['é'.repeat(129)] }; }, 'text_contains is at most 8 words'],
      ['a conflict pointer without values', cliBase, (m) => { work(m).ops.set_state.conflict = { json_pointer: '/error' }; }, 'json_pointer and json_values go together'],
      ['conflict values without a pointer', cliBase, (m) => { work(m).ops.set_state.conflict = { json_values: ['STALE'] }; }, 'json_pointer and json_values go together'],
      ['a wildcard conflict pointer', cliBase, (m) => { work(m).ops.set_state.conflict = { json_pointer: '/errors/*/type', json_values: ['STALE'] }; }, 'is no JSON pointer an adapter may name'],
      ['an unknown conflict matcher', cliBase, (m) => { work(m).ops.set_state.conflict = { regex: '.*' }; }, 'regex'],
    ]) {
      const errs = adapterErrors(base, mutate);
      ok(errs.some((why) => why.includes(words)), `adapters: ${what} is refused with ${JSON.stringify(words)} (${JSON.stringify(errs)})`);
    }
    // Each field kind, as view_contracts::FieldKind::check reads it.
    for (const [kind, good, bad] of [
      [{ type: 'int_string' }, ['0', '-1250', '123456789012345678'], ['-0', '007', '12.5', '', '1234567890123456789', 5]],
      [{ type: 'date' }, ['2026-12-01'], ['2026-13-01', '2026-12-32', '2026-1-01', '20261201']],
      [{ type: 'utc_time' }, ['2026-12-19T10:00:00Z'], ['2026-12-19T10:00:00+01:00', '2026-12-19T24:00:00Z', '2026-12-19 10:00:00Z']],
      [{ type: 'currency' }, ['EUR'], ['eur', 'EURO']],
      [{ type: 'mime' }, ['image/png', 'application/vnd.api+json'], ['image', 'Image/png', 'a/b/c']],
      [{ type: 'opaque_ref' }, ['acct:1', 'a/b-c.d'], ['a b', '', 'x'.repeat(257)]],
      [{ type: 'cells' }, [{ a: 1, b: 'x', c: null, d: true }], [{ A: 1 }, { a: [1] }, 'x']],
      [{ type: 'bool' }, [true, false], ['true', 1]],
      [{ type: 'json' }, [{ any: [1] }, 'x'], ['x'.repeat(64 * 1024)]],
      [{ type: 'text', most: 3 }, ['abc', 'éé'], ['', 'abcd', 'a\tb']],
    ]) {
      for (const v of good) ok(fieldKindProblem(kind, v) === null, `field kind ${kind.type} takes ${JSON.stringify(v).slice(0, 40)}`);
      for (const v of bad) ok(fieldKindProblem(kind, v) !== null, `field kind ${kind.type} refuses ${JSON.stringify(v).slice(0, 40)}`);
    }
    for (const [p, wild, want] of [['', false, true], ['/', false, true], ['/a~0b~1c', false, true], ['/**', false, true], ['/a*', false, true], ['/*', false, false], ['/*', true, true], ['/a~', false, false], ['a', true, false], ['/a\u0000', true, false]]) ok(adapterPointerOk(p, wild) === want, `adapterPointerOk(${JSON.stringify(p)}, ${wild}) is ${want}`);
    // The schema reads pointers as adapterPointerOk does.
    for (const [p, def] of [['/*', 'adapter_pointer'], ['/a~2', 'adapter_pointer'], ['x', 'adapter_items_pointer'], ['/a~', 'adapter_items_pointer']]) ok(validate(adapterSchema, adapterSchema.$defs[def], p).length > 0, `schema ${def} refuses ${JSON.stringify(p)}`);
    for (const [p, def] of [['', 'adapter_pointer'], ['/**/a*', 'adapter_pointer'], ['/x/*/y/*', 'adapter_items_pointer']]) ok(validate(adapterSchema, adapterSchema.$defs[def], p).length === 0, `schema ${def} takes ${JSON.stringify(p)}`);
    for (const [prefix, want] of [['id=', true], ['--state=', true], ['-=', true], ['-', false], ['--state', false], ['', false], ['a'.repeat(33), false], ['a b', false]]) ok((validate(adapterSchema, adapterSchema.$defs.arg_ref.properties.prefix, prefix).length === 0) === want, `schema prefix ${JSON.stringify(prefix)} is ${want ? 'taken' : 'refused'}`);
    for (const [v, want] of [['1.0.0', true], ['0.0.0', true], ['10.20.30', true], ['1.0', false], ['01.0.0', false], ['1.0.0-rc.1', false], ['1234567890.0.0', false]]) {
      ok(isSemver(v) === want, `isSemver(${v}) is ${want}`);
      ok((validate(adapterSchema, adapterSchema.$defs.contract_adapter.properties.version, v).length === 0) === want, `schema version ${v} is ${want ? 'taken' : 'refused'}`);
    }
  }
  // Read-only on the scanners and `gh`: a dropped fence, a group listed whole, a write listed or a read dropped is caught.
  const READ_ONLY_REFUSED = {
    github: [['repo'], ['repo', 'delete'], ['gist', 'create'], ['release', 'delete']],
    trivy: [['kubernetes'], ['plugin']], opengrep: [['ci']], zizmor: [['.github']],
  };
  for (const id of Object.keys(READ_ONLY_HELD)) {
    const folder = id.replace('dev.pill.', '');
    const shipped = JSON.parse(readFileSync(join(ROOT, folder, 'pill-plugin.json'), 'utf8'));
    const said = (mutate) => { const m = structuredClone(shipped); mutate(m); const errs = []; POLICIES[id](m, (why) => errs.push(why)); return errs; };
    ok(said(() => {}).length === 0, `${folder}: its Read-only level passes as shipped (${JSON.stringify(said(() => {}))})`);
    ok(said((m) => { delete m.runtime.tier_subcommands; }).some((why) => why.includes('lists what Read-only may run')), `${folder}: no Read-only list is caught`);
    for (const [sub, flag] of READ_ONLY_HELD[id].flags) ok(said((m) => { m.runtime.blocked_flags = m.runtime.blocked_flags.filter((f) => f.flag !== flag); }).some((why) => why.includes([...sub, flag].join(' '))), `${folder}: Read-only without ${flag} blocked is caught`);
    ok(said((m) => { m.runtime.tier_subcommands.read_only.pop(); }).some((why) => why.includes('lists it')), `${folder}: a read dropped from its Read-only list is caught`);
    for (const words of READ_ONLY_REFUSED[folder]) ok(said((m) => { m.runtime.tier_subcommands.read_only.push(words); }).some((why) => why.includes('may not run')), `${folder}: ${JSON.stringify(words)} at Read-only is caught`);
  }
  // One install block across the eleven, so they share the node's program.
  {
    const legal = Object.keys(LEGAL).map((folder) => [folder, JSON.parse(readFileSync(join(ROOT, folder, 'pill-plugin.json'), 'utf8'))]);
    ok(sharedProgramProblems(legal).length === 0, 'the pill-legal built-ins pin one install');
    legal[3][1].install.version = '0.1.1';
    ok(sharedProgramProblems(legal).length === legal.length, 'a drifted pill-legal install is caught on every folder');
  }
  // Provenance: what upstream publishes, and never `none` for a failed lookup.
  {
    // GitHub's bundles are raw Snappy: literals, then copies that overlap.
    const literal = (text) => {
      const b = Buffer.from(text);
      const size = [];
      for (let n = b.length; ; n = Math.floor(n / 128)) {
        size.push(n < 128 ? n : (n % 128) | 128);
        if (n < 128) break;
      }
      const len = Buffer.alloc(3);
      len.writeUIntLE(b.length - 1, 0, 3);
      return Buffer.concat([Buffer.from(size), Buffer.from([62 << 2]), len, b]);
    };
    ok(unsnappy(Buffer.from([12, 8, 97, 98, 99, 21, 3])).toString() === 'abcabcabcabc', 'snappy: an overlapping copy');
    ok(unsnappy(Buffer.from([8, 8, 97, 98, 99, (5 - 1) << 2 | 2, 3, 0])).toString() === 'abcabcab', 'snappy: a copy with a two-byte offset');
    ok(unsnappy(literal('x'.repeat(70_000))).length === 70_000, 'snappy: a long literal');
    for (const [what, bytes] of [['a cut literal', [12, 8, 97]], ['a copy before the start', [4, 1, 3]], ['a zero offset', [5, 0, 97, 1, 0]], ['too short', [5, 0, 97]], ['too long', [1, 8, 97, 98, 99]], ['no length', [255]], ['a huge size', [255, 255, 255, 255, 15, 0, 97]]]) {
      let threw = false;
      try {
        unsnappy(Buffer.from(bytes));
      } catch {
        threw = true;
      }
      ok(threw, `snappy: ${what} is refused`);
    }
    const SHA = 'a'.repeat(64), SHA2 = 'b'.repeat(64);
    const slsa = 'https://slsa.dev/provenance/v1';
    const releaseType = 'https://in-toto.io/attestation/release/v0.2';
    const b64 = (v) => Buffer.from(JSON.stringify(v)).toString('base64');
    const bundle = (predicateType, shas = [SHA, SHA2], predicate = { buildDefinition: { externalParameters: { workflow: { repository: 'https://github.com/o/tool', path: '.github/workflows/release.yml', ref: 'refs/tags/v1.0.0' } } } }) => ({ dsseEnvelope: { payload: b64({ _type: 'https://in-toto.io/Statement/v1', subject: shas.map((sha256) => ({ name: 'f', digest: { sha256 } })), predicateType, predicate }) } });
    const at = 'https://github.com/o/tool/releases/download/v1.0.0/';
    const gh = (over = {}) => ({ folder: 'tool', manifest: { id: 'dev.pill.tool', name: 'Tool', upstream_repo: 'https://github.com/o/tool', install: { strategy: 'github_release', version: '1.0.0', download_urls: { linux_x86_64: `${at}tool-linux.tar.gz`, darwin_arm64: `${at}tool-darwin.tar.gz` }, sha256: { linux_x86_64: SHA, darwin_arm64: SHA2 }, ...over } }, errors: [], warnings: [] });
    const yes = (json) => ({ ok: true, status: 200, json, next: null });
    const no = (status, json = null) => ({ ok: false, status, json, next: null });
    const files = ['tool-linux.tar.gz', 'tool-darwin.tar.gz'];
    // `attest(url)` answers an attestation lookup; `names` is the release.
    const github = (attest, names = files, asked = []) => async (url, init) => {
      asked.push([url, init]);
      if (url.includes('/attestations/sha256:')) return attest(url);
      if (url.includes('/releases?')) return yes([{ tag_name: 'v1.0.0', assets: names.map((name) => ({ name })) }]);
      return no(404);
    };
    const look = async (e, http) => {
      await provenance([e], http);
      return e.provenance;
    };
    const listed = (...bundles) => () => yes({ attestations: bundles.map((b) => ({ bundle: b })) });

    let p = await look(gh(), github(listed(bundle(slsa), bundle(releaseType))));
    ok(p.status === 'attested' && p.attestations === 4 && p.predicate_types.join() === `${slsa},${releaseType}` && p.workflows.join() === 'o/tool/.github/workflows/release.yml@refs/tags/v1.0.0' && p.assets.length === 2 && !p.errors.length, `SLSA v1 on every file is attested (${JSON.stringify(p)})`);
    p = await look(gh(), github(listed(bundle('https://slsa.dev/provenance/v0.2', undefined, { invocation: { configSource: { uri: 'git+https://github.com/o/tool@refs/tags/v1', entryPoint: 'build.yml' } } }))));
    ok(p.status === 'attested' && p.workflows.join() === 'o/tool@refs/tags/v1 build.yml', 'SLSA v0.2 is attested');
    // GitHub's answer today: no inline bundle, a signed address to a Snappy file.
    let asked = [];
    let signed = 0;
    const stored = github(() => yes({ attestations: [{ bundle: null, bundle_url: `https://blobs.example/1.json.sn?sig=SECRET${signed++}` }] }), files, asked);
    p = await look(gh(), async (url, init) => {
      if (!url.startsWith('https://blobs.example/')) return stored(url, init);
      asked.push([url, init]);
      return { ok: true, status: 200, body: literal(JSON.stringify(bundle(slsa))) };
    });
    const blobs = asked.filter(([u]) => u.startsWith('https://blobs.example/'));
    ok(p.status === 'attested' && blobs.length === 1 && blobs[0][1].most === BUNDLE_MOST && !blobs[0][1].headers, `a stored bundle is read once, without the GitHub token (${JSON.stringify(p.errors)})`);
    for (const [what, blob] of [['HTTP 403', async () => no(403)], ['a network error', async (url) => { throw new Error(`${url}: reset`); }], ['bad Snappy', async () => ({ ok: true, status: 200, body: Buffer.from([9, 9]) })], ['too many bytes', async () => ({ ok: true, status: 200, body: null })]]) {
      p = await look(gh(), (url, init) => (url.startsWith('https://blobs.example/') ? blob(url) : stored(url, init)));
      ok(p.status === 'unknown' && p.errors.length > 0 && !JSON.stringify(p).includes('SECRET'), `a bundle with ${what} is unknown and never repeats its signed address (${JSON.stringify(p.errors)})`);
    }
    p = await look(gh(), github(listed(bundle(releaseType))));
    ok(p.status === 'none' && p.predicate_types.join() === releaseType && p.summary.includes('other attestations only'), "GitHub's own release attestation is not provenance");
    p = await look(gh(), github(listed(bundle(slsa, ['c'.repeat(64)]))));
    ok(p.status === 'unknown' && p.attestations === 0, 'an attestation of another file never counts');
    for (const [what, attest] of [['404', () => no(404)], ['an empty list', () => yes({ attestations: [] })]]) {
      p = await look(gh(), github(attest));
      ok(p.status === 'none' && !p.errors.length, `${what} is none`);
    }
    for (const [what, attest] of [['500', () => no(500)], ['403', () => no(403, { message: 'Forbidden' })], ['no list', () => yes({})], ['a network error', () => { throw new Error('ECONNRESET'); }]]) {
      p = await look(gh(), github(attest));
      ok(p.status === 'unknown' && p.errors.length > 0, `${what} is unknown, never none`);
    }
    // The worst file decides.
    p = await look(gh(), github((url) => (url.includes(SHA) ? yes({ attestations: [{ bundle: bundle(slsa) }] }) : no(404))));
    ok(p.status === 'none' && p.summary.startsWith('1/2 files') && p.assets.map((a) => a.status).join() === 'attested,none', `one attested file of two is not attested (${p.summary})`);
    p = await look(gh(), github((url) => (url.includes(SHA) ? yes({ attestations: [{ bundle: bundle(slsa) }] }) : no(500))));
    ok(p.status === 'unknown', 'one unread file of two is unknown');
    // Sigstore and SLSA files on the release.
    p = await look(gh(), github(() => no(404), [...files, 'tool-linux.tar.gz.sigstore.json', 'tool-darwin.tar.gz.sigstore.json']));
    ok(p.status === 'sigstore_asset' && p.sidecars.length === 2, `.sigstore.json beside each file (${JSON.stringify(p)})`);
    p = await look(gh(), github(() => no(404), [...files, 'tool-linux.tar.gz.sigstore.json']));
    ok(p.status === 'none', 'a .sigstore.json for one file does not cover the other');
    p = await look(gh(), github(() => no(500), [...files, 'checksums.txt.sigstore.json']));
    ok(p.status === 'unknown', 'a failed attestation lookup stays unknown beside a sidecar');
    const plain = [...files, 'tool-linux.tar.gz.sbom.json', 'checksums.txt'];
    for (const [sidecar, want] of [['tool-linux.tar.gz.intoto.jsonl', [files[0]]], ['tool-linux.tar.gz-kms.sigstore.json', [files[0]]], ['tool-linux.tar.gz.sbom.json.sigstore.json', [plain[2]]], ['tool-darwin.sigstore.json', [files[1]]], ['checksums.txt.sigstore.json', plain], ['SHA256SUMS.sigstore.json', plain], ['multiple.intoto.jsonl', []], ['sbom.intoto.jsonl', []]]) ok(sidecarNames(sidecar, plain).join() === want.join(), `${sidecar} is for ${want.join() || 'what it names'} (${sidecarNames(sidecar, plain).join()})`);
    // A name that says nothing: what it names inside decides.
    const loose = async (answer, name = 'multiple.intoto.jsonl', seen = []) => look(gh(), async (url, init) => {
      if (url.startsWith('https://github.com/')) {
        seen.push([url, init]);
        return answer();
      }
      return github(() => no(404), [...files, name])(url, init);
    });
    const jsonl = (...docs) => () => ({ ok: true, status: 200, body: Buffer.from(docs.map((d) => JSON.stringify(d)).join('\n') + '\n') });
    asked = [];
    p = await loose(jsonl(bundle(slsa, [SHA]).dsseEnvelope, bundle(slsa, [SHA2])), undefined, asked);
    ok(p.status === 'sigstore_asset' && p.sidecars.join() === 'multiple.intoto.jsonl' && asked.length === 1 && asked[0][0] === `${at}multiple.intoto.jsonl` && asked[0][1].most === BUNDLE_MOST && !asked[0][1].headers, `a sidecar naming every pinned file counts, read once and without the token (${JSON.stringify(p)})`);
    const direct = (sha) => ({ messageSignature: { messageDigest: { algorithm: 'SHA2_256', digest: Buffer.from(sha, 'hex').toString('base64') } } });
    ok(sidecarSums(JSON.stringify(direct(SHA), null, 2)).has(SHA), 'a bundle that signs a file directly names it');
    for (const [what, answer, want, name] of [['naming another file', jsonl(bundle(slsa, ['c'.repeat(64)])), 'none', 'sbom.intoto.jsonl'], ['naming one of two files', jsonl(bundle(slsa, [SHA])), 'none'], ['signing another file', jsonl(direct('c'.repeat(64))), 'none', 'other.sigstore.json'], ['with HTTP 500', () => no(500), 'unknown'], ['too large', () => ({ ok: true, status: 200, body: null }), 'unknown'], ['that is not JSON', () => ({ ok: true, status: 200, body: Buffer.from('<html>') }), 'unknown']]) {
      p = await loose(answer, name);
      const need = exitCode(summarize([{ errors: [], provenance: p }]), { offline: false, requireProvenance: true }, [{ errors: [], provenance: p }]);
      ok(p.status === want && need === (want === 'none' ? 6 : 4), `a sidecar ${what} is ${want} and never satisfies --require-provenance (${p.status}, exit ${need})`);
    }
    const noRelease = (attest) => async (url) => (url.includes('/attestations/') ? attest() : no(500));
    ok((await look(gh(), noRelease(() => no(404)))).status === 'unknown', 'an unread release list is unknown, never none');
    ok((await look(gh(), noRelease(listed(bundle(slsa))))).status === 'attested', 'an unread release list does not undo an attestation');
    asked = [];
    p = await look(gh(), async (url) => {
      asked.push(url);
      if (url.includes('/attestations/')) return no(404);
      return url.includes('/releases?') ? yes([]) : yes({ tag_name: 'v1.0.0', assets: [{ name: 'checksums.txt.sigstore.json' }, ...files.map((name) => ({ name }))] });
    });
    ok(p.status === 'sigstore_asset' && asked.includes('https://api.github.com/repos/o/tool/releases/tags/v1.0.0'), 'an older release is read by its tag');
    // The rate limit: nothing more is asked, and nothing reads as none.
    for (const [what, answer] of [['used up', no(403, { message: 'API rate limit exceeded' })], ['429', no(429)], ['nearly used up', { ...yes({ attestations: [] }), remaining: GH_RESERVE }]]) {
      asked = [];
      p = await look(gh(), github(() => answer, files, asked));
      ok(p.status === 'unknown' && asked.length === 2, `the rate limit ${what} stops the lookups (${asked.length} asked)`);
    }
    const vendor = () => gh({ download_urls: { linux_x86_64: 'https://get.example.com/tool.tar.gz' }, sha256: { linux_x86_64: SHA } });
    p = await look(vendor(), github(listed(bundle(slsa))));
    ok(p.status === 'attested' && p.repo === 'o/tool', "a vendor's download is looked up in its GitHub repository");
    // A mirror beside upstream: each file is looked up on its own release.
    const mirrorAt = 'https://github.com/m/tool-mirror/releases/download/v1.0.0-m.1/';
    const mixed = () => gh({ download_urls: { linux_x86_64: `${at}tool-linux.tar.gz`, linux_arm64: `${at}tool-arm.tar.gz`, windows_x86_64: `${mirrorAt}tool-win.zip` }, sha256: { linux_x86_64: SHA, linux_arm64: 'c'.repeat(64), windows_x86_64: SHA2 } });
    const two = ({ upstream = ['tool-linux.tar.gz', 'tool-arm.tar.gz'], mirror = () => yes([{ tag_name: 'v1.0.0-m.1', assets: [{ name: 'tool-win.zip' }] }]), attest = () => no(404) } = {}) => async (url) => {
      asked.push(url);
      if (url.includes('/attestations/')) return attest(url);
      if (url.startsWith('https://api.github.com/repos/m/tool-mirror/releases')) return mirror(url);
      return url.startsWith('https://api.github.com/repos/o/tool/releases?') ? yes([{ tag_name: 'v1.0.0', assets: upstream.map((name) => ({ name })) }]) : no(500);
    };
    const on = (platform) => p.assets.find((a) => a.platform === platform);
    asked = [];
    p = await look(mixed(), two({ attest: (url) => (url.includes(`/repos/m/tool-mirror/attestations/sha256:${SHA2}`) ? yes({ attestations: [{ bundle: bundle(slsa, [SHA2]) }] }) : no(404)) }));
    ok(p.status === 'none' && p.summary.startsWith('1/3 files') && p.assets.map((a) => a.status).join() === 'none,none,attested' && !p.errors.length, `a mirror's attestation counts for its own file alone (${JSON.stringify(p)})`);
    ok(on('windows_x86_64').repo === 'm/tool-mirror' && on('windows_x86_64').tag === 'v1.0.0-m.1' && on('linux_arm64').repo === 'o/tool' && on('linux_arm64').tag === 'v1.0.0' && p.repo === 'o/tool', 'each file says the release it is on');
    ok(asked.filter((u) => u.includes('/releases')).length === 2 && asked.filter((u) => u.includes('/repos/m/tool-mirror/attestations/')).length === 1, `each release is read once (${asked.join(' ')})`);
    p = await look(mixed(), two({ upstream: ['tool-linux.tar.gz', 'tool-arm.tar.gz', 'checksums.txt.sigstore.json'] }));
    ok(p.assets.map((a) => a.status).join() === 'sigstore_asset,sigstore_asset,none', `upstream's checksum signature never covers a mirror's file (${JSON.stringify(p.assets)})`);
    p = await look(mixed(), two({ mirror: () => no(500) }));
    ok(p.status === 'unknown' && p.assets.map((a) => a.status).join() === 'none,none,unknown', `an unread mirror leaves only its own file unknown (${JSON.stringify(p.assets)})`);
    // Files on several releases: `held` is each one's file names, by
    // `<repo>@<tag>`. Nothing is attested, so the release's own files decide.
    const spread = (held, sidecar = () => no(500)) => async (url) => {
      asked.push(url);
      if (url.includes('/attestations/')) return no(404);
      if (url.startsWith('https://github.com/')) return sidecar(url);
      const from = /^https:\/\/api\.github\.com\/repos\/([^/]+\/[^/]+)\/releases\?/.exec(url)?.[1];
      return from ? yes(Object.entries(held).filter(([k]) => k.startsWith(`${from}@`)).map(([k, names]) => ({ tag_name: k.slice(from.length + 1), assets: names.map((name) => ({ name })) }))) : no(500);
    };
    const pair = (windows) => gh({ download_urls: { linux_x86_64: `${at}tool-linux.tar.gz`, windows_x86_64: windows }, sha256: { linux_x86_64: SHA, windows_x86_64: SHA2 } });
    const signedWin = ['tool-win.zip', 'tool-win.zip.sigstore.json'];
    p = await look(pair('https://github.com/m/tool-mirror/releases/download/v1.0.0/tool-win.zip'), spread({ 'o/tool@v1.0.0': ['tool-linux.tar.gz'], 'm/tool-mirror@v1.0.0': signedWin }));
    ok(p.assets.map((a) => a.status).join() === 'none,sigstore_asset' && !p.errors.length, `the same tag in two repositories is two releases (${JSON.stringify(p)})`);
    p = await look(pair('https://github.com/o/tool/releases/download/v1.0.1/tool-win.zip'), spread({ 'o/tool@v1.0.0': ['tool-linux.tar.gz'], 'o/tool@v1.0.1': signedWin }));
    ok(p.assets.map((a) => a.status).join() === 'none,sigstore_asset' && on('windows_x86_64').tag === 'v1.0.1' && !p.errors.length, `two tags in one repository are two releases (${JSON.stringify(p)})`);
    // A sidecar whose name says nothing is read from the release it is on.
    asked = [];
    p = await look(pair(`${mirrorAt}tool-win.zip`), spread({ 'o/tool@v1.0.0': ['tool-linux.tar.gz'], 'm/tool-mirror@v1.0.0-m.1': ['tool-win.zip', 'multiple.intoto.jsonl'] }, (url) => (url === `${mirrorAt}multiple.intoto.jsonl` ? jsonl(bundle(slsa, [SHA2]))() : no(404))));
    ok(p.assets.map((a) => a.status).join() === 'none,sigstore_asset' && on('windows_x86_64').sidecars.join() === 'multiple.intoto.jsonl' && asked.filter((u) => u.startsWith('https://github.com/')).join() === `${mirrorAt}multiple.intoto.jsonl`, `a mirror's unnamed sidecar is read from the mirror's release (${JSON.stringify(p)})`);
    // Upstream is not on GitHub: a mirror's file is looked up on the mirror,
    // and one on the vendor's own host has no repository to ask.
    const away = gh({ download_urls: { windows_x86_64: `${mirrorAt}tool-win.zip`, linux_x86_64: 'https://get.example.com/tool.tar.gz' }, sha256: { windows_x86_64: SHA2, linux_x86_64: SHA } });
    away.manifest.upstream_repo = 'https://gitlab.com/o/tool';
    asked = [];
    p = await look(away, spread({ 'm/tool-mirror@v1.0.0-m.1': signedWin }));
    ok(p.status === 'unknown' && p.assets.map((a) => a.status).join() === 'sigstore_asset,unknown' && p.errors.join() === 'linux_x86_64 is on get.example.com, with no GitHub repository to look it up in' && asked.length > 0 && asked.every((u) => u.startsWith('https://api.github.com/repos/m/tool-mirror/')), `a file with no GitHub repository is unknown, and never asked for (${JSON.stringify(p)} ${asked.join(' ')})`);
    const lab = vendor();
    lab.manifest.upstream_repo = 'https://gitlab.com/o/tool';
    ok((await look(lab, down)).status === 'not_applicable', 'a release outside GitHub has no GitHub attestations to ask for');

    // npm, from the package metadata.
    const npm = (dist, version = '1.0.0') => look({ folder: 'n', manifest: { id: 'dev.pill.n', install: { strategy: 'npm', package_spec: '@s/n', version: '1.0.0' } } }, async (url) => (url === 'https://registry.npmjs.org/@s%2fn' ? yes({ versions: { [version]: { dist } } }) : no(500)));
    const signatures = [{ keyid: 'SHA256:k', sig: 's' }];
    p = await npm({ signatures, attestations: { url: 'https://registry.npmjs.org/-/npm/v1/attestations/@s%2fn@1.0.0', provenance: { predicateType: slsa } } });
    ok(p.status === 'attested' && p.predicate_types.join() === slsa && p.signatures === 1 && p.attestations_url.endsWith('@1.0.0'), 'npm provenance is attested');
    ok((await npm({ signatures })).status === 'registry_signed_only', 'npm signatures alone are registry_signed_only');
    ok((await npm({ signatures, attestations: { url: 'x' } })).status === 'registry_signed_only', 'npm attestations without provenance are not attested');
    ok((await npm({})).status === 'none', 'npm with neither is none');
    ok((await npm({ signatures }, '2.0.0')).status === 'unknown', 'npm without the pinned version is unknown');
    const npmEntry = () => ({ folder: 'n', manifest: { id: 'dev.pill.n', install: { strategy: 'npm', package_spec: 'n', version: '1.0.0' } } });
    ok((await look(npmEntry(), down)).status === 'unknown' && (await look(npmEntry(), async () => no(404))).status === 'unknown', 'npm unread is unknown');

    // PyPI, one lookup for each file an install may take.
    const wheel = { filename: 'my_pkg-1.0.0-py3-none-any.whl', packagetype: 'bdist_wheel', digests: { sha256: SHA } };
    const sdist = { filename: 'my_pkg-1.0.0.tar.gz', packagetype: 'sdist', digests: { sha256: SHA2 } };
    const pep740 = (sha256) => ({ version: 1, attestation_bundles: [{ publisher: { kind: 'GitHub', repository: 'o/my-pkg', workflow: 'release.yml', environment: 'pypi' }, attestations: [{ envelope: { statement: b64({ subject: [{ digest: { sha256 } }], predicateType: 'https://docs.pypi.org/attestations/publish/v1', predicate: null }) } }] }] });
    const py = (answer, extra = {}, seen = []) => look({ folder: 'p', manifest: { id: 'dev.pill.p', install: { strategy: 'uv', package_spec: 'my_pkg[x]', version: '1.0.0', ...extra } } }, async (url, init) => {
      seen.push([url, init]);
      return url === 'https://pypi.org/pypi/my_pkg/1.0.0/json' ? yes({ urls: [wheel, sdist] }) : answer(url);
    });
    asked = [];
    p = await py(() => yes(pep740(SHA)), {}, asked);
    ok(p.status === 'pep740_attested' && p.files.length === 1 && JSON.stringify(p.publishers) === '[{"kind":"GitHub","repository":"o/my-pkg","workflow":"release.yml","environment":"pypi"}]', `PEP 740 is attested, with its publisher (${JSON.stringify(p)})`);
    ok(asked[1][0] === 'https://pypi.org/integrity/my-pkg/1.0.0/my_pkg-1.0.0-py3-none-any.whl/provenance' && asked[1][1].headers.accept === 'application/vnd.pypi.integrity.v1+json', `PyPI's integrity API is asked (${asked[1][0]})`);
    ok((await py(() => no(404))).status === 'none', 'PyPI 404 is none');
    ok((await py(() => no(500))).status === 'unknown' && (await py(() => yes({}))).status === 'unknown' && (await py(() => yes(null))).status === 'unknown' && (await py(() => { throw new Error('timeout'); })).status === 'unknown', 'a PyPI error is unknown, never none');
    ok((await py(() => yes(pep740(SHA2)))).status === 'unknown', 'a PyPI attestation of another file never counts');
    p = await py((url) => (url.includes('.whl') ? yes(pep740(SHA)) : no(404)), { allow_scripts: true });
    ok(p.status === 'none' && p.files.length === 2, 'an install that may build is held to its source file too');
    ok((await py(down, { git_url: 'https://github.com/o/my-pkg', git_rev: 'a'.repeat(40) })).status === 'not_applicable', 'a pinned commit is not looked up on PyPI');
    ok((await look({ folder: 'p', manifest: { id: 'dev.pill.p', install: { strategy: 'uv', package_spec: 'p', version: '9' } } }, async () => no(404))).status === 'unknown', 'a version PyPI does not have is unknown');

    for (const strategy of ['cargo', 'brew_fallback', 'system_binary', 'remote_mcp']) ok((await look({ folder: 's', manifest: { install: { strategy } } }, down)).status === 'not_applicable', `${strategy} is not applicable`);

    // Reports: JSON, Markdown, the summary line, and what fails a run.
    const good = gh(), bare = gh(), unread = gh(), hostile = gh(), hosted = { folder: 'h', manifest: { id: 'dev.pill.h', install: { strategy: 'remote_mcp' }, runtime: { mode: 'remote_mcp' } }, errors: [], warnings: [] };
    await look(good, github(listed(bundle(slsa))));
    await look(bare, github(() => no(404)));
    await look(unread, github(() => no(500)));
    await look(hostile, github(listed(bundle(slsa, undefined, { runDetails: { builder: { id: 'x` | @someone\n<img>' } } }))));
    await look(hosted, down);
    const row = (e, offline = false) => markdown([e], offline).split('\n').find((l) => l.startsWith('| ') && !l.startsWith('| Integration'));
    ok(row(good).includes(`| attested: 2/2 files with SLSA provenance<br>\`${slsa}\`<br>by \`o/tool/.github/workflows/release.yml@refs/tags/v1.0.0\` |`), `the attested row (${row(good)})`);
    ok(row(bare).includes('| none: 0/2 files with SLSA provenance |') && row(unread).includes('| **unknown**: ') && row(hosted).includes('| n/a ('), 'none, unknown and n/a rows');
    ok(row(hostile).split('|').length === row(good).split('|').length && row(hostile).includes('by `x @someone img`'), `upstream text stays in its code span (${row(hostile)})`);
    const report = markdown([good, bare, unread, hosted], false);
    ok(report.includes('Provenance: 1 attested, 0 pep740 attested, 0 sigstore asset, 0 registry signed only, 1 none, 1 unknown, 1 not applicable.') && report.includes('| Advisories | Provenance | Manifest |'), 'the Markdown summary and column');
    ok(!markdown([gh()], true).includes('Provenance:') && row(gh(), true).split('|').length === row(good).split('|').length, 'offline reports no provenance');
    const json = JSON.parse(jsonReport([good, bare]));
    ok(Array.isArray(json) && json[0].id === 'dev.pill.tool' && json[0].version === '1.0.0' && !json[0].manifest && json[0].provenance.status === 'attested' && json[0].provenance.summary && json[0].provenance.assets[0].sha256 === SHA && json[1].provenance.status === 'none', 'the JSON report has each provenance');
    const run = { offline: false, failOnAdvisory: true };
    ok([good, bare, unread, hosted].every((e) => exitCode(summarize([e]), run, [e]) === 0), 'provenance alone never fails an audit');
    ok(issueAction(summarize([bare, unread]), null) === 'none', 'provenance alone never opens the tracking issue');
    for (const [e, want] of [[good, 0], [bare, 6], [unread, 4], [hosted, 6], [gh(), 4]]) ok(exitCode(summarize([e]), { ...run, requireProvenance: true }, [e]) === want, `--require-provenance exits ${want} for ${e.provenance?.status}`);
    // A download stops at its cap, before the rest is read.
    let sent = 0;
    const stream = () => new Response(new ReadableStream({ pull(c) { sent++; c.enqueue(new Uint8Array(1000)); if (sent === 50) c.close(); } }));
    ok((await bytesOf(stream(), 2500)) === null && sent < 10, `a download past its cap stops (${sent} parts read)`);
    sent = 0;
    ok((await bytesOf(stream(), 50_000)).length === 50_000, 'a download within its cap is whole');

    // Out of time: what hangs and what is left are unknown, and it returns.
    {
      asked = [];
      const signals = [];
      const hung = Array.from({ length: 40 }, () => gh());
      const began = Date.now();
      await provenance([...hung, npmEntry()], (url, init) => {
        asked.push(url);
        signals.push(init.signal);
        return new Promise(() => {});
      }, 30);
      ok(Date.now() - began < 5000 && asked.length === 8 && signals.every((x) => x.aborted), `the time budget ends every lookup (${asked.length} asked)`);
      ok([...hung].every((e) => e.provenance.status === 'unknown' && e.provenance.errors.join() === 'provenance ran out of time'), `out of time is unknown (${JSON.stringify(hung[0].provenance.errors)})`);
      ok(exitCode(summarize(hung), run, hung) === 0, 'out of time never fails an audit');
      const slow = gh();
      await provenance([slow], (url, init) => (url.includes('blobs.example') ? new Promise(() => {}) : stored(url, init)), 30);
      ok(slow.provenance.status === 'unknown' && slow.provenance.errors.join().includes('ran out of time'), 'a hung bundle runs out of time too');
    }

    // The tracking issue, for the whole catalog, always fits GitHub's limit.
    {
      const LIMIT = 65_536;
      const catalog = () => Array.from({ length: 300 }, (_, i) => {
        const e = gh();
        e.folder = `tool-${i}`;
        e.manifest.name = `Tool ${i}`;
        e.latest = '1.0.1';
        e.source = `https://github.com/o/tool-${i}/releases/tag/v1.0.1`;
        e.update = i % 2 === 0;
        e.advisory = { version: '1.0.0', sources: ['OSV', 'GitHub'], hits: [], errors: [] };
        return e;
      });
      const hit = { id: 'GHSA-last', source: 'OSV', summary: '', cves: [], url: 'https://osv.dev/vulnerability/GHSA-last' };
      const kept = Object.fromEntries(['GITHUB_REPOSITORY', 'GITHUB_TOKEN', 'GITHUB_SERVER_URL', 'GITHUB_RUN_ID'].map((k) => [k, process.env[k]]));
      Object.assign(process.env, { GITHUB_REPOSITORY: 'o/r', GITHUB_TOKEN: 't', GITHUB_SERVER_URL: 'https://github.com', GITHUB_RUN_ID: '7' });
      try {
        for (const [what, attest] of [['500', () => no(500)], ['403', () => no(403, { message: 'Resource not accessible by integration' })], ['a network error', (url) => { throw new Error(`${url}: fetch failed`); }]]) {
          const all = catalog();
          await provenance(all, github(attest));
          all.at(-1).advisory.hits.push(hit);
          const cell = provenanceCell(all[0], false);
          ok(all.every((e) => e.provenance.status === 'unknown') && !cell.includes('https:') && !cell.includes(SHA) && cell.length < 120 && all[0].provenance.errors.some((x) => x.includes(SHA)), `${what}: a short reason in Markdown, the whole one in JSON (${cell})`);
          for (const rows of [all, all.map((e) => ({ ...e, advisory: { ...e.advisory, hits: [...e.advisory.hits, ...Array.from({ length: e.folder === 'tool-299' ? 0 : 1 }, () => ({ ...hit, id: `GHSA-${'x'.repeat(200)}` }))] } }))]) {
            let body = null;
            const action = await reportIssue(rows, summarize(rows), async (url, init) => {
              if (!init.method) return yes([{ number: 2, title: 'Integrations: upstream releases and advisories' }]);
              body = JSON.parse(init.body).body;
              return body.length > LIMIT ? no(422) : yes({});
            });
            ok(action === 'update' && body.length <= ISSUE_MOST, `${what}: the issue is written, under the limit (${body?.length})`);
          }
          const body = issueBody(all, 20_000);
          ok(body.length <= 20_000 && body.includes('GHSA-last') && body.includes('300 integrations checked') && body.trimEnd().endsWith('[this run](https://github.com/o/r/actions/runs/7).') && body.split('\n').filter((l) => l.startsWith('| ')).every((l) => l.endsWith(' |')), `${what}: cut at a row, advisories first (${body.length})`);
          const middle = issueBody(all, markdown(all, false).length - 1);
          ok(middle.includes('The provenance column is left out') && middle.includes('| Tool 299 |') && middle.includes('| Advisories | Manifest |'), `${what}: the provenance column goes first`);
        }
        ok(issueBody([good]) === markdown([good], false), 'a report that fits is the whole issue');
      } finally {
        for (const [k, v] of Object.entries(kept)) {
          if (v === undefined) delete process.env[k];
          else process.env[k] = v;
        }
      }
    }
    // One GET a run, however many ask; a POST is never shared.
    let calls = 0;
    const once = memoized(async () => ++calls);
    ok((await once('u')) === 1 && (await once('u')) === 1 && (await once('u', { method: 'POST' })) === 2 && (await once('u', { method: 'POST' })) === 3, 'a repeated GET is one request');
  }
  if (failures.length) {
    console.error(`self-test: ${failures.length} failed\n- ${failures.join('\n- ')}`);
    process.exit(5);
  }
  console.log('self-test: all checks passed');
  process.exit(0);
}

// ----------------------------------------------------------------- main

if (opts.selfTest) await selfTest();
if (opts.printContracts) {
  console.log(JSON.stringify(STARTER_CONTRACTS));
  process.exit(0);
}

const schema = JSON.parse(readFileSync(opts.schema, 'utf8'));
if (!existsSync(opts.root)) {
  console.error(`audit-integrations: ${opts.root} does not exist`);
  process.exit(1);
}
const folders = readdirSync(opts.root, { withFileTypes: true })
  .filter((d) => d.isDirectory() && (!opts.only || opts.only.has(d.name)))
  .map((d) => d.name)
  .sort();
for (const folder of opts.overrides.keys()) if (!folders.includes(folder)) usage(`--version-override names ${folder}, which is not an integration here`);

const entries = [];
const ids = new Map();
const shownNames = new Map();
for (const folder of folders) {
  const dir = join(opts.root, folder);
  const file = join(dir, 'pill-plugin.json');
  const entry = { folder, manifest: {}, errors: [], warnings: [] };
  entries.push(entry);
  if (!existsSync(file)) {
    entry.errors.push('pill-plugin.json is missing');
    continue;
  }
  try {
    entry.manifest = JSON.parse(readFileSync(file, 'utf8'));
  } catch (e) {
    entry.errors.push(`pill-plugin.json is not JSON: ${e.message}`);
    continue;
  }
  const { errors, warnings } = checkPackage(dir, folder, entry.manifest, schema, opts.requireIcons);
  entry.errors.push(...errors);
  entry.warnings.push(...warnings);
  if (ids.has(entry.manifest.id)) entry.errors.push(`id ${entry.manifest.id} is also ${ids.get(entry.manifest.id)}'s`);
  ids.set(entry.manifest.id, folder);
  if (DROPPED.has(folder)) entry.errors.push(`${folder} was taken out of the catalog and is not a built-in`);
  // What a member reads is one name per entry across the catalog.
  const shown = (entry.manifest.display_name ?? entry.manifest.name ?? '').toLowerCase();
  if (shown && shownNames.has(shown)) entry.errors.push(`its name ${JSON.stringify(entry.manifest.display_name ?? entry.manifest.name)} is also ${shownNames.get(shown)}'s`);
  shownNames.set(shown, folder);
}
if (!opts.only) entries.push(...gonePendingEntries(folders));

// Built-ins that run the same installed program share it on a node: one
// link per program name (`<data>/integrations/bin/<program>`), so their
// install blocks must be identical, or connecting one swaps the version the
// other runs (#21780 Review 1 P1-1). A conflict is reported on every
// folder in the group, so `--only` either one catches it.
function sharedProgramProblems(manifests) {
  const out = [];
  const byProgram = new Map();
  for (const [folder, m] of manifests) {
    if (!m?.install || m.install.strategy === 'remote_mcp') continue;
    for (const program of new Set([m.binary_name, m.runtime?.command].filter((p) => typeof p === 'string' && p))) {
      if (!byProgram.has(program)) byProgram.set(program, []);
      byProgram.get(program).push([folder, m]);
    }
  }
  for (const [program, list] of byProgram) {
    if (list.every(([, m]) => deepEqual(m.install, list[0][1].install))) continue;
    for (const [folder, m] of list) {
      const others = list.filter(([f, o]) => f !== folder && !deepEqual(o.install, m.install)).map(([f]) => f);
      out.push([folder, `runs ${program}, as ${others.join(', ')} ${others.length === 1 ? 'does' : 'do'}, with another install block: built-ins sharing a program pin the same install (one link per program on a node)`]);
    }
  }
  return out;
}

// `instead`, a manifest's own and each way in's, names an integration in the
// whole catalog (not only the `--only` subset), and never this one.
const catalogIds = catalogIdsOf(opts.root);
for (const e of entries) {
  const why = insteadProblem(e.manifest, catalogIds);
  if (why) e.errors.push(why);
}
// Across the whole catalog, not only the `--only` subset.
{
  const all = new Map();
  for (const folder of readdirSync(opts.root).sort()) {
    const file = join(opts.root, folder, 'pill-plugin.json');
    if (!existsSync(file)) continue;
    try {
      all.set(folder, JSON.parse(readFileSync(file, 'utf8')));
    } catch {
      // Reported above as not JSON, for an entry in this run.
    }
  }
  for (const [folder, why] of sharedProgramProblems([...all])) {
    const e = entries.find((x) => x.folder === folder);
    if (e) e.errors.push(why);
  }
}

if (!opts.offline) {
  // Upstream and advisory lookups run for every integration, valid or not:
  // one broken manifest never hides another's advisory.
  const http = memoized(request);
  await Promise.all(entries.map(async (e) => {
    try {
      const up = await latestUpstream(e.manifest, http);
      if (up.error) e.upstreamError = up.error;
      e.latest = up.latest ?? null;
      e.source = up.source ?? null;
      const pinned = e.manifest.install?.version;
      e.update = typeof up.update === 'boolean' ? up.update : Boolean(pinned && e.latest && cmpVersion(e.latest, pinned) > 0);
    } catch (err) {
      e.upstreamError = err.message;
    }
  }));
  await advisories(entries);
  await gitTagChecks(entries);
  // Last: it may use up GitHub's rate limit, which advisories need more.
  await provenance(entries, http);
}

const report = markdown(entries, opts.offline);
for (const e of entries) {
  const status = e.errors.length ? 'INVALID' : 'ok';
  const a = e.advisory;
  const adv = !a ? '' : a.errors.length ? ' ADVISORIES=UNKNOWN' : a.hits.length ? ` ADVISORIES=${a.hits.map((h) => h.id).join(',')}` : ` advisories=none(${a.sources.join('+')})`;
  const cleared = a?.notAffected?.length ? ` not-affected=${a.notAffected.map((h) => h.id).join(',')}` : '';
  const extra = opts.offline ? '' : ` pinned=${e.manifest.install?.version ?? '-'}${opts.overrides.has(e.folder) ? ` audited-as=${opts.overrides.get(e.folder)}` : ''} latest=${e.latest ?? '?'}${e.update ? ' UPDATE' : ''}${adv}${cleared} provenance=${e.provenance.status}`;
  console.log(`${status.padEnd(7)} ${e.folder}${extra}`);
  for (const x of e.errors) console.log(`        - ${x}`);
  for (const x of e.warnings) console.log(`        ~ warning: ${x}`);
  for (const x of a?.errors ?? []) console.log(`        ! advisory lookup failed: ${x}`);
  if (a?.notRead) console.log(`        ~ GitHub advisories not read: ${a.notRead}`);
  for (const x of e.provenance?.errors ?? []) console.log(`        ~ provenance not read: ${x}`);
}
if (!opts.offline) console.log(`\n${provenanceLine(entries)}`);
const s = summarize(entries);
console.log(`\n${triggerCoverageLine(triggerCoverage(entries))}`);
console.log(`${entries.length} integrations, ${s.invalid} invalid${opts.offline ? ' (offline)' : `, ${s.updates} with updates, ${s.vulnerable} with advisories, ${s.lookupFailed} with failed advisory lookups, ${s.osvOnly} answered by OSV alone`}`);

if (opts.json) writeFileSync(opts.json, jsonReport(entries));
if (opts.markdown) writeFileSync(opts.markdown, report);
if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, report);
if (opts.reportIssue && !opts.offline) console.log(`tracking issue: ${await reportIssue(entries, s)}`);

if (!entries.length) {
  console.error('audit-integrations: no integrations found');
  process.exit(1);
}
if (opts.requireProvenance) for (const why of entries.map(provenanceMissing).filter(Boolean)) console.error(`audit-integrations: --require-provenance: ${why}`);
process.exit(exitCode(s, opts, entries));
