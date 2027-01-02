//! Planning a run (`architecture/integrations` §5): an integration's manifest,
//! a profile and a caller's level made into the one [`IntegrationRunSpec`] its
//! machine is sent, or the words it is refused with. A thread's run, a probe,
//! the owner's setup steps and an MCP server's are all planned here, and what
//! a call from another machine may not say is refused before it is sent.

use super::*;

/// A level, as the manifest says it.
pub(super) fn plugin_tier(tier: CapabilityTier) -> pill_plugin::integration::CapabilityTier {
    match tier {
        CapabilityTier::ReadOnly => pill_plugin::integration::CapabilityTier::ReadOnly,
        CapabilityTier::Standard => pill_plugin::integration::CapabilityTier::Standard,
        CapabilityTier::Admin => pill_plugin::integration::CapabilityTier::Admin,
    }
}

/// A manifest's level, as the record says it.
pub(super) fn proto_tier(tier: pill_plugin::integration::CapabilityTier) -> CapabilityTier {
    match tier {
        pill_plugin::integration::CapabilityTier::ReadOnly => CapabilityTier::ReadOnly,
        pill_plugin::integration::CapabilityTier::Standard => CapabilityTier::Standard,
        pill_plugin::integration::CapabilityTier::Admin => CapabilityTier::Admin,
    }
}

/// The level a call runs at: its grant held down to a level the
/// integration offers, never lifted; none when the grant is below every
/// one (the call is then refused by [`tier_allows_offered`]).
pub fn effective_tier(entry: &Entry, granted: CapabilityTier) -> Option<CapabilityTier> {
    clamp_to_offered(&entry.offered_tiers(), granted)
}

/// The grant a call runs under: held down to the manifest's
/// `runtime.proxy_max_tier` when it comes from another machine or a
/// sandbox (`proxied`), never lifted; as given on the hosting machine.
pub fn proxy_granted(entry: &Entry, granted: CapabilityTier, proxied: bool) -> CapabilityTier {
    match entry.manifest.runtime.proxy_max_tier.map(proto_tier) {
        Some(most) if proxied => granted.min(most),
        _ => granted,
    }
}

/// A refusal of a call [`proxy_granted`] held down, saying why its level
/// is lower than its grant.
pub(super) fn proxy_clamp_said(entry: &Entry, given: CapabilityTier, granted: CapabilityTier, why: String) -> String {
    if granted >= given {
        return why;
    }
    format!(
        "{why}. Called from another machine or a sandbox, {} runs at most {} whatever the grant (`runtime.proxy_max_tier`): run it from a thread on the machine that keeps it for more",
        entry.name(),
        granted.as_str().replace('_', "-")
    )
}

/// [`plan_run_for_tier`] for a call [`proxy_granted`] may have held down
/// from its grant (`given`) to `granted`. Refused only for that (its own
/// grant's level would run it), it says so ([`proxy_clamp_said`]): the
/// caller may hold the level the refusal names already.
pub(super) fn plan_run_held(entry: &Entry, profile: &str, given: CapabilityTier, granted: CapabilityTier, tier: CapabilityTier, argv: &[String]) -> Result<IntegrationRunSpec, String> {
    plan_run_for_tier(entry, profile, tier, argv).map_err(|why| {
        let own = effective_tier(entry, given).unwrap_or(given);
        if granted < given && plan_run_for_tier(entry, profile, own, argv).is_ok() {
            proxy_clamp_said(entry, given, granted, why)
        } else {
            why
        }
    })
}

/// Whether `argv` breaks no rule a level may set of its own at `tier`: it
/// passes no blocked flag, by its exact name or, where the manifest
/// normalizes them, by another spelling or, where it reads older `argparse`
/// clusters, after `=`, and holds no blocked value.
pub(super) fn flags_pass_at(entry: &Entry, tier: CapabilityTier, fixed: &[String], after: &[String], argv: &[String]) -> bool {
    let blocked = entry.blocked_flags_for(Some(tier));
    let (runtime, level) = (&entry.manifest.runtime, Some(plugin_tier(tier)));
    blocked_flag(&blocked, fixed, after, argv).is_none()
        && (!runtime.normalize_blocked_flags() || normalized_blocked_flag(&blocked, fixed, after, argv).is_none())
        && (!runtime.argparse_clusters() || argparse_blocked_flag(&blocked, fixed, after, argv).is_none())
        && blocked_arg_prefix(&runtime.arg_prefixes_blocked_at(level), argv).is_none()
        && blocked_flag_value_substring(&runtime.flag_value_substrings_blocked_at(level), fixed, after, argv).is_none()
        && flag_value_off_hosts(&runtime.flag_value_hosts_at(level), fixed, after, argv).is_none()
}

/// The least level above `held` the integration offers that runs `argv`
/// with the flags and values it passes: none when one of them is blocked at
/// every level, or no such level's list names its command.
fn flags_allowed_at(entry: &Entry, held: CapabilityTier, fixed: &[String], after: &[String], argv: &[String]) -> Option<CapabilityTier> {
    let (rules, offered) = (entry.tier_rules(), entry.offered_tiers());
    [CapabilityTier::Standard, CapabilityTier::Admin]
        .into_iter()
        .filter(|tier| *tier > held && tier_offered(&offered, *tier))
        .find(|tier| flags_pass_at(entry, *tier, fixed, after, argv) && tier_allows_offered(&rules, &offered, *tier, CapabilityTier::Admin, argv).is_ok())
}

/// Why no level runs `argv`, by a rule none may set of its own: it names a
/// config file in place of the run's, or holds a word, a flag's value or a
/// dotted flag the manifest blocks outright. [`flags_pass_at`] reads the rest.
fn refused_at_every_level(entry: &Entry, spec: &ProfileSpec, prefix_args: &[String], argv: &[String]) -> Option<String> {
    let runtime = &entry.manifest.runtime;
    // A run's own config file, secret or pinned, is pill's to name: no call
    // points the tool at another, whatever the manifest's blocked flags say.
    let config_flags = spec.secret_config_file.iter().map(|config| &config.flag).chain(spec.pinned_config_file.iter().map(|config| &config.flag));
    for config_flag in config_flags {
        if let Some(rule) = config_flag_override(config_flag, prefix_args, &runtime.args, argv) {
            return Some(blocked_flag_reason(&rule, entry.name()));
        }
        if runtime.normalize_blocked_flags() {
            if let Some(rule) = config_flag_override_normalized(config_flag, prefix_args, &runtime.args, argv) {
                return Some(blocked_flag_reason(&rule, entry.name()));
            }
        }
        if runtime.argparse_clusters() {
            if let Some(rule) = config_flag_override_argparse(config_flag, prefix_args, &runtime.args, argv) {
                return Some(argparse_blocked_flag_reason(&rule, entry.name()));
            }
        }
    }
    if let Some((sub, _)) = blocked_arg_substring(&runtime.blocked_arg_substrings, argv) {
        return Some(blocked_arg_substring_reason(sub, entry.name()));
    }
    // A flag value ending in a blocked suffix (`runtime.blocked_flag_value_suffixes`:
    // Pandoc's `-t ./wlua`), the plugin runner's and the node's one rule.
    let value_suffixes: Vec<_> = runtime.blocked_flag_value_suffixes.iter().map(pill_plugin::integration::BlockedFlagValueSuffix::rule).collect();
    if let Some(hit) = blocked_flag_value_suffix(&value_suffixes, argv) {
        return Some(blocked_flag_value_suffix_reason(hit.rule, hit.attached_short, entry.name()));
    }
    (runtime.block_dotted_flags() && dotted_flag(argv).is_some()).then(|| dotted_flag_reason(entry.name()))
}

/// A flag and its value, as one word when the flag ends in `=`.
fn flag(words: &mut Vec<String>, flag: &str, value: &str) {
    if flag.ends_with('=') {
        words.push(format!("{flag}{value}"));
    } else {
        words.push(flag.to_owned());
        words.push(value.to_owned());
    }
}

/// What the hosting node runs for `argv` on `profile`, worked out from the
/// manifest: or why it may not run at all. The blocked subcommands are
/// checked here with the plugin runner's own matcher, on the vector as it
/// will run, and again on the node. Its caller's level unknown, every
/// blocked flag holds, a level's own too ([`plan_run_for_tier`]).
pub fn plan_run(entry: &Entry, profile: &str, argv: &[String]) -> Result<IntegrationRunSpec, String> {
    plan_program(entry, profile, argv, false, None)
}

/// [`plan_run`] for a caller whose call runs at `tier` ([`effective_tier`]):
/// held to the blocked flags that hold there, here and on the node (Stripe
/// Link's `spend-request retrieve --include` at read-only alone).
pub fn plan_run_for_tier(entry: &Entry, profile: &str, tier: CapabilityTier, argv: &[String]) -> Result<IntegrationRunSpec, String> {
    plan_program(entry, profile, argv, false, Some(tier))
}

/// A proxied run's caller's words, held to its own folder before the hub
/// sends it ([`proxied_escaping_word_with`]: `fileb:///etc/hosts`,
/// `--in=$HOME/x`, `../secret`, `${UNSET:-/etc/passwd}`, and, where the
/// manifest says so, a bare `$HOME` or a coder path such as
/// `text:/etc/passwd`; the value of one of its `non_path_flags`, `gh`'s
/// `--jq` filter, and a positional word of one of its
/// `non_path_positionals`, `gh search code /tx/info`, read with fewer
/// heuristics); the node refuses them again. A run on the caller's own
/// machine is its own to name paths on.
/// Held as on a macOS or Linux host ([`proxied_path_check_for_os`] with no
/// OS said): where the hosting machine is known, say its OS.
pub(crate) fn proxied_path_check(run: &IntegrationRunSpec) -> Result<(), String> {
    proxied_path_check_for_os(run, None)
}

/// [`proxied_path_check`] on the machine whose own words for its system
/// are `host_os` (`pill_proto::Node::os`: `Windows 11`, `macOS 27`): on a
/// Windows host a drive-relative `C:x` (`--a=b:c`) and a bare or chained
/// `%NAME%` (`%USERPROFILE%`) name a host path too (`#51068` N2), as the
/// node there says again; on any other, or one not known, they pass
/// (`X:100-200`, `%foo%`).
pub(crate) fn proxied_path_check_for_os(run: &IntegrationRunSpec, host_os: Option<&str>) -> Result<(), String> {
    if !run.proxied {
        return Ok(());
    }
    let windows_host = host_os.and_then(pill_proto::integrations_exec::os_kind_of) == Some("windows");
    let opts = EscapeOptions::of_run_on(run, windows_host);
    match proxied_escaping_word_with(&run.argv, opts, &run.non_path_flags, &run.non_path_positionals) {
        // A build is read where it is by AppDrop's own tools, never named
        // to a run held in its own folder.
        Some(word) if run.integration_id == appdrop::INTEGRATION => Err(format!("{} AppDrop builds are published with `{}` (it reads the build where this thread runs, cloud sandboxes too, and keeps the link's key), and crash reports read with `{}`", escape_reason(word, opts), appdrop::PUBLISH_TOOL, appdrop::CRASHES_TOOL)),
        Some(word) => Err(escape_reason(word, opts)),
        // Where the program expands its arguments, a word naming a
        // variable the run sets empty (`#44663`: `.$FOO_PAGER./etc/passwd`
        // is `../etc/passwd` once expanded), as far as the plan says; the
        // node reads its run's own environment again, kept secrets too.
        None if run.block_bare_env_vars => match proxied_empty_env_ref(&run.argv, spec_empty_env_vars(run)) {
            Some((var, _)) => Err(empty_env_ref_reason(var)),
            None => Ok(()),
        },
        None => Ok(()),
    }
}

/// What a proxied `github` call that ran into the host's `git` block is
/// told, beside its own output (`itm_01MAAXY6A78JFG9HK51WGEKPFJ`).
pub(crate) const GITHUB_GIT_BLOCKED_HINT: &str = "`git` is blocked on proxied/sandbox calls by design. Open pull requests with `gh api -X POST repos/OWNER/REPO/pulls --input -`; pass `--repo OWNER/REPO` for repo-scoped commands; use Pill's hub git tools (`git_fetch`, `branch_publish`, `branch_push`) or workspace `git` for git operations.";

/// A proxied `github` call whose `gh` subcommand always spawns `git`
/// (`pr create`, even with `--repo`, `--base`, `--head` and a body;
/// `pr checkout`; `repo clone`): refused on the hub, before a machine is
/// asked, with the way that works from elsewhere. `git` itself stays
/// blocked on the host (`EXEC_HELPERS_REFUSED`). Read with no false
/// positive: any flag it does not know before the subcommand, a help
/// request, or words after `--` alone leave the call to run.
pub(crate) fn proxied_github_git_check(run: &IntegrationRunSpec) -> Result<(), String> {
    if !run.proxied || run.integration_id != "github" {
        return Ok(());
    }
    let words: Vec<&str> = run.argv.iter().map(String::as_str).take_while(|word| *word != "--").collect();
    // Help is printed, never run: no `git` spawned.
    if words.iter().any(|word| matches!(*word, "-h" | "--help")) {
        return Ok(());
    }
    let mut rest = words.into_iter();
    let Some(cmd) = rest.next() else { return Ok(()) };
    if cmd.starts_with('-') {
        return Ok(());
    }
    let sub = loop {
        let Some(word) = rest.next() else { return Ok(()) };
        match word {
            "-R" | "--repo" => {
                if rest.next().is_none() {
                    return Ok(());
                }
            }
            _ if word.starts_with("-R=") || word.starts_with("--repo=") => {}
            _ if word.starts_with('-') => return Ok(()),
            _ => break word,
        }
    };
    let (cmd, sub) = (cmd.to_ascii_lowercase(), sub.to_ascii_lowercase());
    match (cmd.as_str(), sub.as_str()) {
        // `new` is `gh pr create`'s own alias.
        ("pr", "create" | "new") => Err("`gh pr create` spawns `git`, which is blocked on proxied/sandbox calls by design. Open pull requests with `gh api -X POST repos/OWNER/REPO/pulls --input -` (JSON body with `title`, `head`, `base`, `body`).".into()),
        ("pr", "checkout") | ("repo", "clone") => Err(format!("`gh {cmd} {sub}` spawns `git`, which is blocked on proxied/sandbox calls by design. Use Pill's hub git tools (`git_fetch`, `branch_publish`, `branch_push`) or `git` in your workspace instead.")),
        _ => Ok(()),
    }
}

/// A `gh` run's error output saying its `git` was refused by the host's
/// sandbox: macOS Seatbelt's `operation not permitted`, Linux Landlock's
/// `permission denied`.
pub(crate) fn github_git_blocked_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("git") && (lower.contains("operation not permitted") || lower.contains("permission denied"))
}

/// [`plan_run`], or, for `setup` (the host's own steps: a profile's check,
/// an owner's sign-in), a `stdio_mcp` server's program too: the hosting
/// machine starts it for its handshake and test tool ([`plan_probe`]),
/// never for an agent's call.
fn plan_program(entry: &Entry, profile: &str, argv: &[String], setup: bool, tier: Option<CapabilityTier>) -> Result<IntegrationRunSpec, String> {
    let manifest = &entry.manifest;
    match manifest.runtime.mode {
        RuntimeMode::Cli => {}
        RuntimeMode::StdioMcp if setup => {}
        RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp => return Err(format!("{} is an MCP server, not a program run once per call: use it through its MCP tools", entry.name())),
    }
    let program = manifest.runtime.command().trim().to_owned();
    program_check(&program).map_err(|_| format!("{} runs a program from its package, which is not run for other machines yet", entry.name()))?;
    // A shell or launcher never runs; an interpreter only with its script
    // or module pinned (`node ./server.js`, `python3 -m tool`), as the
    // manifest's check holds it and the node checks it again.
    if is_shell(&program) || (is_interpreter(&program) && !pins_script(&program, &manifest.runtime.args)) {
        return Err(format!("{} runs {program}, which runs other programs or code: it is never run as an integration", entry.name()));
    }
    check_argv(argv)?;
    pill_proto::integrations_exec::profile_key_check(profile)?;

    let spec = manifest.profile_spec();
    let mut prefix_args = Vec::new();
    let mut profile_env = BTreeMap::new();
    let missing = |what: &str| format!("{}'s manifest names no {what}", entry.name());
    match spec.isolation {
        ProfileIsolationStrategy::XdgEnv => {}
        ProfileIsolationStrategy::ConfigDirFlag => flag(&mut prefix_args, spec.config_dir_flag.as_deref().ok_or_else(|| missing("config_dir_flag"))?, PROFILE_DIR),
        ProfileIsolationStrategy::ProfileFlag => flag(&mut prefix_args, spec.profile_flag.as_deref().ok_or_else(|| missing("profile_flag"))?, profile),
        ProfileIsolationStrategy::KeychainNamespace => {
            profile_env.insert(spec.profile_env_var.clone().ok_or_else(|| missing("profile_env_var"))?, format!("pill.{}.{profile}", manifest.id));
        }
        ProfileIsolationStrategy::OauthTokenSet => {
            profile_env.insert(spec.profile_env_var.clone().ok_or_else(|| missing("profile_env_var"))?, format!("{PROFILE_DIR}/tokens"));
        }
    }
    // A config variable the node already points into the profile (Baku's
    // `BAKU_RUNTIME_DIR`) is left to the node's isolation. One folder per
    // machine (`config_dir_scope: per_machine`, B0.7 P2-2: one `bsk`
    // service on its fixed port for every browser profile) is the
    // integration's shared folder on the host, never one profile's.
    let config_dir = if spec.config_dir_scope == ConfigDirScope::PerMachine { SHARED_DIR } else { PROFILE_DIR };
    if spec.isolation == ProfileIsolationStrategy::ConfigDirFlag && spec.config_dir_scope == ConfigDirScope::PerMachine {
        for word in &mut prefix_args {
            *word = word.replace(PROFILE_DIR, SHARED_DIR);
        }
    }
    if let Some(name) = spec.config_dir_env.as_ref().filter(|name| !isolated(name)) {
        profile_env.insert(name.clone(), config_dir.to_owned());
    }
    // The name its sessions go under in a service a machine's profiles
    // share (`profiles.session_scope_env`: `BSK_SCOPE`), no other profile's:
    // an agent's call puts its thread after it ([`scope_to_thread`]).
    if let Some(name) = &spec.session_scope_env {
        if profile_env.insert(name.clone(), format!("pill.{}.{profile}", manifest.id)).is_some() {
            return Err(format!("{}'s manifest names {name} twice for a profile", entry.name()));
        }
    }
    // A manifest whose variables the node would refuse fails here, when the
    // run is planned.
    let secret_envs: Vec<String> = manifest.secret_envs().into_iter().collect();
    for name in profile_env.keys().chain(&secret_envs) {
        if !env_name_ok(name) || env_reserved(name) {
            return Err(format!("{}'s manifest names {name} for a profile or a secret, which no integration may set", entry.name()));
        }
    }
    // An interpreter's pinned words (`./script`, `-m module`) run first,
    // ahead of the profile's flag, and are never read as a subcommand (the
    // plugin runner's and the node's rule).
    let (fixed, after) = pinned_split(&program, &prefix_args, &manifest.runtime.args);
    let pinned = manifest.runtime.args.len() - after.len();
    if let Some(prefix) = pill_plugin::runner::blocked_prefix_in(&manifest.runtime.blocked_subcommands, &fixed, after, argv) {
        return Err(blocked_subcommand_reason(prefix, entry.name(), starts_with_flag(argv)));
    }
    let blocked_flags = entry.blocked_flags_for(tier);
    // A flag blocked at the caller's level alone names the level that
    // allows it; one blocked at every level, or its level unknown, none,
    // nor does a call another rule refuses at every level.
    // `--profile` refused where Pill keeps the profiles says where one is
    // named; never where there is only one to name.
    let allowed_above = || {
        let held = tier.filter(|_| refused_at_every_level(entry, &spec, &prefix_args, argv).is_none())?;
        Some((held, flags_allowed_at(entry, held, &fixed, after, argv)?))
    };
    let refused = |why: String| match allowed_above() {
        Some((held, allowed_at)) => allowed_above_reason(&why, held, allowed_at),
        None => why,
    };
    let flag_refused = |rule: &BlockedFlagRule| {
        let why = refused(blocked_flag_reason(rule, entry.name()));
        if rule.flag == "--profile" && rule.subcommand.is_none() && spec.multi_profile {
            format!("{why}; pass `profile` as a top-level argument to `integration_exec` instead")
        } else {
            why
        }
    };
    if let Some(rule) = blocked_flag(&blocked_flags, &fixed, after, argv) {
        return Err(flag_refused(rule));
    }
    // A blocked flag by another spelling (`runtime.normalize_blocked_flags`:
    // `--allowNet` for `--allow-net`, `--L` for `-L`), the plugin runner's
    // and the node's one rule, on every run, proxied or not.
    let normalize = manifest.runtime.normalize_blocked_flags();
    if normalize {
        if let Some(rule) = normalized_blocked_flag(&blocked_flags, &fixed, after, argv) {
            return Err(flag_refused(rule));
        }
    }
    // A one-letter blocked flag in a single-dash word's tail after `=`
    // (`runtime.argparse_clusters`: older `argparse` reads `-m=b` as
    // `-m -b`), the plugin runner's and the node's one rule.
    let argparse = manifest.runtime.argparse_clusters();
    if argparse {
        if let Some(rule) = argparse_blocked_flag(&blocked_flags, &fixed, after, argv) {
            return Err(argparse_tail_reason(&flag_refused(rule)));
        }
    }
    if let Some(why) = refused_at_every_level(entry, &spec, &prefix_args, argv) {
        return Err(why);
    }
    // The prefixes of every level and of the caller's own
    // (`runtime.tier_blocked_arg_prefixes`), sent to the node as one list, so
    // one from before the level's own still holds them.
    let level = tier.map(plugin_tier);
    let blocked_arg_prefixes = manifest.runtime.arg_prefixes_blocked_at(level);
    if let Some((prefix, _)) = blocked_arg_prefix(&blocked_arg_prefixes, argv) {
        return Err(refused(blocked_arg_prefix_reason(prefix, entry.name())));
    }
    // A flag value holding what the manifest blocks for it
    // (`runtime.blocked_flag_value_substrings`: a `/` in Azure's `ad user show
    // --id`), and an address at none of its hosts (`runtime.flag_value_hosts`:
    // `keyvault secret show --id`), at the caller's level: the plugin
    // runner's and the node's one rule each.
    let value_substrings = manifest.runtime.flag_value_substrings_blocked_at(level);
    if let Some((rule, substring)) = blocked_flag_value_substring(&value_substrings, &fixed, after, argv) {
        return Err(refused(blocked_flag_value_substring_reason(rule, substring, entry.name())));
    }
    // A name the program reads once it has taken out its own quoting
    // (`runtime.blocked_unquoted_names`: FFmpeg's `data:`), at every level.
    if let Some((name, _)) = pill_proto::integrations_exec::blocked_unquoted_name(&manifest.runtime.blocked_unquoted_names, argv) {
        return Err(pill_proto::integrations_exec::blocked_unquoted_name_reason(name, entry.name()));
    }
    let value_hosts = manifest.runtime.flag_value_hosts_at(level);
    if let Some(rule) = flag_value_off_hosts(&value_hosts, &fixed, after, argv) {
        return Err(refused(flag_value_off_hosts_reason(rule, entry.name())));
    }
    // The opt-outs: the baseline is forced on the node anyway, and a
    // switch of it said the tool's own equal way (`DISABLE_TELEMETRY=true`)
    // goes on as said.
    let mut env_defaults = BTreeMap::new();
    for (name, value) in &manifest.runtime.env_overrides {
        if TELEMETRY_BASELINE.iter().any(|(forced, _)| forced == name) {
            if baseline_equivalent(value) && value != "1" {
                env_defaults.insert(name.clone(), value.clone());
            }
            continue;
        }
        if env_reserved(name) {
            return Err(format!("{}'s manifest sets {name}, which no integration may", entry.name()));
        }
        env_defaults.insert(name.clone(), value.clone());
    }
    // The caller's level's own switches (`runtime.tier_runtime`: wacli's
    // `WACLI_READONLY`, zizmor's `ZIZMOR_OFFLINE`), on an agent's
    // run alone, at its level or, unknown, the lowest offered: never on the
    // host's own setup steps, which are no level's.
    let pins = if setup { TierPins::default() } else { manifest.runtime.tier_pins(tier.map(plugin_tier)) };
    let mut run = IntegrationRunSpec {
        integration_id: entry.id.clone(),
        profile: profile.to_owned(),
        program,
        fixed_args: manifest.runtime.args.clone(),
        prefix_args,
        argv: argv.to_vec(),
        env_defaults,
        profile_env,
        required_secret_envs: required_secret_envs_for(manifest, None, &secret_envs),
        secret_envs,
        proxied: false,
        blocked_subcommands: manifest.runtime.blocked_subcommands.clone(),
        blocked_flags,
        blocked_arg_prefixes,
        blocked_arg_substrings: manifest.runtime.blocked_arg_substrings.clone(),
        blocked_flag_value_suffixes: manifest.runtime.blocked_flag_value_suffixes.iter().map(pill_plugin::integration::BlockedFlagValueSuffix::rule).collect(),
        blocked_flag_value_substrings: value_substrings,
        flag_value_hosts: value_hosts,
        block_dotted_flags: manifest.runtime.block_dotted_flags(),
        blocked_unquoted_names: manifest.runtime.blocked_unquoted_names.clone(),
        normalize_blocked_flags: manifest.runtime.normalize_blocked_flags(),
        argparse_clusters: manifest.runtime.argparse_clusters(),
        block_bare_env_vars: manifest.runtime.block_bare_env_vars(),
        block_coder_paths: manifest.runtime.block_coder_paths(),
        block_ffmpeg_paths: manifest.runtime.block_ffmpeg_paths(),
        non_path_flags: manifest.runtime.non_path_flags.iter().map(pill_plugin::integration::NonPathFlag::rule).collect(),
        non_path_positionals: manifest.runtime.non_path_positionals.iter().map(pill_plugin::integration::NonPathPositional::rule).collect(),
        pair_link_regex: entry.pair_link_regex()?,
        allowed_hosts: manifest_hosts(manifest),
        allowed_cidrs: manifest_cidrs(manifest),
        exec_helpers: exec_helpers(entry)?,
        // The manifest's own; its profile's, once it is known
        // ([`plan_profile`]).
        egress_ports: manifest.egress_ports(None, &BTreeMap::new()),
        // A call from elsewhere's alone to be held to: a local run reads none.
        allowed_unix_sockets: if manifest.runtime.mode == RuntimeMode::Cli { manifest.permissions.unix_sockets.clone() } else { Vec::new() },
        // Every run of it is scrubbed as its manifest says, an owner's step
        // and a probe's test too.
        output_redaction: entry.output_redaction()?,
        // A custom plugin's package, where an interpreter's pinned script
        // or Java's pinned `-jar ./tool.jar` is found on its machine (the
        // node checks it again). A built-in's JAR is its install's.
        package_dir: if pinned == 1 || (pinned == 2 && pins_jar(&manifest.runtime.args)) { entry.package_dir.clone() } else { None },
        // An agent's run at read-only (or its level unknown, the lowest)
        // takes no standard input unless its manifest says its read-only
        // subcommands read it as data, and none at any level where its
        // manifest refuses it (`runtime.deny_stdin`): refused here and on
        // the node. The host's own setup steps are no level's.
        disallow_stdin: !setup && manifest.runtime.refuses_stdin_at(level),
        // Nor any files, whatever its manifest says of its input; and none
        // at any level unless its manifest lets it be given them: what a
        // tool reads from its working folder can undo every block above.
        disallow_input_files: !manifest.runtime.allow_input_files() || (!setup && tier.is_none_or(|tier| tier == CapabilityTier::ReadOnly)),
        blocked_input_files: manifest.runtime.blocked_input_files.clone(),
        // The variables pointed at the folders it may open files in: the
        // run's own folder alone until `exec` names the thread's
        // ([`working_folders_for`]).
        working_folder_envs: manifest.runtime.working_folder_envs.clone(),
        ..IntegrationRunSpec::default()
    };
    pin_level(entry, pins, &mut run)?;
    Ok(run)
}

/// A level's own switches put on a planned run: its variables beside the
/// opt-outs, never one the profile, a secret or an override sets, and its
/// flags after the profile's own, ahead of every other word.
pub(super) fn pin_level(entry: &Entry, pins: TierPins, run: &mut IntegrationRunSpec) -> Result<(), String> {
    for (name, value) in pins.env {
        if !env_name_ok(&name) || env_reserved(&name) || run.profile_env.contains_key(&name) || run.secret_envs.contains(&name) || run.env_defaults.contains_key(&name) {
            return Err(format!("{}'s manifest sets {name} for a level, which no integration may", entry.name()));
        }
        run.env_defaults.insert(name, value);
    }
    run.prefix_args.extend(pins.args);
    Ok(())
}

/// Why a call is refused its `stdin` ([`IntegrationRunSpec::disallow_stdin`]):
/// at every level its manifest refuses it (`runtime.deny_stdin`), else held
/// to read-only. Never a byte of what it held.
fn read_only_stdin_refused(entry: &Entry) -> String {
    if entry.manifest.runtime.deny_stdin() {
        return format!("{} takes no `stdin` at any level: its manifest refuses piped input (`runtime.deny_stdin`), since it would read it as files or commands; run it without `stdin`", entry.name());
    }
    format!("{} takes no `stdin` at read-only: its manifest lets no read-only call pipe input (`runtime.allow_read_only_stdin`); run it without `stdin`, or at a higher level", entry.name())
}

/// A call's `stdin` held to its run: none, or the run allows it. Any
/// `Some`, an empty one included, is input the program would read. And what
/// Agent Browser's `batch` runs, in its words or piped to it, held to what its
/// manifest blocks of the call itself
/// ([`pill_proto::agent_browser::blocked_in_batch`]): here as on the node, so
/// one from before the node read it is never sent it.
pub(super) fn stdin_check(entry: &Entry, run: &IntegrationRunSpec, stdin: Option<&str>) -> Result<(), String> {
    if run.disallow_stdin && stdin.is_some() {
        return Err(read_only_stdin_refused(entry));
    }
    pill_proto::agent_browser::blocked_in_batch(run, stdin.map(str::as_bytes)).map_or(Ok(()), Err)
}

/// [`stdin_check`] for a call [`proxy_granted`] may have held down from its
/// grant (`given`) to `granted`: a refusal of that level says so
/// ([`proxy_clamp_said`]), and one of every level (`runtime.deny_stdin`) does
/// not, since the call is refused on the machine that keeps it too.
pub(super) fn stdin_check_held(entry: &Entry, run: &IntegrationRunSpec, stdin: Option<&str>, given: CapabilityTier, granted: CapabilityTier) -> Result<(), String> {
    stdin_check(entry, run, stdin).map_err(|why| if entry.manifest.runtime.deny_stdin() { why } else { proxy_clamp_said(entry, given, granted, why) })
}

/// A call's `input_files` held to its run before one of them is read: none,
/// or its integration takes them ([`IntegrationRunSpec::disallow_input_files`])
/// at the level it runs at, and none goes where no run, or none of this
/// integration's, is given a file ([`exec_input_allowed`]). Never beside a
/// member's yes (`gate`) or a secret lease (`leased`): both are given for a
/// call's words, and say nothing of what its files hold. Nor where the run
/// would start anywhere but the folder they are put in: one the call names
/// (`folder`), or one its manifest does (`runtime.run_folder`), so a run
/// given files never has a [`IntegrationRunSpec::run_folder`].
pub(super) fn input_files_check(entry: &Entry, run: &IntegrationRunSpec, inputs: &[InputEntry], folder: Option<&str>, gate: &preflight::Gate, leased: bool) -> Result<(), String> {
    if inputs.is_empty() {
        return Ok(());
    }
    if folder.is_some() {
        return Err("a call takes `folder` or `input_files`, never both: a run given files starts in the folder they are put in".into());
    }
    if let preflight::Gate::Held(need) = gate {
        return Err(format!("{} `{}` takes no `input_files`: a member's yes is for the call's words alone, never for what its files hold", need.integration, need.op));
    }
    if leased {
        return Err("a call with a `secret_lease` takes no `input_files`: the lease was approved for the call's words alone, never for what its files hold".into());
    }
    if !entry.manifest.runtime.allow_input_files() {
        // Said only where the run takes `stdin`, and `file:///dev/stdin` only
        // where the path check lets it by: never a way to a second refusal.
        // The manifest's `remote_browser` is read too: whether this call drives
        // a held browser is put on the run only after this check.
        let hint = if run.disallow_stdin {
            ""
        } else if run.block_coder_paths || run.remote_browser || entry.manifest.runtime.remote_browser {
            "; send the content as `stdin` (many CLIs take `-` for the file)"
        } else {
            "; send the content as `stdin` (many CLIs take `-`, or `file:///dev/stdin` on POSIX, for the file)"
        };
        return Err(format!("{} takes no `input_files`: its manifest does not allow them (`runtime.allow_input_files`){hint}", entry.name()));
    }
    // No manifest says either beside it ([`IntegrationManifest::check`]):
    // held here too.
    if entry.manifest.runtime.run_folder.is_some() {
        return Err(format!("{} takes no `input_files`: it starts in a folder its manifest names (`runtime.run_folder`), not the one they are put in", entry.name()));
    }
    if entry.manifest.runtime.remote_browser {
        return Err(format!("{} takes no `input_files`: it drives a browser held for other machines (`runtime.remote_browser`), which is given none", entry.name()));
    }
    if run.disallow_input_files {
        return Err(format!("{} takes no `input_files` at read-only: run it without them, or at a higher level", entry.name()));
    }
    inputs.iter().filter_map(|input| input.to.as_deref()).try_for_each(|to| exec_input_allowed(to, &run.blocked_input_files)).map_err(|why| format!("`input_files`: {why}"))
}

/// What a call from the machine that keeps an integration is told beside a
/// refusal only a run given files meets there.
pub(super) const INPUTS_CONFINED: &str = "A call given `input_files` is held as one from another machine is, on its own machine too: only a call given none is not";

/// Whether an interpreter's pinned words are Java's `-jar ./tool.jar`
/// (checked with the rest by [`pins_script`]): a file in the package, as a
/// `./script` is.
fn pins_jar(args: &[String]) -> bool {
    args.first().is_some_and(|first| first == "-jar") && args.len() >= 2
}

/// A run's words split as the node and the plugin runner split them: an
/// interpreter's pinned words (`./script`, `-m module`) go first among the
/// fixed ones, ahead of the profile's `prefix`, never read as a subcommand;
/// the rest of the manifest's words come after. Every check the hub makes
/// of the blocked subcommands and flags and the bound arguments reads them
/// so, or `node ./cli.js` never matches a subcommand's rule.
pub(super) fn pinned_split<'a>(program: &str, prefix: &[String], manifest: &'a [String]) -> (Vec<String>, &'a [String]) {
    let pinned = pinned_len(is_interpreter(program), manifest);
    (manifest[..pinned].iter().chain(prefix).cloned().collect(), &manifest[pinned..])
}

/// An agent's `run` with its sessions kept under a name of its thread's own
/// too (`profiles.session_scope_env`). A tool that starts or finds a session
/// by that name would otherwise put two threads of one profile in one: `bsk
/// session start` takes the name, and `bsk open` works in whatever holds it.
/// A thread that means another's session names it.
pub(super) fn scope_to_thread(entry: &Entry, run: &mut IntegrationRunSpec, thread: &ThreadId) {
    if let Some(scope) = entry.manifest.profile_spec().session_scope_env.and_then(|name| run.profile_env.get_mut(&name)) {
        scope.push('.');
        scope.push_str(thread.as_str());
    }
}

/// A planned run's profile's bound arguments filled into `argv`
/// ([`pill_proto::integrations_exec::bind_args`]), its pinned words read
/// as fixed ([`pinned_split`]): refused here when the profile has none yet,
/// and again on the node.
pub(crate) fn bound_args(run: &IntegrationRunSpec, argv: &[String]) -> Result<Vec<String>, String> {
    let (fixed, after) = pinned_split(&run.program, &run.prefix_args, &run.fixed_args);
    pill_proto::integrations_exec::bind_args(&run.arg_bindings, &fixed, after, argv)
}

/// The helper programs a call from elsewhere may run besides its own, from
/// the manifest's `runtime.exec_helpers`: each checked again
/// ([`exec_helper_check`]), once. One it refuses refuses the run (fail
/// closed): never sent for the node to find.
fn exec_helpers(entry: &Entry) -> Result<Vec<String>, String> {
    let mut helpers: Vec<String> = Vec::new();
    for helper in &entry.manifest.runtime.exec_helpers {
        exec_helper_check(helper).map_err(|why| format!("{}'s manifest names a helper program no run may: {why}", entry.name()))?;
        if !helpers.iter().any(|kept| kept.eq_ignore_ascii_case(helper)) {
            helpers.push(helper.clone());
        }
    }
    if helpers.len() > pill_proto::integrations_exec::EXEC_HELPERS_MOST {
        return Err(format!("{}'s manifest names more than {} helper programs", entry.name(), pill_proto::integrations_exec::EXEC_HELPERS_MOST));
    }
    Ok(helpers)
}

/// The hosts a call from elsewhere may reach, from the manifest's own
/// `permissions.network`: each as [`network_host_check`] says it, once, in
/// the manifest's order. One it refuses (an address, `localhost`, a whole
/// top-level domain) is left out: what is not named is never reached.
pub(super) fn manifest_hosts(manifest: &IntegrationManifest) -> Vec<String> {
    let mut hosts = Vec::new();
    for host in manifest.permissions.network.iter().filter_map(|host| network_host_check(host.trim()).ok()) {
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

/// The address ranges a call from elsewhere may reach, from the manifest's
/// own `permissions.network_cidrs`: an audited built-in's alone, each as
/// [`network_cidr_check`] says it, once, in the manifest's order, at most
/// [`NETWORK_CIDRS_MOST`]. Any other is left out, as [`manifest_hosts`]
/// leaves one out: what is not named is never reached.
pub(super) fn manifest_cidrs(manifest: &IntegrationManifest) -> Vec<String> {
    let mut cidrs: Vec<String> = Vec::new();
    if !manifest.built_in || manifest.tier == IntegrationTier::Custom {
        return cidrs;
    }
    for cidr in &manifest.permissions.network_cidrs {
        if network_cidr_check(cidr).is_ok_and(|checked| checked == *cidr) && !cidrs.contains(cidr) {
            cidrs.push(cidr.clone());
        }
    }
    cidrs.truncate(NETWORK_CIDRS_MOST);
    cidrs
}

/// Whether a call of the tool `manifest` describes never reaches the
/// network, whatever profile it runs as, and ends with its run: all a
/// Windows machine without its administrator setup holds of a call from
/// elsewhere ([`crate::files::Files::lets_tool_in`]). A program run once per
/// call that names no host ([`manifest_hosts`]) and no address range
/// ([`manifest_cidrs`]), whose profiles add none ([`profiles_add_no_host`]),
/// that talks to no local socket (`permissions.unix_sockets`: what answers
/// there has a network of its own, and Windows' sandbox names none), and is
/// not a browser's: that one talks to its extension on the machine's
/// own loopback, which no sandboxed run reaches.
pub(crate) fn runs_offline(manifest: &IntegrationManifest) -> bool {
    manifest.runtime.mode == RuntimeMode::Cli && reaches_no_network(manifest)
}

/// Whether nothing `manifest` runs could reach the network, whatever profile
/// it runs as ([`runs_offline`] says each reason).
pub(super) fn reaches_no_network(manifest: &IntegrationManifest) -> bool {
    manifest_hosts(manifest).is_empty()
        && manifest_cidrs(manifest).is_empty()
        && profiles_add_no_host(manifest)
        && manifest.permissions.unix_sockets.is_empty()
        && manifest.auth.ways().iter().all(|way| way.extension_pair.is_none())
}

/// Whether no profile of `manifest`, whichever way in it takes, adds a host
/// to those its manifest names: no field names one ([`profile_hosts`]) and
/// no way in is an IAM Identity Center sign-in ([`plan_aws_sso`]). These two
/// are all that add to a planned run's `allowed_hosts`: one that comes to is
/// said here too.
pub(super) fn profiles_add_no_host(manifest: &IntegrationManifest) -> bool {
    manifest.auth.ways().iter().all(|way| way.aws_sso.is_none() && !way.fields.iter().any(names_a_host))
}

/// Whether a profile's value for `field` names a host its runs may reach.
pub(super) fn names_a_host(field: &AuthField) -> bool {
    matches!(field.field_type, FieldType::Url | FieldType::Host)
}

/// The host a profile's `url` or `host` field names, when it is a public
/// name a call from elsewhere may reach ([`network_host_check`]): an
/// `https://` or `http://` address's host, or a host field's name, its
/// port, path and query left out. Never an address, a user, a wildcard,
/// this machine or its own network (`localhost`, `*.local`, `*.internal`):
/// none.
pub(super) fn field_host(value: &str) -> Option<String> {
    let value = value.trim();
    let rest = match value.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") => rest,
        Some(_) => return None,
        None => value,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') || authority.starts_with('[') {
        return None;
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        Some(_) => return None,
        None => authority,
    };
    // A profile's value names one host, never a wildcard over many.
    network_host_check(host).ok().filter(|host| !host.contains('*'))
}

/// The public hosts a profile's own `url` and `host` fields name, under
/// the way in it signs in with (its own values, else the way's defaults):
/// a self-hosted GitLab's server, a Nextcloud one.
fn profile_hosts(manifest: &IntegrationManifest, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Vec<String> {
    let (Ok(way), Ok(values)) = (manifest.way(provider), manifest.profile_values(provider, fields)) else { return Vec::new() };
    way.fields.iter().filter(|field| names_a_host(field)).filter_map(|field| values.get(&field.name)).filter_map(|value| field_host(value)).collect()
}

/// Where a forge profile's program sends its kept Git token
/// ([`pill_proto::integrations_exec::GIT_TOKEN_SECRETS`]): the server its way
/// in's own field names. None where its way in keeps no such token.
fn forge_token_use(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>) -> Option<pill_proto::integrations_exec::ForgeTokenUse> {
    let way = entry.manifest.way(provider).ok().filter(|_| keeps_git_token(entry, provider))?;
    let empty = BTreeMap::new();
    let values = entry.manifest.profile_values(provider, row.map_or(&empty, |row| &row.fields)).ok()?;
    let host = way.fields.iter().filter(|field| names_a_host(field)).find_map(|field| values.get(&field.name)).map(|value| pill_proto::integrations::forge_host_of(value))?;
    Some(pill_proto::integrations_exec::ForgeTokenUse { host, checked: row.map(|row| git_token_checked(entry, row)) })
}

/// What a run that carries a forge's Git token is held to where nothing says
/// which server it asks (its profile chose no way in): to none, so its machine
/// gives it no token kept there. None for a run that carries no such token.
fn forge_token_unnamed(entry: &Entry, run: &IntegrationRunSpec) -> Option<pill_proto::integrations_exec::ForgeTokenUse> {
    let names = pill_proto::integrations_exec::git_token_secrets(&entry.id);
    run.secret_envs.iter().any(|var| names.contains(&var.as_str())).then(|| pill_proto::integrations_exec::ForgeTokenUse { host: String::new(), checked: Some(false) })
}

/// Whether that way in keeps a forge's Git token on its machine.
fn keeps_git_token(entry: &Entry, provider: Option<&str>) -> bool {
    let names = pill_proto::integrations_exec::git_token_secrets(&entry.id);
    !names.is_empty() && entry.manifest.way(provider).is_ok_and(|way| way.secrets.iter().any(|secret| names.contains(&secret.env.as_str())))
}

/// Whether a forge profile's last check passed, with the Git token its machine
/// keeps: one kept from before machines noted what server each is for is this
/// profile's own then, and no other's left under its slug. A profile only just
/// moved is not checked yet, and one signed in by its CLI proves nothing of it.
/// Nor does a pass its last test did not make: the Git screen's check of the
/// account says it is good (`health_last_ok_at`) and tests no kept token.
pub(super) fn git_token_checked(entry: &Entry, row: &IntegrationProfileRow) -> bool {
    let passed = row.last_tested_at.is_some() && row.last_tested_at == row.health_last_ok_at;
    row.auth_state == pill_proto::ProfileAuthState::Ok && passed && keeps_git_token(entry, entry.provider_of(Some(row)))
}

/// [`git_token_checked`], for a clone or a push at `host`: only where that is
/// the server the check asked. Its repositories may be on another
/// ([`IntegrationProfileRow::forge_site`]), which no check reached.
pub(crate) fn git_token_checked_at(entry: &Entry, row: &IntegrationProfileRow, host: &str) -> bool {
    let host = pill_proto::integrations::forge_host_of(host);
    !host.is_empty() && forge_token_use(entry, Some(row), entry.provider_of(Some(row))).is_some_and(|used| used.checked == Some(true) && used.host == host)
}

/// The servers a forge profile's Git token is saved for: where its
/// repositories are ([`IntegrationProfileRow::forge_site`]), and where its
/// program asks. None for any other integration's.
pub(super) fn forge_token_hosts(entry: &Entry, row: Option<&IntegrationProfileRow>) -> Vec<String> {
    let Some(row) = row.filter(|_| !pill_proto::integrations_exec::git_token_secrets(&entry.id).is_empty()) else { return Vec::new() };
    let mut hosts: Vec<String> = row.forge_site().map(|site| site.host).into_iter().chain(forge_token_use(entry, Some(row), entry.provider_of(Some(row))).map(|used| used.host)).collect();
    hosts.dedup();
    hosts
}

/// `run` with what its profile adds, from the manifest and the profile's
/// own non-secret values (`provider`, `fields`; none for a profile kept
/// from before them): each field's variable (`auth.fields[].env`, checked
/// against the way in: one line, no control character, a select's option,
/// a port, a public `https://` address, its pattern), the profile's
/// `extra_dir_envs` folders, its rendered `seed_files` (and the variables
/// that point at them) and the secrets kept as a file. Never a secret's value: those stay on the hosting machine.
pub fn plan_profile(entry: &Entry, row: Option<&IntegrationProfileRow>, run: IntegrationRunSpec) -> Result<IntegrationRunSpec, String> {
    plan_profile_with_provider(entry, row, entry.provider_of(row), run)
}

/// [`plan_profile`] under the way in `provider` names: a kept profile's own
/// (its caller holds a named one to it), or, with no profile kept yet (the
/// owner's sign-in, sign-out or check before one is), the one the owner
/// picked. Every run of the integration's profile folder gets what its
/// manifest says of it, a profile kept or not: its `extra_dir_envs`
/// folders, `file_envs` files (Stripe Link's `LINK_AUTH_FILE`), seed files,
/// file secrets and bound arguments.
pub fn plan_profile_with_provider(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>, mut run: IntegrationRunSpec) -> Result<IntegrationRunSpec, String> {
    let manifest = &entry.manifest;
    let empty = BTreeMap::new();
    let fields = row.map_or(&empty, |row| &row.fields);
    let name = entry.name();
    pill_proto::profile_field_check(fields).map_err(|why| format!("{name}'s profile: {why}"))?;
    // A program that signs in to nothing and asks for nothing leaves out
    // what a profile still keeps from when it did (WordPress's site and
    // user): it changes nothing of whom the run acts as. Anywhere else a
    // value the way in does not declare is refused below.
    let asks_nothing = manifest.way(provider).is_ok_and(|way| way.flow == pill_plugin::integration::AuthFlow::None && way.fields.is_empty() && way.secrets.is_empty());
    let declared = if asks_nothing { manifest.declared_profile_fields(provider, fields) } else { BTreeMap::new() };
    let fields = if asks_nothing { &declared } else { fields };
    // A profile from before its way in was kept, of a manifest with more
    // than one, names none: it has no values to give.
    let unchosen = provider.is_none() && manifest.auth.providers.len() > 1;
    if unchosen && !fields.is_empty() {
        return Err(format!("{name}'s profile gives values and names no way in (`provider`)"));
    }
    if !unchosen && !manifest.auth.ways().is_empty() {
        for (var, value) in manifest.profile_field_envs(provider, fields).map_err(|why| format!("{name}'s profile: {why}"))? {
            if !env_name_ok(&var) || env_reserved(&var) || run.secret_envs.contains(&var) {
                return Err(format!("{name}'s manifest names {var} for a field, which no integration may set"));
            }
            if run.profile_env.contains_key(&var) {
                return Err(format!("{name}'s manifest names {var} for a field and for the profile"));
            }
            // Never over a level's pin or an override (`env_defaults`): the
            // node sets a field's value after them, so it would win.
            if run.env_defaults.contains_key(&var) {
                return Err(format!("{name}'s manifest names {var} for a field and for a level or an override"));
            }
            run.profile_env.insert(var, value);
        }
        // The site or server the profile names is reached too, when it is
        // a public name (never an address or this machine's network).
        for host in profile_hosts(manifest, provider, fields) {
            if !run.allowed_hosts.contains(&host) {
                run.allowed_hosts.push(host);
            }
        }
        run.egress_ports = manifest.egress_ports(provider, fields);
        // A forge's Git token another way in kept (GitLab's, now signed in by
        // the browser) is not this one's: never given to its program, which
        // would send it to this one's server ahead of its own sign-in.
        if !keeps_git_token(entry, provider) {
            let names = pill_proto::integrations_exec::git_token_secrets(&entry.id);
            run.secret_envs.retain(|var| !names.contains(&var.as_str()));
        }
        plan_aws_sso(entry, provider, fields, &mut run)?;
        local_signin::plan_sealed_fields(entry, provider, &mut run);
    }
    run.forge_token = forge_token_use(entry, row, provider).or_else(|| forge_token_unnamed(entry, &run));
    let spec = manifest.profile_spec();
    // `HOME` of the profile's own on macOS too (`profiles.isolate_home`).
    run.isolate_home = spec.isolate_home;
    for (var, sub) in &spec.extra_dir_envs {
        if !env_name_ok(var) || env_reserved(var) || run.profile_env.contains_key(var) || run.secret_envs.contains(var) || run.env_defaults.contains_key(var) {
            return Err(format!("{name}'s manifest points {var} at a folder, which no integration may set"));
        }
        profile_subdir_check(sub)?;
        run.profile_dirs.insert(var.clone(), sub.clone());
    }
    // Files of the profile's own (`profiles.file_envs`): only their folders
    // are made, on the node.
    for (var, file) in &spec.file_envs {
        if !env_name_ok(var) || env_reserved(var) || run.profile_env.contains_key(var) || run.profile_dirs.contains_key(var) || run.secret_envs.contains(var) || run.env_defaults.contains_key(var) {
            return Err(format!("{name}'s manifest points {var} at a file, which no integration may set"));
        }
        profile_file_check(file).map_err(|why| format!("{name}'s manifest: {why}"))?;
        run.profile_files.insert(var.clone(), file.clone());
    }
    // Variables that point at a file the profile is seeded with
    // (`profiles.seed_files[].env`), of the files its own way in gets: none
    // for a profile that has not chosen one of several.
    for (var, path) in manifest.seed_file_envs(if unchosen { None } else { provider }) {
        if !env_name_ok(&var) || env_reserved(&var) || run.profile_env.contains_key(&var) || run.profile_dirs.contains_key(&var) || run.profile_files.contains_key(&var) || run.secret_envs.contains(&var) || run.env_defaults.contains_key(&var) {
            return Err(format!("{name}'s manifest points {var} at a seed file, which no integration may set"));
        }
        profile_subdir_check(&path)?;
        run.profile_env.insert(var, format!("{PROFILE_DIR}/{path}"));
    }
    run.seed_files = manifest.render_seed_files(if unchosen { None } else { provider }, if unchosen { &empty } else { fields }, &run.profile).map_err(|why| format!("{name}'s manifest: {why}"))?;
    run.file_secret_envs = manifest.file_secret_envs().into_iter().filter(|var| run.secret_envs.contains(var)).collect();
    // Those written to a file in the profile's own home: its sign-in alone.
    run.home_secret_files = manifest.home_secret_files().into_iter().filter(|(var, _)| run.secret_envs.contains(var)).collect();
    pill_proto::integrations_exec::home_secret_files_check(&run).map_err(|why| format!("{name}'s manifest: {why}"))?;
    // The secrets its way in requires: the node refuses a run, check or
    // stream without them rather than run as nobody (or as the host's own
    // `~/.netrc`).
    run.required_secret_envs = required_secret_envs_for(manifest, provider, &run.secret_envs);
    plan_telegram_auth(entry, provider, &mut run)?;
    // A config file the hosting machine writes for this run alone
    // (`profiles.secret_config_file`): each secret by its variable, each
    // field by the profile's own value. Checked here as the node checks it
    // again, so a manifest it would refuse fails when the run is planned.
    run.secret_config_file = manifest.render_secret_config_file(if unchosen { None } else { provider }, if unchosen { &empty } else { fields }).map_err(|why| format!("{name}'s manifest: {why}"))?;
    // Or one of the manifest's own fixed text
    // (`profiles.pinned_config_file`), the same for every profile.
    run.pinned_config_file = manifest.pinned_config_file();
    run.config_file_check().map_err(|why| format!("{name}'s manifest: {why}"))?;
    // Arguments the profile's own values fill (`profiles.arg_bindings`),
    // each a plain id; one it keeps no value for goes as none, so an
    // agent's call that would be bound is refused, never run unbound.
    for binding in &spec.arg_bindings {
        let value = fields.get(&binding.field).map(|value| value.trim()).unwrap_or_default();
        if !value.is_empty() {
            arg_id_check(&binding.field, value).map_err(|why| format!("{name}'s profile: {why}"))?;
        }
        run.arg_bindings.push(ArgBinding { subcommand: binding.subcommand.clone(), flag: binding.flag.clone(), value: value.to_owned(), unless_flag: binding.unless_flag.clone() });
    }
    Ok(run)
}

/// An AWS IAM Identity Center way in (`auth.aws_sso`): its parameters,
/// from the profile's own values, for the hosting machine, which signs in
/// itself and mints the role's short-lived credentials into
/// [`AWS_SSO_CREDENTIAL_ENVS`] before each run (kept there with the
/// profile's secrets, never sent). A profile missing one is refused: it
/// would only fail on its machine. Its OIDC and portal hosts are named for
/// a call from elsewhere too, though the machine itself reaches them.
fn plan_aws_sso(entry: &Entry, provider: Option<&str>, fields: &BTreeMap<String, String>, run: &mut IntegrationRunSpec) -> Result<(), String> {
    let manifest = &entry.manifest;
    let Ok(way) = manifest.way(provider) else { return Ok(()) };
    let Some(sso) = way.aws_sso else { return Ok(()) };
    let name = entry.name();
    let values = manifest.profile_values(provider, fields).map_err(|why| format!("{name}'s profile: {why}"))?;
    let given = |key: &str| -> Result<String, String> {
        values.get(key).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty()).ok_or_else(|| format!("{name}'s profile gives no {key}: an IAM Identity Center profile names its access portal, its region, the account and the role"))
    };
    let planned = AwsSsoRun { start_url: given("sso_start_url")?, sso_region: given("sso_region")?, account_id: given("sso_account_id")?, role_name: given("sso_role_name")?, registration_scopes: sso.scopes() };
    aws_sso_run_check(&planned).map_err(|why| format!("{name}'s profile: {why}"))?;
    for var in AWS_SSO_CREDENTIAL_ENVS {
        if run.profile_env.contains_key(var) || run.env_defaults.contains_key(var) || run.profile_dirs.contains_key(var) || run.profile_files.contains_key(var) {
            return Err(format!("{name}'s manifest sets {var}, which an IAM Identity Center profile's minted credentials go in"));
        }
        if !run.secret_envs.iter().any(|kept| kept == var) {
            run.secret_envs.push(var.to_owned());
        }
    }
    // A profile that names no default region uses its Identity Center
    // one: its check, and any call naming no `--region`, go there.
    if !run.profile_env.contains_key("AWS_REGION") && !run.env_defaults.contains_key("AWS_REGION") {
        run.profile_env.insert("AWS_REGION".into(), planned.sso_region.clone());
    }
    for host in [format!("oidc.{}.amazonaws.com", planned.sso_region), format!("portal.sso.{}.amazonaws.com", planned.sso_region)] {
        if let Ok(host) = network_host_check(&host) {
            if !run.allowed_hosts.contains(&host) {
                run.allowed_hosts.push(host);
            }
        }
    }
    run.aws_sso = Some(planned);
    Ok(())
}

/// A Telegram way in (`auth.telegram_auth`), for the hosting machine, which
/// signs in itself and seals the session with the profile's secrets there,
/// never sent. It runs on that machine's own Telegram app, which the machine
/// lends each run: the plan names neither its API ID nor its hash. Any run
/// but a sign-in needs the session. Nothing for any other way, so a profile
/// from before (`auth.legacy_provider`, a pasted session string) runs as it
/// did.
fn plan_telegram_auth(entry: &Entry, provider: Option<&str>, run: &mut IntegrationRunSpec) -> Result<(), String> {
    let Ok(way) = entry.manifest.way(provider) else { return Ok(()) };
    let Some(telegram) = way.telegram_auth else { return Ok(()) };
    let name = entry.name();
    for var in [TELEGRAM_API_ID_ENV, TELEGRAM_API_HASH_ENV, TELEGRAM_SESSION_STRING_ENV] {
        if run.profile_env.contains_key(var) || run.env_defaults.contains_key(var) || run.profile_dirs.contains_key(var) || run.profile_files.contains_key(var) {
            return Err(format!("{name}'s manifest sets {var}, which a Telegram sign-in's machine gives"));
        }
    }
    // The session alone: every way's secrets were gathered above, a pasted
    // session's API hash among them, and none of those is this way's.
    run.secret_envs = vec![TELEGRAM_SESSION_STRING_ENV.to_owned()];
    run.required_secret_envs = vec![TELEGRAM_SESSION_STRING_ENV.to_owned()];
    run.telegram_auth = Some(TelegramAuthRun { mode: telegram.modes.first().copied().unwrap_or_default() });
    Ok(())
}

/// Where a [`SiteProbe`] goes: under the address a profile's value gives
/// (its own `server` or `caldav_url`, or a way's preset one), at a path;
/// or a service's own fixed address.
pub(super) enum SiteAt {
    Value { key: &'static str, path: &'static str },
    Fixed(&'static str),
}

/// A way in proved by its site, not its program ([`site_probe`]): the
/// service's own read of who the secret signs in as. The site's check
/// takes the place of `auth.test_args` where a way gives both (Resend's
/// `whoami` never leaves the machine; Figma's, Zotero's and vdirsyncer's
/// prove only the install). A hosted MCP server's API key is checked by the
/// hub, beside its `auth.test_mcp_tool` ([`crate::remote_mcp_key::site_check`]):
/// its secret goes in a header, by `GET`.
pub(super) struct SiteProbe {
    /// The catalog id.
    pub(super) id: &'static str,
    /// The way in it proves: none for an integration of one way.
    pub(super) provider: Option<&'static str>,
    pub(super) at: SiteAt,
    /// The profile value holding Basic auth's user: none where the secret
    /// goes in [`SiteProbe::header`].
    user: Option<&'static str>,
    /// The way's secret sent.
    pub(super) secret: &'static str,
    /// The header the secret goes in, and whether as `Bearer <secret>`.
    header: Option<(&'static str, bool)>,
    method: HttpProbeMethod,
    /// Refusals that prove the secret all the same: status, and the words
    /// the body holds.
    also_ok: &'static [(u16, &'static str)],
    /// Whether a 2xx here is a billed call: it never proves the secret, and
    /// a background check that met one asks no more
    /// ([`crate::remote_mcp_key::BILLED`]). Only for a hosted server's key,
    /// which the hub checks: a machine's check takes any 2xx.
    billed_2xx: bool,
}

impl SiteProbe {
    const fn keyed(id: &'static str, url: &'static str, secret: &'static str, header: &'static str, bearer: bool) -> Self {
        Self { id, provider: None, at: SiteAt::Fixed(url), user: None, secret, header: Some((header, bearer)), method: HttpProbeMethod::Get, also_ok: &[], billed_2xx: false }
    }

    /// A CalDAV server's own check: `PROPFIND` of its root, Basic auth.
    const fn dav(provider: &'static str, key: &'static str, path: &'static str, user: &'static str) -> Self {
        Self { id: "vdirsyncer", provider: Some(provider), at: SiteAt::Value { key, path }, user: Some(user), secret: "password", header: None, method: HttpProbeMethod::Propfind, also_ok: &[], billed_2xx: false }
    }
}

pub(super) const SITE_CHECKS: &[SiteProbe] = &[
    // Every read refuses a sending access key with 401 `restricted_api_key`,
    // which only a real key gets: a key that is none, or was revoked, gets
    // another refusal.
    SiteProbe { also_ok: &[(401, "restricted_api_key")], ..SiteProbe::keyed("resend", "https://api.resend.com/domains", "api_key", "Authorization", true) },
    // `/v1/me` needs `current_user:read`, which Pill's setup steps never
    // ask for: a live token without it gets 403 `Invalid scope(s)`, a dead
    // one 401 or 403 `Invalid token`.
    SiteProbe { also_ok: &[(403, "scope")], ..SiteProbe::keyed("figma", "https://api.figma.com/v1/me", "api_key", "X-Figma-Token", false) },
    SiteProbe { also_ok: &[(403, "scope")], ..SiteProbe::keyed("figma-code-connect", "https://api.figma.com/v1/me", "access_token", "X-Figma-Token", false) },
    SiteProbe::keyed("zotero", "https://api.zotero.org/keys/current", "api_key", "Zotero-API-Key", false),
    // A hosted server's key, checked by the hub itself
    // ([`crate::remote_mcp_key`]): its tools that read no key are free, and
    // the one that does is billed. This read names no address, so a live key
    // gets 400 `resource/bad-request`, or 403 `auth/api-key-access-denied`
    // where it is kept to other endpoints; a dead one gets 401. None of them
    // is billed. Never a read that could answer 2xx: RentCast bills those.
    SiteProbe { also_ok: &[(400, "bad-request"), (403, "api-key-access-denied")], billed_2xx: true, ..SiteProbe::keyed("rentcast", "https://api.rentcast.io/v1/avm/value", "api_key", "X-Api-Key", false) },
    SiteProbe::dav("icloud", "caldav_url", "/", "email"),
    // Fastmail's root answers 404; its calendars answer 401 or 207.
    SiteProbe::dav("fastmail", "caldav_url", "/dav/calendars", "email"),
    SiteProbe::dav("nextcloud", "server", "/remote.php/dav/", "username"),
    SiteProbe::dav("custom", "caldav_url", "/", "username"),
];

/// `entry`'s row of [`SITE_CHECKS`] under the way in `provider` names. Only
/// ever a built-in's own: a plugin of the owner's, or one run from a
/// folder, may go by any id no built-in has, and its secret is never sent
/// where Pill's table says another's goes.
pub(super) fn site_row(entry: &Entry, provider: Option<&str>) -> Option<&'static SiteProbe> {
    if !entry.manifest.built_in || entry.package_dir.is_some() {
        return None;
    }
    SITE_CHECKS.iter().find(|probe| probe.id == entry.id && probe.provider == provider)
}

/// Whether a 2xx from the site's own check of `row`'s sign-in is a billed
/// call, never a pass ([`SiteProbe::billed_2xx`]).
pub(crate) fn site_bills_2xx(entry: &Entry, row: &IntegrationProfileRow) -> bool {
    site_row(entry, entry.provider_of(Some(row))).is_some_and(|probe| probe.billed_2xx)
}

/// The site's own check of a profile's sign-in ([`SITE_CHECKS`]), where its
/// way in has one: the address its profile gives (or the service's own),
/// held to a public `https://` one ([`http_probe_check`]), the profile's
/// user or the header its secret goes in, and the variable its secret is
/// kept under on the hosting machine.
pub fn site_probe(entry: &Entry, row: Option<&IntegrationProfileRow>) -> Result<Option<HttpProbe>, String> {
    site_probe_for(entry, row, entry.provider_of(row))
}

/// [`site_probe`] under the way in `provider` names: a profile's own, or,
/// for a check named by its way in alone, the one the owner picked. A way
/// in proved by a profile's site checks that site: with no profile named,
/// it is refused, never passed for want of a test. A service's own fixed
/// address is one its manifest names in `permissions.network`, or refused:
/// a secret never goes to a host the integration does not say it reaches.
fn site_probe_for(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>) -> Result<Option<HttpProbe>, String> {
    let Some(probe) = site_row(entry, provider) else { return Ok(None) };
    let name = entry.name();
    let way = entry.manifest.way(provider)?;
    let empty = BTreeMap::new();
    let fields = row.map_or(&empty, |row| &row.fields);
    let values = entry.manifest.profile_values(provider, fields).map_err(|why| format!("{name}'s profile: {why}"))?;
    let value = |key: &str| values.get(key).map(|value| value.trim()).filter(|value| !value.is_empty()).map(str::to_owned).ok_or_else(|| format!("{name}'s profile gives no {key}"));
    let url = match probe.at {
        SiteAt::Fixed(url) => {
            let (host, _) = http_probe_url_check(url)?;
            if !host_matches_allowlist(&host, &manifest_hosts(&entry.manifest)) {
                return Err(format!("{name}'s sign-in is checked at {host}, which its manifest does not name in permissions.network"));
            }
            url.to_owned()
        }
        SiteAt::Value { key, path } => {
            if row.is_none() {
                return Err(format!("{name}'s {} way in is checked against a profile's site: name the profile to check", provider.unwrap_or("only")));
            }
            let site = value(key)?;
            let site = site.trim_end_matches('/');
            // An address without its scheme is an https one; one with
            // another scheme is refused as it is written.
            let site = if site.contains("://") { site.to_owned() } else { format!("https://{site}") };
            format!("{site}{path}")
        }
    };
    let user = match probe.user {
        Some(key) => value(key)?,
        None => String::new(),
    };
    let password_env = way.secrets.iter().find(|s| s.name == probe.secret).map(|s| s.env.clone()).ok_or_else(|| format!("{name}'s manifest keeps no {}", probe.secret))?;
    let http = HttpProbe {
        url,
        user,
        password_env,
        header: probe.header.map(|(name, bearer)| HttpProbeHeader { name: name.to_owned(), bearer }),
        method: probe.method,
        also_ok: probe.also_ok.iter().map(|(status, words)| HttpProbeAlsoOk { status: *status, body_contains: (*words).to_owned() }).collect(),
        ok_body_contains: None,
    };
    http_probe_check(&http)?;
    Ok(Some(http))
}

/// The host's check of one profile's sign-in, as one op: the manifest's
/// `auth.test_args` (or its provider's), and after them, whatever they did,
/// its `auth.test_cleanup_args` (Baku's `session.shutdown`), both the
/// host's own steps (held to neither of the agents' blocked lists); or the
/// site's own check where the way in proves itself there ([`site_probe`]);
/// or, for a `stdio_mcp` server with no `test_args`, the server's own
/// ([`mcp_probe`]).
pub fn plan_probe(entry: &Entry, row: Option<&IntegrationProfileRow>, timeout_ms: u64) -> Result<IntegrationOp, String> {
    plan_probe_with_provider(entry, row, entry.provider_of(row), timeout_ms)
}

/// [`plan_probe`] under the way in `provider` names (a profile's own, or
/// the one the owner picked for a check with no profile). An integration
/// with ways in of its own (`auth.providers`), or a way in named, is
/// checked under that way or refused: a way in missing or unknown is never
/// passed for want of a test. One with no ways in of its own checks under
/// its only one, if any.
pub fn plan_probe_with_provider(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>, timeout_ms: u64) -> Result<IntegrationOp, String> {
    let slug = row.map_or(DEFAULT_PROFILE, |row| row.slug.as_str());
    let mut run = plan_profile_with_provider(entry, row, provider, plan_setup(entry, slug)?)?;
    // A paired browser's profile is checked by its own browser's pairing
    // ([`pair_checked`]): the helper's test says only that some browser
    // answers it, whichever, and fails where none is open.
    if row.is_some() {
        if let Some(pair) = pair_spec_of(entry, run.clone()).filter(|pair| !pair.browsers_args.is_empty()) {
            return Ok(IntegrationOp::ExtensionPairPoll { pair });
        }
    }
    let way = if !entry.manifest.auth.providers.is_empty() || provider.is_some() {
        Some(entry.manifest.way(provider).map_err(|why| format!("{}: {why}", entry.name()))?)
    } else {
        entry.manifest.way(provider).ok()
    };
    let test_args = way.map(|way| way.test_args.to_vec()).unwrap_or_default();
    let cleanup_args = way.map(|way| way.test_cleanup_args.to_vec()).unwrap_or_default();
    check_argv(&test_args)?;
    check_argv(&cleanup_args)?;
    let http = site_probe_for(entry, row, provider)?;
    let mcp = mcp_probe(entry, provider)?;
    // What the test's JSON must say (`auth.test_json_match`), only of a
    // test that prints it or a stdio MCP server's test tool that answers it
    // (InBody's `{"status": "success"}`, since its tools return their own
    // errors as ordinary answers): a way in that names one is never checked
    // on its exit code or its tool's `isError` alone. Never of a site's
    // check or a bare handshake, which have no JSON of the test's own.
    let expect_json = way.map(|way| way.test_json_match.clone()).unwrap_or_default();
    if !expect_json.is_empty() {
        let mcp_tool = mcp.as_ref().is_some_and(|mcp| mcp.tool.is_some());
        if http.is_some() || (mcp.is_some() && !mcp_tool) || (test_args.is_empty() && !mcp_tool) {
            return Err(format!("{}'s manifest checks a test's JSON and names no test that prints it", entry.name()));
        }
        expect_json_check(&expect_json).map_err(|why| format!("{}'s manifest: {why}", entry.name()))?;
    }
    // The site's check takes the test's place: nothing of the program's
    // runs (the node checks only that it is installed).
    let (test_args, cleanup_args) = if http.is_some() { (Vec::new(), Vec::new()) } else { (test_args, cleanup_args) };
    run.argv = test_args;
    Ok(IntegrationOp::Probe { run, timeout_ms: timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS), cleanup_args, http, mcp, expect_json })
}

/// A `stdio_mcp` server's own check of a sign-in, where its way in gives no
/// `test_args` (a CLI test of its program, as EdgarTools' `--test`, runs as
/// any program's): the server started, its `initialize` and `tools/list`
/// answered, and its `auth.test_mcp_tool` called where the way in names
/// one (Perplexity's `perplexity_search`, since its program ignores every
/// argument and reads its key only on a call). Without one, the handshake
/// alone. None for any other runtime. A way in that cannot be worked out
/// (several, and the profile names none) is refused, never checked by a
/// handshake that would pass whatever the key.
pub fn mcp_probe(entry: &Entry, provider: Option<&str>) -> Result<Option<McpProbe>, String> {
    if entry.manifest.runtime.mode != RuntimeMode::StdioMcp {
        return Ok(None);
    }
    let way = entry.manifest.way(provider).map_err(|why| format!("{}: {why}", entry.name()))?;
    if !way.test_args.is_empty() {
        return Ok(None);
    }
    let tool = way.test_mcp_tool.map(|tool| tool.probe());
    if let Some(tool) = &tool {
        mcp_probe_tool_check(tool).map_err(|why| format!("{}'s manifest: {why}", entry.name()))?;
    }
    Ok(Some(McpProbe { tool }))
}

/// What the pairing checklist ([`plan_probe`]'s, for a paired browser) says
/// of `row`'s own browser, as a check's answer; any other answer as it is.
/// Its words are what [`health::classify_reason`] reads: a pairing gone, or
/// never made, is a sign-in that ended; a browser closed, or a helper that
/// does not answer, passes by itself. In a `background` check a closed
/// browser says nothing: it is its owner's to close, never an incident.
pub fn pair_checked(row: Option<&IntegrationProfileRow>, answered: IntegrationResult, background: bool) -> IntegrationResult {
    let (Some(row), IntegrationResult::PairStatus(status)) = (row, &answered) else { return answered };
    let said = |found: bool, reason: String| IntegrationResult::Probed { found, ok: false, reason: Some(reason) };
    if !status.helper_installed {
        return said(false, status.reason.clone().unwrap_or_else(|| "its helper is not installed on that machine".into()));
    }
    let name = &row.name;
    let Some(id) = row.fields.get("browser_id").filter(|id| !id.is_empty()) else { return said(true, format!("{name} is not paired yet: pair it")) };
    let listed = status.browsers.iter().find(|b| b.browser_id.as_ref() == Some(id));
    if listed.is_some_and(|b| b.paired && b.online != Some(false)) {
        return IntegrationResult::Probed { found: true, ok: true, reason: None };
    }
    if !status.daemon_running {
        return said(true, status.reason.clone().unwrap_or_else(|| "the helper's local service is not running".into()));
    }
    if status.paired_ids.as_ref().is_some_and(|ids| !ids.contains(id)) {
        return said(true, format!("{name} is no longer paired: pair it again"));
    }
    let closed = format!("{name} did not answer: it is closed, or its extension is off");
    if background { IntegrationResult::Refused { reason: closed } } else { said(true, closed) }
}

/// A check's answer that an app on the machine is closed
/// ([`pill_proto::integrations_exec::local_app_closed`]), by the app's own
/// name, which its machine does not know; any other answer as it is.
pub fn app_named(entry: &Entry, answered: IntegrationResult) -> IntegrationResult {
    match answered {
        IntegrationResult::Probed { found, ok: false, reason: Some(reason) } => IntegrationResult::Probed { found, ok: false, reason: Some(pill_proto::integrations_exec::local_app_named(reason, entry.name())) },
        other => other,
    }
}

/// The host's check of a profile's sign-in ([`plan_probe`]), for the owner
/// alone, on the machine that keeps it. `planned`: what it was planned for.
pub async fn probe(way: &WayIn, actor: &Actor, node: &NodeId, planned: &Planned, op: IntegrationOp) -> Result<IntegrationResult, String> {
    if !matches!(op, IntegrationOp::Probe { .. } | IntegrationOp::ExtensionPairPoll { .. }) {
        return Err("only a probe is a profile's check".into());
    }
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())? {
        return Err("an integration's setup is the owner's alone".into());
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    // The test and its cleanup, each bounded on the node.
    let wait = match &op {
        IntegrationOp::Probe { timeout_ms, .. } => Duration::from_millis(timeout_ms.saturating_mul(2)),
        _ => Duration::from_millis(EXEC_TIMEOUT_DEFAULT_MS),
    };
    files.integration_planned(node, planned, op, wait + ANSWER_GRACE).await
}

/// What the hosting node runs for one of the manifest's own setup steps
/// (an extension's pairing, revoking and live test, a profile's check):
/// [`plan_run`] with no caller words, so neither blocked list is asked of
/// it here; the node holds the step to neither either (`#11426` note 2).
/// A `stdio_mcp` server's program is planned too, for its own check.
pub fn plan_setup(entry: &Entry, profile: &str) -> Result<IntegrationRunSpec, String> {
    plan_program(entry, profile, &[], true, None)
}

/// Whether the node points `name` into the profile itself.
fn isolated(name: &str) -> bool {
    ISOLATED_ENV.iter().any(|(var, _)| *var == name) || ISOLATED_HOME.0 == name
}

/// A way in as the manifest writes it: `auth`, or the named provider's.
fn raw_way(entry: &Entry, provider: Option<&str>) -> Option<Value> {
    let auth = entry.raw.get("auth")?;
    match provider {
        Some(id) => auth.get("providers")?.as_array()?.iter().find(|p| p.get("id").and_then(Value::as_str) == Some(id)).cloned(),
        None => Some(auth),
    }
}

/// The words of one of the manifest's own setup commands
/// ([`OwnerStep::key`]: `auth.login_args`, `test_args`, `logout_args`),
/// under `auth` or the named provider's way in: none when it declares none.
pub fn owner_step_args(entry: &Entry, provider: Option<&str>, step: OwnerStep) -> Option<Vec<String>> {
    let words: Vec<String> = raw_way(entry, provider)?.get(step.key())?.as_array()?.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect();
    (!words.is_empty()).then_some(words)
}

/// Whether one of the manifest's own setup commands runs at a terminal on
/// its machine ([`IntegrationRunSpec::terminal`]): a `browser_session`
/// way's sign-in, which opens a window on the owner's own screen and may
/// open it only at a terminal (uber-cli's `uber login`), and a
/// `device_code` way's that says so (`login_terminal`: `heroku login`).
/// Its test and its sign-out never do.
pub(super) fn owner_step_at_terminal(entry: &Entry, provider: Option<&str>, step: OwnerStep) -> bool {
    step == OwnerStep::Login && raw_way(entry, provider).is_some_and(|way| way.get("flow").and_then(Value::as_str) == Some("browser_session") || way.get("login_terminal") == Some(&Value::Bool(true)))
}

/// The OAuth device sign-in the hosting machine runs itself for `step`
/// ([`pill_plugin::integration::AuthWay::oauth_device`]): for the sign-in
/// and the sign-out alone, checked here as the machine checks it again. Its
/// test, and every agent's run, only reads the token kept.
fn oauth_device_of(entry: &Entry, provider: Option<&str>, step: OwnerStep) -> Result<Option<OauthDeviceRun>, String> {
    let Ok(way) = entry.manifest.way(provider) else { return Ok(None) };
    let Some(planned) = way.oauth_device_run().filter(|_| matches!(step, OwnerStep::Login | OwnerStep::Logout)) else { return Ok(None) };
    oauth_device_run_check(&planned, &manifest_hosts(&entry.manifest)).map_err(|why| format!("{}'s manifest: {why}", entry.name()))?;
    Ok(Some(planned))
}

/// The way in an owner's sign-in runs under: a kept profile's own
/// ([`Entry::provider_of`]), else the one `named`. None where neither is one
/// the manifest has: its plan then says so.
pub(super) fn signing_way<'a>(entry: &'a Entry, row: Option<&IntegrationProfileRow>, named: Option<&str>) -> Option<pill_plugin::integration::AuthWay<'a>> {
    let provider = if row.is_some() { entry.provider_of(row) } else { named };
    entry.manifest.way(provider).ok()
}

/// What a thread is told of a sign-in its owner finishes with a code: the
/// code is a one-time secret, never one for a thread's transcript.
pub(super) const PASTED_CODE_IS_THE_OWNERS: &str = "this one signs in with a code its page shows the owner: ask them to sign in from Settings, Integrations";

/// What a screen from before pasted codes is told as it asks for such a
/// sign-in in one step.
pub(super) const PASTED_CODE_NEEDS_A_NEWER_SCREEN: &str = "Update Pill on this device, then try again.";

/// The bare words of one of the manifest's own setup commands for the
/// owner ([`owner_step_args`]): [`plan_setup`] with them as the vector,
/// nothing of the profile's added. Never sent as it is: always through
/// [`plan_owner_step`] or [`plan_owner_step_for`], which add the profile.
/// An OAuth device sign-in or sign-out ([`oauth_device_of`]) has no words:
/// its machine runs no program for it.
fn owner_step_words(entry: &Entry, profile: &str, provider: Option<&str>, step: OwnerStep) -> Result<IntegrationRunSpec, String> {
    if let Some(oauth) = oauth_device_of(entry, provider, step)? {
        return Ok(IntegrationRunSpec { oauth_device: Some(oauth), ..plan_setup(entry, profile)? });
    }
    // A Telegram sign-in or sign-out is the machine's own: no words of any
    // program's, so none to declare.
    let own = step != OwnerStep::Probe && entry.manifest.way(provider).is_ok_and(|way| way.telegram_auth.is_some());
    let words = owner_step_args(entry, provider, step).or_else(|| own.then(Vec::new)).ok_or_else(|| format!("{} declares no `{}`", entry.name(), step.key()))?;
    check_argv(&words)?;
    let mut run = plan_setup(entry, profile)?.with_argv(words);
    run.terminal = owner_step_at_terminal(entry, provider, step);
    if run.terminal {
        run.terminal_enter_on = raw_way(entry, provider).and_then(|way| way.get("login_terminal_enter_on").and_then(Value::as_str).map(str::to_owned));
    }
    Ok(run)
}

/// What the hosting node runs for one of the manifest's own setup commands
/// for the owner, with no profile kept yet (a sign-in or sign-out under the
/// way in `provider` names, on `profile`'s folder): the manifest's words
/// ([`owner_step_args`]) and what its profile folder gets
/// ([`plan_profile_with_provider`]: its folders, files such as Stripe
/// Link's `LINK_AUTH_FILE`, seed files, file secrets and bound arguments),
/// so the step reads and writes where the profile's runs will. Held to
/// neither blocked list, here or on the node (`#11426` note 2): a manifest
/// may block `login` for agents and still sign its owner in (`#11809`).
pub fn plan_owner_step(entry: &Entry, profile: &str, provider: Option<&str>, step: OwnerStep) -> Result<IntegrationRunSpec, String> {
    plan_profile_with_provider(entry, None, provider, owner_step_words(entry, profile, provider, step)?)
}

/// The secrets the profile's way in requires (`auth.secrets` with
/// `required: true`), of those the run carries (`secret_envs`), sorted: the
/// node refuses a run, probe or check missing one rather than spawning the
/// program unauthenticated. A way chosen (or the only one) gives its own; a
/// profile naming none of several gives those every way requires, so an
/// unchosen legacy profile is never refused for another way's secret; a way
/// it names that the manifest does not know gives those any way requires
/// (fail closed). A vault's session is never one, nor is an optional
/// secret; an OAuth token is where Pill itself signs the way in (the hub,
/// or the hosting machine with a device code).
pub(super) fn required_secret_envs_for(manifest: &IntegrationManifest, provider: Option<&str>, secret_envs: &[String]) -> Vec<String> {
    type Names = std::collections::BTreeSet<String>;
    // A way the hub signs in itself (`oauth_pkce`, [`pill_plugin::integration::AuthWay::hub_pkce`])
    // requires what it hands over alone (its access token or credentials
    // file, and what its return must hand over beside it): its client secret
    // never reaches the machine under a variable of its own.
    let required = |way: &pill_plugin::integration::AuthWay<'_>| -> Names {
        if way.hub_pkce() {
            return way.oauth.into_iter().flat_map(|oauth| oauth.required_envs()).collect();
        }
        // One the machine signs in with a device code
        // ([`pill_plugin::integration::AuthWay::oauth_device`]) requires the
        // token it keeps there.
        if way.oauth_device() {
            return way.oauth.and_then(|oauth| oauth.token_env.clone()).into_iter().collect();
        }
        way.secrets.iter().filter(|s| s.required).map(|s| s.env.clone()).collect()
    };
    let names: Names = if manifest.auth.providers.is_empty() {
        manifest.way(None).ok().map(|way| required(&way)).unwrap_or_default()
    } else if provider.is_some() {
        match manifest.way(provider) {
            Ok(way) => required(&way),
            Err(_) => manifest.auth.ways().iter().flat_map(required).collect(),
        }
    } else if let Some(legacy) = manifest.auth.legacy_provider.as_deref() {
        // A profile from before its ways in signs in the one way it did
        // then (`auth.legacy_provider`): that way's secrets, as before.
        manifest.way(Some(legacy)).ok().map(|way| required(&way)).unwrap_or_default()
    } else {
        // A profile naming no way predates Pill's own sign-ins (each names
        // its way): only the other ways count.
        let mut ways = manifest.auth.ways().into_iter().filter(|way| !way.hub_pkce() && !way.oauth_device()).map(|way| required(&way));
        match ways.next() {
            None => Names::new(),
            Some(first) => ways.fold(first, |acc, way| acc.intersection(&way).cloned().collect()),
        }
    };
    names.into_iter().filter(|var| secret_envs.contains(var)).collect()
}

/// [`plan_owner_step`] for a kept profile, with what it adds to a run
/// ([`plan_profile`]: its values' variables, folders, seed files and file
/// secrets), under the way in it names.
pub fn plan_owner_step_for(entry: &Entry, row: Option<&IntegrationProfileRow>, step: OwnerStep) -> Result<IntegrationRunSpec, String> {
    let slug = row.map_or(DEFAULT_PROFILE, |row| row.slug.as_str());
    plan_profile(entry, row, owner_step_words(entry, slug, entry.provider_of(row), step)?)
}

/// One of the manifest's own setup commands, for the owner alone, on the
/// machine that keeps the profile.
/// `code`: what goes in its one placeholder there, for a sign-in's second
/// step alone ([`OwnerStep::LoginComplete`]). `planned`: what it was
/// planned for.
#[allow(clippy::too_many_arguments)] // A step as it is run, and whose.
pub async fn owner_step(way: &WayIn, actor: &Actor, node: &NodeId, planned: &Planned, run: IntegrationRunSpec, step: OwnerStep, code: Option<SecretString>) -> Result<IntegrationResult, String> {
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())? {
        return Err("an integration's setup is the owner's alone".into());
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let op = IntegrationOp::OwnerStep { run, step, timeout_ms: EXEC_TIMEOUT_DEFAULT_MS, code };
    files.integration_planned(node, planned, op, Duration::from_millis(EXEC_TIMEOUT_DEFAULT_MS) + ANSWER_GRACE).await
}

/// The machine a thread's use of an integration runs on: the profile's (or
/// the connection's), else, for one no machine keeps, the thread's own. A
/// thread anywhere else reaches it only when the integration may be
/// reached through the hub (`proxy_allowed`: for a CLI,
/// [`Entry::proxy_allowed_for`] its connection; for a `stdio_mcp` server,
/// [`mcp_proxy_allowed`], as [`reach_allowed`] says both): a machine's own
/// tool stays that machine's threads' alone. A `remote_mcp` server is
/// never hosted, so never asked for here.
pub fn hosting_node(entry: &Entry, proxy_allowed: bool, access: &EffectiveIntegrationAccess, caller: Option<&EffectiveRuntime>) -> Result<NodeId, String> {
    let own = match caller {
        Some(EffectiveRuntime::Node { node }) => Some(node),
        _ => None,
    };
    let host = match (&access.node_id, own) {
        (Some(host), _) => host.clone(),
        (None, Some(own)) => own.clone(),
        (None, None) => return Err(format!("no machine keeps {}: the owner picks one in Settings, Integrations", entry.name())),
    };
    if own != Some(&host) && !proxy_allowed {
        return Err(format!("{} runs only on the machine that keeps it (its owner turned off Other machines and sandboxes): a thread on that machine may use it", entry.name()));
    }
    Ok(host)
}
