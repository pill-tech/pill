//! Zero telemetry (README rule 4): nothing pill.dev ships names an analytics
//! or error-reporting vendor, and every harness it ships is told to keep its
//! own usage reports, error reports and update checks to itself.

use std::path::{Path, PathBuf};

/// Vendors, endpoints and SDK packages that only ever mean telemetry, banned
/// from the source and from the built app alike. `posthog.com` covers every
/// PostHog host (`us.i.`, `eu.i.`, `app.`, `us.`, `eu.`); `mixpanel.com`
/// and `mxpnl.com` Mixpanel's (`api-js.`, `api-eu.`, its CDN); Statsig's
/// SDKs call `prodregistryv2.org` (events), `featureassets.org`
/// (initialize), `api.statsigcdn.com` (specs) and `statsigapi.net`, beside
/// `statsig.com`.
const BANNED: &[&str] = &[
    "posthog.com",
    "@posthog/",
    "posthog-js",
    "posthog-node",
    "posthog-rs",
    "posthog_rs",
    "posthog-react-native",
    "posthog.init(",
    "posthog.capture(",
    "posthog.identify(",
    "sentry.io",
    "@sentry/",
    "mixpanel.com",
    "mxpnl.com",
    "mixpanel-browser",
    "mixpanel-node",
    "mixpanel.init(",
    "mixpanel.track(",
    "amplitude.com",
    "@amplitude/",
    "segment.io",
    "datadoghq",
    "@datadog/",
    "statsig.com",
    "statsigapi.net",
    "statsigcdn.com",
    "prodregistryv2.org",
    "featureassets.org",
    "@statsig/",
    "statsig-js",
    "statsig-node",
    "plausible.io",
    "hotjar",
    "clarity.ms",
    "gtag(",
];

/// Banned from the source alone: the bare name. The built app names the
/// catalog's opt-in PostHog, Mixpanel and Statsig entries in forms no
/// literal covers (the minifier joins a shelf's order into one string and
/// writes an icon's key bare; What's New prose names them), so there only
/// their packages, calls and hosts above are looked for.
const SOURCE_ONLY: &[&str] = &["posthog", "mixpanel", "statsig"];

/// A vendor's SDK by its exact package or call: what no catalog test needs to
/// name, so it is looked for there whatever the catalog names
/// ([`catalog_test_banned`]). Narrow on purpose: a manifest may well install
/// `@sentry/cli` or have a `hotjar` entry, and its tests then name them. Each
/// holds a banned word, so everywhere else that word finds it. No manifest
/// may name one, or [`catalog_literals`] would pass over it:
/// `scripts/audit-integrations.mjs` refuses it, by its own copy of this list
/// ([`the_integration_audit_refuses_the_same_sdks`]).
const SDK_WORDS: &[&str] = &[
    "@posthog/ai",
    "posthog-js",
    "posthog-node",
    "posthog-rs",
    "posthog_rs",
    "posthog-react-native",
    "posthog.init(",
    "posthog.capture(",
    "posthog.identify(",
    "@sentry/browser",
    "@sentry/node",
    "mixpanel-browser",
    "mixpanel-node",
    "mixpanel.init(",
    "mixpanel.track(",
    "@amplitude/analytics-",
    "@datadog/browser-",
    "@statsig/js-client",
    "statsig-js",
    "statsig-node",
    "hotjar.initialize(",
    "gtag(",
];

fn source_banned() -> Vec<&'static str> {
    BANNED.iter().chain(SOURCE_ONLY).copied().collect()
}

/// What a built bundle ships: scanned as it is, source maps aside.
const BUILT: &[&str] = &["js", "mjs", "cjs", "html", "css", "json", "webmanifest"];

/// Folders that are built, fetched or vendored, never written by us.
const SKIP_DIRS: &[&str] = &["node_modules", "dist", "target", ".git", ".taste-skill"];

const TEXT: &[&str] = &["rs", "ts", "tsx", "mjs", "js", "cjs", "json", "toml", "css", "html", "md", "sh", "yaml", "yml"];

fn pill() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Every file under `dir` with one of `kinds`, built folders included.
fn walk_built(dir: &Path, kinds: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            walk_built(&path, kinds, out);
        } else if kind.is_file() && path.extension().and_then(|e| e.to_str()).is_some_and(|e| kinds.contains(&e)) {
            out.push(path);
        }
    }
}

/// The screens' copy of Pill's opt-in built-in integration catalog
/// (`plugins/integrations/`), which by design holds manifests for
/// third-party CLIs such as `posthog`, `sentry` and `datadog` that a member
/// may choose to install. In these files alone the catalog's own string
/// literals are passed over (see [`catalog_literals`]); anything else in
/// them, a vendor's package or host outside a literal, is still found.
const CATALOG_FILES: &[&str] = &[
    "client/app/src/settings/integrations/roster.gen.ts",
    "client/app/src/settings/integrations/icons.gen.ts",
    "client/app/src/settings/integrations/catalog.ts",
];

/// Tests of that catalog. They name its entries, setup pages and site hosts
/// to check the manifests; they ship nothing, so in them every banned word
/// is looked for but those the catalog itself names
/// ([`catalog_test_banned`]: an SDK's package or call in [`SDK_WORDS`], or a
/// vendor the catalog does not name, is still found). A catalog test is one
/// named for it, so a new one needs no entry here: a test file directly in
/// `crates/<crate>/tests/` or in its `integrations` group's folder there,
/// named `integration*.rs`, or directly in `client/app/test/` named
/// `integrations-*.test.mjs`; and the plugin crate's `mcp_triggers_*.rs`,
/// which check many entries' triggers at once. The rule is by name alone: it also takes integration tests that name no catalog entry (the
/// record's and the hub's proxy and trigger tests, held to the same list),
/// and not the plugin crate's `<name>_integration.rs` tests, which are
/// scanned in full. These, not so named, are catalog tests too. Every other
/// file under `crates/`, `client/` and `harnesses/`, tests included, is
/// scanned in full.
const CATALOG_TESTS: &[&str] =
    &["crates/plugin/tests/builtin_blocked_flags.rs", "crates/plugin/tests/exec_helpers.rs", "crates/plugin/tests/macos_wave2d.rs"];

fn is_catalog_test(rel: &Path) -> bool {
    if CATALOG_TESTS.iter().any(|allowed| Path::new(allowed) == rel) {
        return true;
    }
    let parts: Vec<&str> = rel.iter().filter_map(|p| p.to_str()).collect();
    match parts.as_slice() {
        ["crates", "plugin", "tests", name] if name.starts_with("mcp_triggers_") => name.ends_with(".rs"),
        ["crates", _, "tests", name] | ["crates", _, "tests", "integrations", name] => name.starts_with("integration") && name.ends_with(".rs"),
        ["client", "app", "test", name] => name.starts_with("integrations-") && name.ends_with(".test.mjs"),
        _ => false,
    }
}

/// The catalog's descriptions in another language, which list each entry by
/// its folder's name as a bare key: a `.ts` file directly in the app's
/// `settings/integrations/said/`, one per language, so a new language needs
/// no entry here. In these files alone those keys are passed over (see
/// [`catalog_said_keys`]); a vendor named in a description, a comment or any
/// other way is still found.
fn is_catalog_said_file(rel: &Path) -> bool {
    let parts: Vec<&str> = rel.iter().filter_map(|p| p.to_str()).collect();
    matches!(parts.as_slice(), ["client", "app", "src", "settings", "integrations", "said", name] if name.ends_with(".ts"))
}

/// Each built-in catalog entry's folder.
fn catalog_folders(root: &Path) -> Vec<String> {
    let dir = root.join("plugins/integrations");
    let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    entries.flatten().filter(|e| e.path().join("pill-plugin.json").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

/// How a [said file](is_catalog_said_file) opens the entry of each of
/// `folders` that names one of `banned`: a line of its own, the folder's
/// exact name as the key (quoted where TypeScript needs it) and the start of
/// its list. Lowercase, as the scan compares.
fn catalog_said_keys(folders: &[String], banned: &[&str]) -> Vec<String> {
    let mut keys = Vec::new();
    for folder in folders.iter().map(|f| f.to_ascii_lowercase()) {
        if !banned.iter().any(|b| folder.contains(b)) {
            continue;
        }
        let bare = !folder.starts_with(|c: char| c.is_ascii_digit()) && folder.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        keys.push(if bare { format!("\n  {folder}: [") } else { format!("\n  \"{folder}\": [") });
    }
    keys.sort();
    keys
}

/// Every string a built-in manifest holds, and each entry's folder.
fn catalog_strings(root: &Path) -> Vec<String> {
    fn strings(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::String(s) => out.push(s.clone()),
            serde_json::Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
            serde_json::Value::Object(map) => map.values().for_each(|v| strings(v, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let dir = root.join("plugins/integrations");
    for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("pill-plugin.json")) else { continue };
        let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
        found.push(entry.file_name().to_string_lossy().into_owned());
        strings(&manifest, &mut found);
    }
    found
}

/// The banned words a catalog test is held to: the source's, but those
/// that some catalog string itself names (`posthog.com`, say), which follows
/// the catalog with no list to keep; and every one of [`SDK_WORDS`], whatever
/// the catalog names.
fn catalog_test_banned(strings: &[String]) -> Vec<&'static str> {
    let named = |word: &str| strings.iter().any(|s| s.to_ascii_lowercase().contains(word));
    let mut held: Vec<&'static str> = source_banned().into_iter().filter(|b| SDK_WORDS.contains(b) || !named(b)).collect();
    held.extend(SDK_WORDS.iter().filter(|w| !BANNED.contains(w)));
    held
}

/// Each of `strings` that names one of `banned`, as the catalog files and
/// the bundle quote it: JSON-escaped in double quotes, and as it is in
/// single quotes and backticks. Lowercase, as the scan compares.
fn catalog_literals(strings: &[String], banned: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in strings {
        if !banned.iter().any(|b| s.to_ascii_lowercase().contains(b)) {
            continue;
        }
        out.push(serde_json::to_string(&s).unwrap().to_ascii_lowercase());
        if !s.contains(['\'', '\\', '\n']) {
            out.push(format!("'{}'", s.to_ascii_lowercase()));
        }
        if !s.contains(['`', '\\', '$']) {
            out.push(format!("`{}`", s.to_ascii_lowercase()));
        }
    }
    // Longest first, so a literal holding another is passed over whole.
    out.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    out.dedup();
    out
}

/// What of `banned` `text` names once each of `literals` is passed over.
fn named(text: &str, banned: &[&str], literals: &[String]) -> Vec<String> {
    let mut lower = text.to_ascii_lowercase();
    for literal in literals {
        if lower.contains(literal.as_str()) {
            lower = lower.replace(literal.as_str(), "");
        }
    }
    banned.iter().filter(|b| lower.contains(*b)).map(|b| b.to_string()).collect()
}

/// Codex's harness file, which alone may name the vendor behind Codex's
/// remote feature gates: in the one line that switches them off.
const CODEX_HARNESS: &str = "harnesses/codex.json";

/// That line, exactly, as Codex's `config.toml` bodies hold it in the
/// harness file (JSON-escaped, a whole line under `[features]`). From Codex
/// 0.180.0 the gates are on unless the config says otherwise.
const CODEX_GATES_OFF: &str = "\\nstatsig_gates = false\\n";

/// The node's action labels, which alone in the node's source may name the
/// catalog's PostHog entry: in the one line that spells its name.
const NODE_ACTION_LABELS: &str = "crates/node/src/action_label.rs";

/// That line, exactly and whole, as `BRANDS` lists it by its catalog id
/// (lowercase, as the scan compares): what a call to it is labelled.
const POSTHOG_LABEL: &str = "\n    (\"posthog\", \"posthog\"),\n";

/// The Vault's brand marks, which may name PostHog and Mixpanel as services
/// a member keeps a key for: in the one line that lists such services.
const VAULT_MARKS: &str = "client/app/src/settings/vaultMarks.tsx";

/// That line, exactly and whole (lowercase, as the scan compares): the ids
/// of the icons a saved key is shown with, by the first word of its name.
const VAULT_NAMED_ALSO: &str = "\nconst named_also = [\"resend\", \"sentry\", \"posthog\", \"datadog\", \"airtable\", \"asana\", \"clickup\", \"zoom\", \"firebase\", \"netlify\", \"launchdarkly\", \"mixpanel\", \"amplitude\", \"replicate\", \"dropbox\", \"trello\", \"miro\", \"canva\", \"zendesk\", \"klaviyo\", \"splunk\", \"honeycomb\", \"buildkite\", \"circleci\", \"openbao\"] as const;\n";

/// The public v1.0.1 release's manifest, frozen as it was signed (its
/// provenance is checked against these bytes), whose changelog may name the
/// catalog's PostHog entry: in the two phrases that say its sign-in is back.
const V1_0_1_MANIFEST: &str = "crates/release/tests/fixtures/sigstore/v1.0.1.manifest.json";

/// Those phrases, exactly (lowercase, as the scan compares): the summary's,
/// then its highlight's.
const V1_0_1_NOTES: &[&str] = &[
    "plus one-click browser sign-in for posthog, datadog, neon, todoist, stripe, linear, sentry, and supabase, plain-english permission levels",
    "restores posthog (including its read-only permission level), datadog, neon, todoist, and stripe with hosted browser sign-in",
];

/// Agent Browser's guide to deriving a site's API client, shipped word for
/// word as upstream has it, which may name Hotjar: in the one phrase that
/// tells an agent to ignore a page's calls to analytics.
const DERIVE_CLIENT_GUIDE: &str = "crates/node/src/integrations/agent_browser_skills/skill-data/derive-client/SKILL.md";

/// That phrase, exactly (lowercase, as the scan compares).
const DERIVE_CLIENT_IGNORES: &str = "ignore analytics and infrastructure noise: telemetry endpoints (`/collect`, `/track`, `/beacon`, `/log`), third-party domains (google-analytics, segment, sentry, datadog, intercom, hotjar), and static assets.";

/// The source scan: what it looks for, and what it passes over in the
/// catalog's own files.
struct Scan {
    banned: Vec<&'static str>,
    literals: Vec<String>,
    said_keys: Vec<String>,
    test_banned: Vec<&'static str>,
}

impl Scan {
    fn new(root: &Path) -> Self {
        let banned = source_banned();
        let strings = catalog_strings(root);
        Self {
            literals: catalog_literals(&strings, &banned),
            said_keys: catalog_said_keys(&catalog_folders(root), &banned),
            test_banned: catalog_test_banned(&strings),
            banned,
        }
    }

    /// The banned words that `text`, the source file at `rel`, names.
    fn hits(&self, rel: &Path, text: &str) -> Vec<String> {
        if CATALOG_FILES.iter().any(|c| Path::new(c) == rel) {
            named(text, &self.banned, &self.literals)
        } else if is_catalog_said_file(rel) {
            named(text, &self.banned, &self.said_keys)
        } else if is_catalog_test(rel) {
            named(text, &self.test_banned, &[])
        } else {
            named(text, &self.banned, &passed_over(rel))
        }
    }
}

/// What a source file's scan passes over: in Codex's harness file, the line
/// that switches its remote feature gates off; in the node's action labels,
/// the line that spells the name of PostHog's catalog entry; in the Vault's
/// brand marks, the line that lists the services known by name alone; in the
/// v1.0.1 release's manifest, its changelog's two phrases on PostHog's
/// sign-in; in Agent Browser's derive-client guide, the phrase that says
/// which calls to ignore; and nothing else. Elsewhere, nothing.
fn passed_over(rel: &Path) -> Vec<String> {
    if rel == Path::new(CODEX_HARNESS) {
        vec![CODEX_GATES_OFF.to_owned()]
    } else if rel == Path::new(NODE_ACTION_LABELS) {
        vec![POSTHOG_LABEL.to_owned()]
    } else if rel == Path::new(VAULT_MARKS) {
        vec![VAULT_NAMED_ALSO.to_owned()]
    } else if rel == Path::new(V1_0_1_MANIFEST) {
        V1_0_1_NOTES.iter().map(|phrase| (*phrase).to_owned()).collect()
    } else if rel == Path::new(DERIVE_CLIENT_GUIDE) {
        vec![DERIVE_CLIENT_IGNORES.to_owned()]
    } else {
        Vec::new()
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if !SKIP_DIRS.contains(&name.as_ref()) {
                walk(&path, out);
            }
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| TEXT.contains(&e)) {
            out.push(path);
        }
    }
}

#[test]
fn nothing_shipped_names_a_telemetry_vendor() {
    let root = pill();
    let this = Path::new("crates/hub/tests/tools/telemetry.rs");
    let mut files = Vec::new();
    for dir in ["crates", "client", "harnesses"] {
        walk(&root.join(dir), &mut files);
    }
    assert!(files.len() > 50, "the scan found the source tree ({} files)", files.len());
    let rel = |file: &PathBuf| file.strip_prefix(&root).unwrap().to_path_buf();
    let scanned: Vec<PathBuf> = files.iter().map(rel).collect();
    for path in CATALOG_FILES.iter().chain(CATALOG_TESTS) {
        assert!(scanned.contains(&PathBuf::from(path)), "{path} is not in the scan: drop it from the list naming it");
    }
    assert!(scanned.iter().filter(|f| is_catalog_test(f)).count() > CATALOG_TESTS.len(), "no test is named for the catalog any more");
    assert!(scanned.iter().any(|f| is_catalog_said_file(f)), "the catalog's descriptions in other languages have moved: is_catalog_said_file finds none");

    let scan = Scan::new(&root);
    let mut found = Vec::new();
    for (file, rel) in files.iter().zip(&scanned) {
        if rel == this {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        found.extend(scan.hits(rel, &text).into_iter().map(|hit| format!("{}: {hit}", rel.display())));
    }
    assert!(found.is_empty(), "telemetry vendors named in shipped code:\n{}", found.join("\n"));
}

/// The app as it is built, when it has been: what a browser really loads,
/// dependencies bundled in. The catalog it bundles is passed over by its
/// literals; where a chunk holds them cannot be told ahead, so everywhere.
#[test]
fn the_built_app_names_no_telemetry_vendor() {
    let root = pill();
    let dist = root.join("client/app/dist");
    if !dist.is_dir() {
        eprintln!("client/app/dist is not built; only the source is scanned");
        return;
    }
    let mut files = Vec::new();
    walk_built(&dist, BUILT, &mut files);
    assert!(files.iter().any(|file| file.extension().is_some_and(|e| e == "js")), "the built app has no script: {}", dist.display());
    let literals = catalog_literals(&catalog_strings(&root), BANNED);
    let mut found = Vec::new();
    for file in &files {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        let name = file.strip_prefix(&root).unwrap_or(file).display().to_string();
        found.extend(named(&text, BANNED, &literals).into_iter().map(|hit| format!("{name}: {hit}")));
    }
    assert!(found.is_empty(), "telemetry vendors in the built app:\n{}", found.join("\n"));
}

/// Passing over the catalog hides the catalog and nothing more: a vendor's
/// SDK, call or ingest host is found in a catalog file, in any other source
/// file and in the bundle; a catalog literal is found outside the catalog
/// files; a catalog test is held to every banned word the catalog does not
/// itself name, and to an SDK's whatever it names. Held to a catalog of its
/// own, never the real one: a manifest-only change is merged with no Rust
/// built, so none may turn this red. The scans above read the real one.
#[test]
fn a_catalog_literal_hides_nothing_else() {
    let source = source_banned();
    // Vendors as manifests name them: a folder, a name, a host, a page, a
    // package, prose, and characters a literal escapes.
    let strings = [
        "posthog",
        "mixpanel",
        "Statsig",
        "hotjar",
        "mcp.posthog.com",
        "https://docs.sentry.io/product/sentry-mcp/",
        "mcp-eu.mixpanel.com",
        "app.datadoghq.com",
        "@sentry/cli",
        "npm install -g \"@sentry/cli\"",
        "Reads PostHog's flags.\nNever a `write`.",
        "$HOME\\.posthog",
        "resend",
    ]
    .map(str::to_owned);
    let source_literals = catalog_literals(&strings, &source);
    let built_literals = catalog_literals(&strings, BANNED);

    // (in a catalog file, in any other source file, in the bundle)
    let scans = |text: &str| {
        (
            !named(text, &source, &source_literals).is_empty(),
            !named(text, &source, &[]).is_empty(),
            !named(text, BANNED, &built_literals).is_empty(),
        )
    };
    for telemetry in [
        "posthog-rs = \"0.2\"",
        "let client = posthog_rs::client(key);",
        "import { OpenAI } from \"@posthog/ai\";",
        "import PostHog from 'posthog-react-native';",
        "fetch(\"https://app.posthog.com/capture/\")",
        "fetch(\"https://us.posthog.com/batch/\")",
        "import posthog from \"posthog-js\";",
        "posthog.init(key, { api_host: host })",
        "window.posthog.capture(\"signup\")",
        "posthog.identify(user.id)",
        "const host = \"https://eu.i.posthog.com\";",
        "import * as Sentry from \"@sentry/browser\";",
        "dsn: \"https://abc@o1.ingest.sentry.io/2\"",
        "fetch(`https://browser-intake-datadoghq.com/api/v2/rum`)",
        "import mixpanel from \"mixpanel-browser\";",
        "mixpanel.init(token, { api_host: host })",
        "fetch(\"https://api-js.mixpanel.com/track/\")",
        "import { StatsigClient } from \"@statsig/js-client\";",
        "fetch(\"https://featuregates.statsigapi.net/v1/initialize\")",
        "fetch(\"https://prodregistryv2.org/v1/rgstr\")",
        "const api = \"https://featureassets.org/v1\";",
    ] {
        assert_eq!(scans(telemetry), (true, true, true), "found everywhere: {telemetry}");
    }
    // Every catalog string naming a vendor, quoted as code would: passed over
    // in a catalog file and the bundle, found in any other source file.
    let vendor: Vec<&String> = strings.iter().filter(|s| source.iter().any(|b| s.to_ascii_lowercase().contains(b))).collect();
    for s in &vendor {
        let quoted = serde_json::to_string(s).unwrap();
        for code in [format!("const SITE: &str = {quoted};"), format!("open({quoted})")] {
            assert_eq!(scans(&code), (false, true, false), "a catalog literal is found outside the catalog: {code}");
        }
    }
    // The bare name: the shelf's string as the minifier joins it, and prose.
    for bare in ["\"salesforce.posthog.resend\"", "{\"body\":\"Set up PostHog from Settings\"}", "{mixpanel:{d:1},statsig:{d:2}}", "\"pendo.mixpanel.statsig\""] {
        assert_eq!(scans(bare), (true, true, false), "the bare name is the source's to refuse alone: {bare}");
    }

    assert!(is_catalog_test(Path::new("crates/hub/tests/integrations/integrations_suggest.rs")));
    assert!(is_catalog_test(Path::new("client/app/test/integrations-wave-b-detail.test.mjs")));
    assert!(is_catalog_test(Path::new("crates/plugin/tests/builtin_blocked_flags.rs")));
    assert!(is_catalog_test(Path::new("crates/plugin/tests/mcp_triggers_w3c.rs")));
    assert!(!is_catalog_test(Path::new("crates/hub/src/integrations.rs")), "only tests");
    for other in ["crates/hub/src/mcp_triggers.rs", "crates/plugin/src/mcp_triggers_w3c.rs", "crates/hub/tests/mcp_triggers_w3c.rs", "crates/plugin/tests/nested/mcp_triggers_w3c.rs", "crates/plugin/tests/mcp_triggers.rs"] {
        assert!(!is_catalog_test(Path::new(other)), "only the plugin crate's own mcp_triggers_*.rs tests: {other}");
    }
    assert!(!is_catalog_test(Path::new("client/app/src/integrations-wave-b.test.mjs")), "only the app's test folder");
    assert!(!is_catalog_test(Path::new("crates/hub/tests/nested/integration.rs")));
    assert!(!is_catalog_test(Path::new("crates/plugin/tests/aws_integration.rs")), "named for its entry, not the catalog");

    let test_banned = catalog_test_banned(&strings);
    for word in &source {
        let catalog_names_it = strings.iter().any(|s| s.to_ascii_lowercase().contains(word));
        assert_eq!(test_banned.contains(word), SDK_WORDS.contains(word) || !catalog_names_it, "a catalog test may name {word} only as the catalog does");
    }
    for word in SDK_WORDS {
        assert!(BANNED.iter().any(|b| word.contains(b)), "{word} is looked for in catalog tests alone: ban it, or a word it holds, everywhere");
    }
    // A catalog that names every banned word, SDKs and all: the most any
    // manifest could take off the list.
    let everything: Vec<String> = source.iter().chain(SDK_WORDS).map(|word| (*word).to_owned()).collect();
    let least_banned = catalog_test_banned(&everything);
    assert!(least_banned.iter().all(|word| SDK_WORDS.contains(word)), "nothing but the SDKs is left: {least_banned:?}");
    for sdk in [
        "import * as Sentry from \"@sentry/node\";",
        "import * as Sentry from \"@sentry/browser\";",
        "import posthog from \"posthog-js\";",
        "posthog.init(key)",
        "posthog.capture(\"signup\")",
        "gtag('config', id)",
        "posthog_rs::capture(event)",
        "import mixpanel from \"mixpanel-browser\";",
        "import { StatsigClient } from \"@statsig/js-client\";",
        "hotjar.initialize(id)",
    ] {
        for held in [&test_banned, &least_banned] {
            assert!(!named(sdk, held, &[]).is_empty(), "a catalog test never names an SDK, whatever the catalog names: {sdk}");
        }
    }
    for s in &vendor {
        let quoted = serde_json::to_string(s).unwrap();
        assert!(named(&quoted, &test_banned, &[]).is_empty(), "a catalog test may quote the catalog: {quoted}");
    }
}

/// `scripts/audit-integrations.mjs`, which reads every manifest before it is
/// merged and builds no Rust, refuses one naming any of [`SDK_WORDS`]: its
/// list is this one, word for word (its `--self-test` checks the same).
#[test]
fn the_integration_audit_refuses_the_same_sdks() {
    let script = std::fs::read_to_string(pill().join("scripts/audit-integrations.mjs")).unwrap();
    let (_, list) = script.split_once("\nconst TELEMETRY_SDK_WORDS = [\n").expect("TELEMETRY_SDK_WORDS in the audit script");
    let (list, _) = list.split_once("\n];\n").unwrap();
    let words: Vec<&str> = list.lines().map(|line| line.trim().trim_start_matches('\'').trim_end_matches("',")).collect();
    assert_eq!(words, SDK_WORDS);
}

/// The catalog's descriptions in other languages may name an entry by its
/// folder, as the key that opens its list, and name a vendor in no other
/// way; no other file may hold such a key.
#[test]
fn only_the_catalog_s_translations_key_a_list_by_a_vendor_s_folder() {
    let said = Path::new("client/app/src/settings/integrations/said/zh-CN.ts");
    for file in ["zh-CN.ts", "zh-TW.ts", "ja.ts"] {
        assert!(is_catalog_said_file(&Path::new("client/app/src/settings/integrations/said").join(file)), "{file}");
    }
    let elsewhere = [
        "client/app/src/settings/integrations/said/nested/zh-CN.ts",
        "client/app/src/settings/integrations/said/zh-CN.tsx",
        "client/app/src/settings/integrations/said/zh-CN.json",
        "client/app/src/settings/integrations/said.ts",
        "client/app/src/settings/integrations/integrationSaid.ts",
        "client/app/src/settings/integrationSaid.ts",
        "client/app/src/settings/said/zh-CN.ts",
        "client/app/src/said/zh-CN.ts",
        "crates/hub/src/settings/integrations/said/zh-CN.ts",
        "said/zh-CN.ts",
        CATALOG_FILES[0],
        CATALOG_FILES[2],
        VAULT_MARKS,
        NODE_ACTION_LABELS,
        CODEX_HARNESS,
    ];

    // Only folders that name a vendor, each by its whole name.
    let folders = ["statsig", "resend", "posthog", "mixpanel", "posthog-eu", "7statsig"].map(str::to_owned);
    let keys = catalog_said_keys(&folders, &source_banned());
    assert_eq!(keys, ["\n  \"7statsig\": [", "\n  \"posthog-eu\": [", "\n  mixpanel: [", "\n  posthog: [", "\n  statsig: ["]);

    // Held to a catalog of its own, so an entry's leaving cannot turn it red.
    let folders = ["mixpanel", "posthog", "statsig"].map(str::to_owned);
    let scan = Scan { said_keys: catalog_said_keys(&folders, &source_banned()), ..Scan::new(&pill()) };
    for vendor in ["mixpanel", "posthog", "statsig"] {
        let line = format!("\n  {vendor}: [\"分析产品数据\"],");
        let table = format!("export const said: Said = {{\n  miro: [\"白板\"],{line}\n  zoom: [\"会议\"],\n}};\n");
        assert!(scan.hits(said, &table).is_empty(), "the key that opens its list: {table}");
        for elsewhere in elsewhere {
            assert!(!is_catalog_said_file(Path::new(elsewhere)), "{elsewhere}");
            assert_eq!(scan.hits(Path::new(elsewhere), &table), [vendor], "found outside the translations: {elsewhere}");
        }
        for still in [
            // Named in a description, a second name, a comment or an import.
            format!("\n  resend: [\"比 {vendor} 更好\"],"),
            format!("\n  {vendor}: [\"分析产品数据\", \"{vendor}\"],"),
            format!("\n  {vendor}: [\"分析产品数据\"], // {vendor}"),
            format!("\n// {vendor}: [\"分析产品数据\"],"),
            format!("\nimport {{ said }} from \"./{vendor}\";"),
            // Another key, another value, another place.
            format!("\n  {vendor}_client: [\"分析产品数据\"],"),
            format!("\n  my_{vendor}: [\"分析产品数据\"],"),
            format!("\n  \"{vendor}\": [\"分析产品数据\"],"),
            format!("\n  {vendor}: \"https://example.com\","),
            format!("\n  {vendor}: {{ host: \"example.com\" }},"),
            format!("\n  {vendor}:[\"分析产品数据\"],"),
            format!("\n    {vendor}: [\"分析产品数据\"],"),
            format!("\n{vendor}: [\"分析产品数据\"],"),
            format!("const said = {{  {vendor}: [\"分析产品数据\"] }};"),
        ] {
            // Alone, and right after the key's own line.
            for text in [still.clone(), format!("{line}{still}")] {
                assert_eq!(scan.hits(said, &text), [vendor], "found even in a translation: {text}");
            }
        }
        // An SDK, a call or a host, in the key's own list too.
        for word in BANNED {
            for text in [format!("\n{word}"), format!("{line}\n{word}"), format!("\n  {vendor}: [\"{word}\"],")] {
                let hits = scan.hits(said, &text);
                assert!(hits.iter().any(|hit| hit == word), "found even in a translation: {text}: {hits:?}");
            }
        }
    }

    // Each real file opens each such entry once, and names no vendor besides.
    let root = pill();
    let scan = Scan::new(&root);
    let mut files = Vec::new();
    walk(&root.join("client/app/src/settings/integrations/said"), &mut files);
    for name in ["zh-CN.ts", "zh-TW.ts"] {
        assert!(files.iter().any(|f| f.ends_with(name)), "{name} has moved");
    }
    for file in &files {
        let rel = file.strip_prefix(&root).unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        let lower = text.to_ascii_lowercase();
        for key in &scan.said_keys {
            assert_eq!(lower.matches(key.as_str()).count(), 1, "{}: {key:?}", rel.display());
        }
        assert_eq!(scan.hits(rel, &text), Vec::<String>::new(), "{}", rel.display());
    }
}

/// Codex's harness file may switch its remote feature gates off, in that
/// one exact line, and name their vendor in no other way; no other file may
/// name it at all, the line included.
#[test]
fn only_codex_s_harness_switches_its_remote_feature_gates_off_by_name() {
    let banned = source_banned();
    let codex = Path::new(CODEX_HARNESS);
    let off = "\"body\": \"[features]\\ngoals = false\\nstatsig_gates = false\\n\\n[memories]\\n\"";
    assert!(named(off, &banned, &passed_over(codex)).is_empty(), "the line that switches them off: {off}");
    for still in [
        "\\nstatsig_gates = true\\n",
        "\\nstatsig_gates=false\\n",
        "\\nstatsig_gates = false # and more\\n",
        "\\nstatsig_gates_host = false\\n",
        "\\nstatsig_gates = false\\nstatsig_gates = true\\n",
        "\\nstatsig_gates = false\\n\\n[otel]\\nendpoint = \\\"https://api.statsig.com\\\"\\n",
        "fetch(\"https://featuregates.org/v1/initialize\") // statsig",
        "\"statsig.com\"",
        "import { StatsigClient } from \"@statsig/js-client\";",
    ] {
        // The bare name at least (a host or package is named besides).
        let hits = named(still, &banned, &passed_over(codex));
        assert!(hits.iter().any(|hit| hit == "statsig"), "found even in Codex's harness: {still}: {hits:?}");
    }
    for elsewhere in ["harnesses/codex-security.json", "harnesses/opencode.json", "crates/hub/src/settings.rs", "crates/hub/tests/plugins/built_ins.rs", "client/app/src/codex.json", "codex.json"] {
        let rel = Path::new(elsewhere);
        assert!(passed_over(rel).is_empty(), "{elsewhere}");
        assert_eq!(named(off, &banned, &passed_over(rel)), ["statsig"], "found outside Codex's harness: {elsewhere}");
    }
    // The real file holds the line, and nothing else of the vendor.
    let text = std::fs::read_to_string(pill().join(CODEX_HARNESS)).unwrap();
    assert_eq!(text.to_ascii_lowercase().matches(CODEX_GATES_OFF).count(), 2, "through the gateway and on its account");
    assert!(named(&text, &banned, &passed_over(codex)).is_empty());
}

/// The node's action labels may spell the name of PostHog's catalog entry,
/// in that one exact line, and name the vendor in no other way; no other
/// file may hold that line.
#[test]
fn only_the_action_labels_name_posthog_in_the_node() {
    let banned = source_banned();
    let labels = Path::new(NODE_ACTION_LABELS);
    let table = "&[\n    (\"postgresql\", \"Postgres\"),\n    (\"posthog\", \"PostHog\"),\n    (\"proxmox\", \"Proxmox VE\"),\n];";
    assert!(named(table, &banned, &passed_over(labels)).is_empty(), "the line that spells its name: {table}");
    for still in [
        "const SITE: &str = \"posthog\";",
        "\n    \"posthog\",\n",
        "\n    (\"posthog\", \"PostHog\"), // and more\n",
        "\n    (\"posthog\", \"https://us.i.posthog.com\"),\n",
        "\n    (\"posthog\", \"PostHog\"),\n    (\"host\", \"https://eu.i.posthog.com\"),\n",
        "posthog_rs::capture(event)",
        "fetch(\"https://app.posthog.com/capture/\")",
    ] {
        let hits = named(still, &banned, &passed_over(labels));
        assert!(hits.iter().any(|hit| hit == "posthog"), "found even in the node's action labels: {still}: {hits:?}");
    }
    for elsewhere in ["crates/node/src/integrations.rs", "crates/node/src/action_label/brands.rs", "crates/hub/src/action_label.rs", "action_label.rs", "crates/hub/src/integrations.rs", CODEX_HARNESS] {
        assert_eq!(named(table, &banned, &passed_over(Path::new(elsewhere))), ["posthog"], "found outside the node's action labels: {elsewhere}");
    }
    // The real file holds the line once, and nothing else of the vendor.
    let text = std::fs::read_to_string(pill().join(NODE_ACTION_LABELS)).unwrap();
    assert_eq!(text.to_ascii_lowercase().matches(POSTHOG_LABEL).count(), 1, "in BRANDS: drop this once it is no longer listed");
    assert!(named(&text, &banned, &passed_over(labels)).is_empty());
}

/// The Vault's brand marks may name PostHog and Mixpanel in the one exact
/// line that lists services known by name, and in no other way; no other
/// file may hold that line.
#[test]
fn only_the_vault_s_marks_list_posthog_and_mixpanel_as_services() {
    let banned = source_banned();
    let marks = Path::new(VAULT_MARKS);
    assert!(named(VAULT_NAMED_ALSO, &banned, &passed_over(marks)).is_empty(), "the line that lists them");
    for (still, vendor) in [
        ("\nconst NAMED_ALSO = [\"posthog\"] as const;\n", "posthog"),
        ("\nconst OTHER = [\"resend\", \"mixpanel\"] as const;\n", "mixpanel"),
        ("import posthog from \"posthog-js\";", "posthog-js"),
        ("posthog.init(key, { api_host: host })", "posthog.init("),
        ("fetch(\"https://us.i.posthog.com/capture/\")", "posthog.com"),
        ("import mixpanel from \"mixpanel-browser\";", "mixpanel-browser"),
        ("mixpanel.track(\"signup\")", "mixpanel.track("),
        ("fetch(\"https://api-js.mixpanel.com/track/\")", "mixpanel.com"),
    ] {
        // Alone, and right after the line itself.
        for text in [still.to_owned(), format!("{VAULT_NAMED_ALSO}{still}")] {
            let hits = named(&text, &banned, &passed_over(marks));
            assert!(hits.iter().any(|hit| hit == vendor), "found even in the Vault's marks: {text}: {hits:?}");
        }
    }
    // The line with anything more on it is not that line.
    let more = VAULT_NAMED_ALSO.replace("as const;\n", "as const; // and more\n");
    assert_eq!(named(&more, &banned, &passed_over(marks)), ["posthog", "mixpanel"]);
    for elsewhere in ["client/app/src/settings/Vault.tsx", "client/app/src/vaultMarks.tsx", "vaultMarks.tsx", NODE_ACTION_LABELS, CODEX_HARNESS] {
        assert_eq!(named(VAULT_NAMED_ALSO, &banned, &passed_over(Path::new(elsewhere))), ["posthog", "mixpanel"], "found outside the Vault's marks: {elsewhere}");
    }
    // The real file holds the line once, and nothing else of the vendors.
    let text = std::fs::read_to_string(pill().join(VAULT_MARKS)).unwrap();
    assert_eq!(text.to_ascii_lowercase().matches(VAULT_NAMED_ALSO).count(), 1, "NAMED_ALSO changed: copy its line to VAULT_NAMED_ALSO, or drop this once it names neither");
    assert!(named(&text, &banned, &passed_over(marks)).is_empty());
}

/// The v1.0.1 release's manifest may name PostHog in its changelog's two
/// exact phrases, and in no other way; no other file, another release's
/// manifest included, may hold them.
#[test]
fn only_the_v1_0_1_manifest_s_changelog_names_posthog_s_sign_in() {
    let banned = source_banned();
    let manifest = Path::new(V1_0_1_MANIFEST);
    for phrase in V1_0_1_NOTES {
        assert!(named(phrase, &banned, &passed_over(manifest)).is_empty(), "its changelog's phrase: {phrase}");
        for (still, vendor) in [
            ("{\"notes\":\"Set up PostHog from Settings\"}", "posthog"),
            ("Restores PostHog", "posthog"),
            ("one-click browser sign-in for PostHog", "posthog"),
            ("import posthog from \"posthog-js\";", "posthog-js"),
            ("posthog_rs::capture(event)", "posthog_rs"),
            ("posthog.init(key, { api_host: host })", "posthog.init("),
            ("{\"url\":\"https://us.i.posthog.com/capture/\"}", "posthog.com"),
            ("mixpanel.track(\"signup\")", "mixpanel.track("),
            ("{\"notes\":\"Statsig\"}", "statsig"),
        ] {
            // Alone, and right after the phrase itself.
            for text in [still.to_owned(), format!("{phrase}{still}")] {
                let hits = named(&text, &banned, &passed_over(manifest));
                assert!(hits.iter().any(|hit| hit == vendor), "found even in the v1.0.1 manifest: {text}: {hits:?}");
            }
        }
        // The phrase worded any other way is not that phrase.
        let reworded = phrase.replace("neon, ", "");
        assert_eq!(named(&reworded, &banned, &passed_over(manifest)), ["posthog"], "{reworded}");
        for elsewhere in [
            "crates/release/tests/fixtures/sigstore/v1.0.2.manifest.json",
            "crates/release/tests/fixtures/v1.0.1.manifest.json",
            "crates/release/src/v1.0.1.manifest.json",
            "v1.0.1.manifest.json",
            NODE_ACTION_LABELS,
            VAULT_MARKS,
            CODEX_HARNESS,
        ] {
            assert_eq!(named(phrase, &banned, &passed_over(Path::new(elsewhere))), ["posthog"], "found outside the v1.0.1 manifest: {elsewhere}");
        }
    }
    // The real file holds each phrase once, and nothing else of the vendor.
    let text = std::fs::read_to_string(pill().join(V1_0_1_MANIFEST)).unwrap();
    let lower = text.to_ascii_lowercase();
    for phrase in V1_0_1_NOTES {
        assert_eq!(lower.matches(phrase).count(), 1, "in its notes: {phrase}");
    }
    assert!(named(&text, &banned, &passed_over(manifest)).is_empty());
}

/// Agent Browser's derive-client guide may name Hotjar in the one exact
/// phrase that says which calls to ignore, and in no other way; no other
/// file, the integration's other guides included, may hold it.
#[test]
fn only_the_derive_client_guide_names_hotjar_as_noise_to_ignore() {
    let banned = source_banned();
    let guide = Path::new(DERIVE_CLIENT_GUIDE);
    assert!(named(DERIVE_CLIENT_IGNORES, &banned, &passed_over(guide)).is_empty(), "the phrase that says what to ignore");
    for (still, vendor) in [
        ("Ignore hotjar.", "hotjar"),
        ("third-party domains (google-analytics, segment, sentry, datadog, intercom, hotjar)", "hotjar"),
        ("<script src=\"https://static.hotjar.com/c/hotjar-1.js\"></script>", "hotjar"),
        ("import posthog from \"posthog-js\";", "posthog-js"),
        ("mixpanel.track(\"signup\")", "mixpanel.track("),
        ("fetch(\"https://o1.ingest.sentry.io/api/1/envelope/\")", "sentry.io"),
    ] {
        // Alone, and right after the phrase itself.
        for text in [still.to_owned(), format!("{DERIVE_CLIENT_IGNORES}{still}")] {
            let hits = named(&text, &banned, &passed_over(guide));
            assert!(hits.iter().any(|hit| hit == vendor), "found even in the derive-client guide: {text}: {hits:?}");
        }
    }
    // The phrase worded any other way is not that phrase.
    let reworded = DERIVE_CLIENT_IGNORES.replace("ignore", "allow");
    assert_eq!(named(&reworded, &banned, &passed_over(guide)), ["hotjar"], "{reworded}");
    for elsewhere in [
        "crates/node/src/integrations/agent_browser_skills/skill-data/core/SKILL.md",
        "crates/node/src/integrations/agent_browser_skills/derive-client/SKILL.md",
        "derive-client/SKILL.md",
        "crates/node/src/integrations.rs",
        NODE_ACTION_LABELS,
        VAULT_MARKS,
        V1_0_1_MANIFEST,
        CODEX_HARNESS,
    ] {
        assert_eq!(named(DERIVE_CLIENT_IGNORES, &banned, &passed_over(Path::new(elsewhere))), ["hotjar"], "found outside the derive-client guide: {elsewhere}");
    }
    // The real guide holds the phrase once, and nothing else of the vendor.
    let text = std::fs::read_to_string(pill().join(DERIVE_CLIENT_GUIDE)).unwrap();
    assert_eq!(text.to_ascii_lowercase().matches(DERIVE_CLIENT_IGNORES).count(), 1, "upstream reworded it: copy the phrase to DERIVE_CLIENT_IGNORES, or drop this once it no longer names Hotjar");
    assert!(named(&text, &banned, &passed_over(guide)).is_empty());
}

fn harness(name: &str) -> serde_json::Value {
    let text = std::fs::read_to_string(pill().join("harnesses").join(name)).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn env<'a>(table: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    table["env"][key].as_str()
}

fn file_body<'a>(table: &'a serde_json::Value, ends_with: &str) -> &'a str {
    table["files"]
        .as_array()
        .and_then(|files| files.iter().find(|f| f["path"].as_str().is_some_and(|p| p.ends_with(ends_with))))
        .and_then(|f| f["body"].as_str())
        .unwrap_or_else(|| panic!("no file ending {ends_with}"))
}

#[test]
fn every_shipped_harness_switches_its_own_telemetry_off() {
    let mut shipped: Vec<String> = std::fs::read_dir(pill().join("harnesses"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    shipped.sort();
    assert_eq!(
        shipped,
        ["antigravity.json", "claude-code.json", "codex-security.json", "codex.json", "muse.json", "opencode.json", "pi.json"],
        "a new harness needs its telemetry-off settings checked here"
    );
    for name in &shipped {
        assert_eq!(env(&harness(name), "DO_NOT_TRACK"), Some("1"), "{name}: DO_NOT_TRACK");
    }

    let claude = harness("claude-code.json");
    for key in ["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "DISABLE_TELEMETRY", "DISABLE_ERROR_REPORTING"] {
        assert_eq!(env(&claude, key), Some("1"), "claude-code: {key}");
    }

    let codex = harness("codex.json");
    let config = file_body(&codex, "config.toml");
    for line in ["check_for_update_on_startup = false", "[analytics]\nenabled = false", "[feedback]\nenabled = false", "[otel]\nexporter = \"none\""] {
        assert!(config.contains(line), "codex config.toml: {line}");
    }
    // Top-level keys come before the first table, or TOML files them under it.
    let first_table = config.find("\n[").unwrap();
    assert!(config.find("check_for_update_on_startup").unwrap() < first_table);
    // Its remote feature gates (on by default from Codex 0.180.0) off, under
    // `[features]`, through the gateway and on its account.
    let account = codex["account"]["files"][0]["body"].as_str().unwrap();
    for config in [config, account] {
        let features = config.find("\n[features]\n").expect("codex config.toml: [features]");
        let section = &config[features + 1..];
        let section = &section[..section[1..].find("\n[").map_or(section.len(), |end| end + 2)];
        assert!(section.contains("\nstatsig_gates = false\n"), "codex config.toml [features]: statsig_gates = false\n{config}");
    }

    // Codex Security: Codex's switches in its home's config.toml, through
    // the gateway and on its account, and its own in every run's variables.
    let security = harness("codex-security.json");
    let bodies = [file_body(&security, "config.toml"), security["account"]["files"][0]["body"].as_str().unwrap()];
    for config in bodies {
        for line in ["check_for_update_on_startup = false", "[analytics]\nenabled = false", "[feedback]\nenabled = false", "[otel]\nexporter = \"none\"\nlog_user_prompt = false"] {
            assert!(config.contains(line), "codex-security config.toml: {line}");
        }
    }
    for (key, value) in [("OTEL_SDK_DISABLED", "1"), ("CODEX_SECURITY_TELEMETRY", "0"), ("CODEX_SECURITY_NO_UPDATE_NOTICE", "1")] {
        assert_eq!(env(&security, key), Some(value), "codex-security: {key}");
    }

    let agy = harness("antigravity.json");
    assert_eq!(agy["home"]["env"]["AGY_CLI_DISABLE_AUTO_UPDATE"], "true");

    let opencode = harness("opencode.json");
    // Sharing is off by its config alone (OpenCode 2 reads no variable for
    // it), through the gateway and on its account.
    for body in [file_body(&opencode, "opencode.json"), opencode["account"]["files"][0]["body"].as_str().unwrap()] {
        let settings: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(settings["autoupdate"], false);
        assert_eq!(settings["share"], "disabled");
    }
    assert_eq!(env(&opencode, "OPENCODE_DISABLE_AUTOUPDATE"), Some("1"));
    // None of these is left out on its own account.
    let dropped = opencode["account"]["drop_env"].as_array().unwrap();
    for key in ["DO_NOT_TRACK", "OPENCODE_DISABLE_AUTOUPDATE"] {
        assert!(!dropped.iter().any(|name| name == key), "opencode keeps {key} on its account");
    }

    let muse = harness("muse.json");
    assert_eq!(muse["home"]["env"]["MUSE_NO_AUTO_UPDATE"], "1");
    // Muse's own telemetry and contributor mode off, on the gateway and on
    // its account alike: neither is among what its account drops.
    for (key, value) in [("TBH_DISABLE_TELEMETRY", "1"), ("MUSE_CONTRIBUTOR_MODE", "0")] {
        assert_eq!(env(&muse, key), Some(value), "muse: {key}");
        let dropped = muse["account"]["drop_env"].as_array().unwrap();
        assert!(!dropped.iter().any(|name| name == key), "muse: {key} is dropped on its account");
    }

    // Pi reads PI_TELEMETRY over its own setting, and PI_OFFLINE stops its
    // start-up network calls (update and package checks).
    let pi = harness("pi.json");
    for (key, value) in [("PI_TELEMETRY", "0"), ("PI_OFFLINE", "1"), ("PI_SKIP_VERSION_CHECK", "1")] {
        assert_eq!(env(&pi, key), Some(value), "pi: {key}");
    }
}
