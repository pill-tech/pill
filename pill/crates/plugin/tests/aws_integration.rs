//! AWS (`dev.pill.aws`): the CLI's shared files are the profile's own
//! (`itm_01M9WWM33KTA16SVVZEGMHQER2`, Review 1 N2 of `waves/active #15436`).
//!
//! `AWS_ACCESS_KEY_ID` is an `auth.fields` entry, checked only when given, so
//! a profile may keep `AWS_SECRET_ACCESS_KEY` with no key ID. botocore's
//! environment provider then finds nothing and falls back to
//! `~/.aws/credentials` and `~/.aws/config`, which on macOS (where `HOME` is
//! the member's, `rules` §3) are the node user's own. The manifest points
//! `AWS_SHARED_CREDENTIALS_FILE` and `AWS_CONFIG_FILE` at folders of the
//! profile's own, made empty and `0700` before every run; botocore's
//! `raw_config_parse` refuses any path that is not a file (`ConfigNotFound`),
//! so neither file is ever read from `HOME`. `BOTO_CONFIG` is pinned the same
//! way, closing `BotoProvider`'s `/etc/boto.cfg` and `~/.boto`. The live proof
//! with aws-cli 2.43.7 (and its boat.dev job ids) is in the integration's
//! AUDIT.md, under Profiles.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::IntegrationManifest;
use pill_plugin::runner::{resolve_profile_env, ProfileId};
use serde_json::Value;

/// Each a folder of the profile's own. `BOTO_CONFIG` closes botocore's
/// `BotoProvider` (`/etc/boto.cfg`, then `~/.boto`); `AWS_CREDENTIAL_FILE` is
/// left unset on purpose: `OriginalEC2Provider` reads it only when set, and a
/// folder there would make `parse_key_val_file` fail every run.
const PINS: &[(&str, &str)] = &[("AWS_CONFIG_FILE", "aws/config"), ("AWS_SHARED_CREDENTIALS_FILE", "aws/credentials"), ("BOTO_CONFIG", "aws/boto")];

fn manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/aws/pill-plugin.json")
}

fn load() -> (IntegrationManifest, Value) {
    let text = std::fs::read_to_string(manifest_path()).expect("the manifest ships");
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("aws: {err}"));
    (manifest, serde_json::from_str(&text).unwrap())
}

#[test]
fn the_shared_credentials_and_config_files_are_pinned_into_the_profile() {
    let (manifest, v) = load();
    let expected: serde_json::Map<String, Value> = PINS.iter().map(|(name, sub)| ((*name).to_owned(), Value::from(*sub))).collect();
    assert_eq!(v["profiles"]["extra_dir_envs"], Value::Object(expected));
    let spec = manifest.profile_spec();
    for (name, sub) in PINS {
        assert_eq!(spec.extra_dir_envs.get(*name).map(String::as_str), Some(*sub));
        // Pill's alone: never an override, a secret or a field of the manifest.
        assert!(v["runtime"]["env_overrides"].get(*name).is_none(), "{name}");
        assert!(!manifest.secret_envs().contains(*name), "{name}");
        assert!(!manifest.field_envs().contains(*name), "{name}");
        assert!(manifest.reserved_envs().contains(*name), "{name} is the profile's, so no override may name it");
    }
    // The key ID is still a field, checked only when given: the reason for
    // the pins.
    let access_key = v["auth"]["providers"].as_array().unwrap().iter().find(|way| way["id"] == "access_key").expect("the access key way");
    assert_eq!(access_key["fields"][0]["env"], "AWS_ACCESS_KEY_ID");
    // `AWS_CREDENTIAL_FILE` is never pinned: unset, `OriginalEC2Provider`
    // reads nothing; a folder there would fail every run.
    assert!(v["profiles"]["extra_dir_envs"].get("AWS_CREDENTIAL_FILE").is_none());
    assert!(v["runtime"]["env_overrides"].get("AWS_CREDENTIAL_FILE").is_none());
    // And --profile stays refused on every run.
    assert!(manifest.runtime.blocked_flags.iter().any(|rule| rule.subcommand.is_none() && rule.flag == "--profile"));

    // Worked out for two profiles: each its own folder, never under `HOME`.
    let root = Path::new("/srv/pill/profiles");
    let resolve = |name: &str| resolve_profile_env(&manifest, root, &ProfileId::parse(name).unwrap(), &BTreeMap::new()).unwrap();
    let (work, personal) = (resolve("work"), resolve("personal"));
    for (resolved, profile) in [(&work, "work"), (&personal, "personal")] {
        for (name, sub) in PINS {
            let path = PathBuf::from(&resolved.env[*name]);
            assert_eq!(path, root.join("dev.pill.aws").join(profile).join(sub));
            assert!(path.starts_with(&resolved.profile_dir));
            assert!(!path.components().any(|part| part.as_os_str() == ".aws"), "{path:?}");
            // Made as a folder before the run: botocore reads it as no file.
            assert!(resolved.dirs.contains(&path), "{name}: {:?}", resolved.dirs);
        }
        assert!(!resolved.env.contains_key("HOME"), "HOME is never the manifest's to move");
        assert!(!resolved.env.contains_key("AWS_CREDENTIAL_FILE"));
    }
    assert_ne!(work.env["AWS_SHARED_CREDENTIALS_FILE"], personal.env["AWS_SHARED_CREDENTIALS_FILE"]);
}

/// A real run through the runner, with a fake `HOME` holding the node user's
/// `~/.aws/credentials`, `~/.aws/config` and `~/.boto`, and a profile keeping
/// only `AWS_SECRET_ACCESS_KEY`. The canary resolves the three files as
/// botocore does (the variable, else `$HOME/...`; read only when it is a file) and
/// tries to write the credentials file as `aws configure` would. A control
/// run of the same manifest without the pins reads the planted files, so the
/// test can tell the two apart.
///
/// The only test in this binary that sets `HOME` or runs a program.
#[cfg(unix)]
#[tokio::test]
async fn a_run_without_a_key_id_never_reads_the_home_aws_files() {
    use pill_plugin::runner::{exec_integration, ExecRequest};
    use std::os::unix::fs::PermissionsExt;

    let scratch = std::env::temp_dir().join(format!("pill-aws-pin-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let (home, bin, profiles) = (scratch.join("home"), scratch.join("bin"), scratch.join("profiles"));
    for dir in [&home.join(".aws"), &bin, &profiles] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(home.join(".aws/credentials"), "[default]\naws_access_key_id = AKIAHOSTCANARY000001\naws_secret_access_key = host-canary-secret-never-read\n").unwrap();
    std::fs::write(home.join(".aws/config"), "[default]\nregion = host-canary-region\ncredential_process = /host/canary/process\n").unwrap();
    std::fs::write(home.join(".boto"), "[Credentials]\naws_access_key_id = AKIABOTOCANARY000001\naws_secret_access_key = boto-canary-secret-never-read\n").unwrap();
    std::env::set_var("HOME", &home);

    let canary = bin.join("aws");
    std::fs::write(
        &canary,
        concat!(
            "#!/bin/sh\n",
            "creds=\"${AWS_SHARED_CREDENTIALS_FILE:-$HOME/.aws/credentials}\"\n",
            "config=\"${AWS_CONFIG_FILE:-$HOME/.aws/config}\"\n",
            "boto=\"${BOTO_CONFIG:-$HOME/.boto}\"\n",
            "printf 'creds_path=%s\\nconfig_path=%s\\nboto_path=%s\\nkey_id=%s\\nhas_secret=%s\\nlegacy=%s\\n' \"$creds\" \"$config\" \"$boto\" \"${AWS_ACCESS_KEY_ID-unset}\" \"${AWS_SECRET_ACCESS_KEY:+yes}\" \"${AWS_CREDENTIAL_FILE-unset}\"\n",
            "if [ -f \"$creds\" ]; then echo creds_file=yes; cat \"$creds\"; else echo creds_file=no; fi\n",
            "if [ -f \"$config\" ]; then echo config_file=yes; cat \"$config\"; else echo config_file=no; fi\n",
            "if [ -f \"$boto\" ]; then echo boto_file=yes; cat \"$boto\"; else echo boto_file=no; fi\n",
            "if [ -d \"$creds\" ] && [ -d \"$config\" ] && [ -d \"$boto\" ]; then echo all_folders=yes; fi\n",
            "if printf '[default]\\n' >> \"$creds\" 2>/dev/null; then echo write=ok; else echo write=refused; fi\n",
        ),
    )
    .unwrap();
    std::fs::set_permissions(&canary, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (manifest, _) = load();
    let profile = ProfileId::parse("default").unwrap();
    let secrets: BTreeMap<String, String> = [("AWS_SECRET_ACCESS_KEY".to_owned(), "profile-secret-only-abcdef".to_owned())].into();
    let argv = vec!["sts".to_owned(), "get-caller-identity".to_owned()];
    let pinned = ExecRequest { manifest: &manifest, program: &canary, profiles_root: &profiles, profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 10_000, max_output_bytes: 16 * 1024, cwd: None, package_dir: None };
    let said = exec_integration(pinned).await.expect("the pinned run starts").stdout_text();
    let lines: BTreeMap<&str, &str> = said.lines().filter_map(|line| line.split_once('=')).collect();
    let profile_dir = profiles.join("dev.pill.aws").join("default");
    assert_eq!(lines["creds_path"], profile_dir.join("aws/credentials").to_str().unwrap(), "{said}");
    assert_eq!(lines["config_path"], profile_dir.join("aws/config").to_str().unwrap(), "{said}");
    assert_eq!(lines["boto_path"], profile_dir.join("aws/boto").to_str().unwrap(), "{said}");
    assert_eq!((lines["key_id"], lines["has_secret"], lines["legacy"]), ("unset", "yes", "unset"), "the profile keeps a secret and no key ID: {said}");
    assert_eq!((lines["creds_file"], lines["config_file"], lines["boto_file"], lines["all_folders"]), ("no", "no", "no", "yes"), "{said}");
    assert_eq!(lines["write"], "refused", "nothing can write a credentials file there: {said}");
    assert!(!said.contains("CANARY") && !said.contains("canary"), "the node user's ~/.aws was read: {said}");
    for sub in ["aws/credentials", "aws/config", "aws/boto"] {
        let made = std::fs::metadata(profile_dir.join(sub)).unwrap();
        assert!(made.is_dir(), "{sub}");
        assert_eq!(made.permissions().mode() & 0o777, 0o700, "{sub}");
    }
    // The planted files are untouched.
    assert!(std::fs::read_to_string(home.join(".aws/credentials")).unwrap().ends_with("never-read\n"));

    // Control: the same manifest without the pins falls back to `HOME`.
    let mut unpinned = manifest.clone();
    unpinned.profiles.as_mut().expect("aws names its profiles").extra_dir_envs.clear();
    let control_root = scratch.join("control");
    std::fs::create_dir_all(&control_root).unwrap();
    let control = ExecRequest { manifest: &unpinned, program: &canary, profiles_root: &control_root, profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 10_000, max_output_bytes: 16 * 1024, cwd: None, package_dir: None };
    let control = exec_integration(control).await.expect("the control run starts").stdout_text();
    assert!(control.contains("creds_file=yes") && control.contains("AKIAHOSTCANARY000001"), "the control must reach the planted files: {control}");
    assert!(control.contains("boto_file=yes") && control.contains("AKIABOTOCANARY000001"), "the control must reach the planted ~/.boto: {control}");

    let _ = std::fs::remove_dir_all(&scratch);
}

/// AWS IAM Identity Center (`itm_01M9ZZE2QN5EVTEHCRPE7KBVWX`): two ways in,
/// the access key a profile from before them keeps signing in with
/// (`auth.legacy_provider`), and an `sso` way the hosting machine signs in
/// with itself (`auth.aws_sso`), held to its shape.
#[test]
fn identity_center_is_a_second_way_in_and_old_profiles_keep_their_key() {
    let (manifest, _) = load();
    manifest.check(None, true).unwrap_or_else(|wrong| panic!("{wrong:?}"));
    let legacy = manifest.way(None).expect("a profile from before the ways in");
    assert_eq!(legacy.provider, Some("access_key"));
    assert_eq!(manifest.profile_field_envs(None, &[("access_key_id".to_owned(), "AKIAEXAMPLE".to_owned())].into()).unwrap()["AWS_ACCESS_KEY_ID"], "AKIAEXAMPLE");
    let sso = manifest.way(Some("sso")).unwrap();
    assert_eq!(sso.flow, pill_plugin::integration::AuthFlow::DeviceCode);
    assert_eq!(sso.aws_sso.unwrap().scopes(), vec!["sso:account:access".to_owned()]);
    assert!(sso.secrets.is_empty());
    for name in pill_plugin::integration::AWS_SSO_FIELDS {
        assert!(sso.fields.iter().any(|field| field.name == name && field.required), "{name}");
    }
    let good: BTreeMap<String, String> = [("sso_start_url", "https://d-1234567890.awsapps.com/start"), ("sso_region", "us-east-1"), ("sso_account_id", "123456789012"), ("sso_role_name", "ReadOnlyAccess")].into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
    manifest.check_profile_fields(Some("sso"), &good).unwrap();
    for (key, bad) in [("sso_start_url", "http://d-1.awsapps.com/start"), ("sso_region", "useast1"), ("sso_account_id", "12345"), ("sso_role_name", "has space")] {
        let mut wrong = good.clone();
        wrong.insert(key.into(), bad.into());
        assert!(manifest.check_profile_fields(Some("sso"), &wrong).is_err(), "{key}={bad}");
    }
    // Agents never run the CLI's own SSO steps, nor mint a role's
    // credentials or an OIDC token of their own.
    for words in [&["sso", "login"][..], &["sso", "logout"], &["sso", "get-role-credentials"], &["sso-oidc"]] {
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        assert!(manifest.runtime.blocked_subcommands.iter().any(|prefix| prefix == &words), "{words:?}");
    }
    // Identity Center is offered first, with no key to copy; its check runs
    // in the profile's own region (`AWS_REGION`), never a fixed one.
    assert_eq!(manifest.auth.providers.first().map(|way| way.id.as_str()), Some("sso"));
    assert!(!sso.test_args.iter().any(|arg| arg == "--region"), "{:?}", sso.test_args);
}

/// What the check refuses of an `aws_sso` way and a `legacy_provider`.
#[test]
fn an_identity_center_way_out_of_shape_is_refused() {
    let (_, v) = load();
    let refused = |edit: &dyn Fn(&mut Value), says: &str| {
        let mut m = v.clone();
        edit(&mut m);
        let manifest = IntegrationManifest::from_json(&m.to_string()).unwrap();
        let wrong = manifest.check(None, true).expect_err(says);
        assert!(wrong.iter().any(|w| w.contains(says)), "{says}: {wrong:?}");
    };
    refused(&|m| m["auth"]["providers"][0]["flow"] = "api_key_guided".into(), "only for flow device_code");
    refused(&|m| m["auth"]["providers"][0]["fields"].as_array_mut().unwrap().retain(|f| f["name"] != "sso_account_id"), "needs the field sso_account_id");
    refused(&|m| m["auth"]["providers"][0]["login_args"] = serde_json::json!(["sso", "login", "--no-browser"]), "login_args are");
    refused(&|m| m["auth"]["providers"][0]["logout_args"] = serde_json::json!(["logout"]), "logout_args are");
    refused(&|m| m["auth"]["providers"][0]["secrets"] = serde_json::json!([{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token" }]), "takes no secrets");
    refused(&|m| m["auth"]["providers"][0]["aws_sso"]["registration_scopes"] = serde_json::json!(["Bad Scope"]), "registration scope");
    refused(&|m| m["auth"]["legacy_provider"] = "nope".into(), "auth.legacy_provider \"nope\" is not one of auth.providers");
}

/// `G3`: a poll mints its role's credentials as any call does, so an
/// integration that signs in to IAM Identity Center may have one, of a command
/// Read-only may run; a stream would outlive them.
#[test]
fn an_identity_center_way_takes_a_poll_of_a_read_only_command_alone() {
    let (_, v) = load();
    let with = |kind: &str, args: Value| {
        let mut m = v.clone();
        let mut trigger = serde_json::json!({ "kind": kind, "id": "alarms.state_changed", "name": "Alarm changed", "command_args": args, "items_path": "MetricAlarms", "dedupe_key": "AlarmArn", "diff_fields": ["StateValue"], "poll_interval_secs": 60 });
        if kind == "stream" {
            trigger = serde_json::json!({ "kind": kind, "id": "logs.tail", "name": "Log line", "command_args": args, "dedupe_key": "id" });
        }
        m["triggers"] = serde_json::json!([trigger]);
        m["triggers_policy"] = "enabled".into();
        IntegrationManifest::from_json(&m.to_string()).unwrap().check(None, true)
    };
    let describe = serde_json::json!(["cloudwatch", "describe-alarms", "--output", "json"]);
    assert_eq!(with("poll", describe.clone()), Ok(()));
    let says = |checked: Result<(), Vec<String>>, words: &str| assert!(checked.as_ref().is_err_and(|wrong| wrong.iter().any(|w| w.contains(words))), "{words}: {checked:?}");
    says(with("poll", serde_json::json!(["cloudwatch", "delete-alarms", "--alarm-names", "x"])), "not among runtime.tier_subcommands.read_only");
    says(with("stream", describe), "minted for one run at a time");
}

/// Agents are told which flags read a piped `file:///dev/stdin`: the
/// operation's own, never `--cli-input-json` or `--cli-input-yaml`, whose
/// value AWS CLI 2.43.7 loads twice, finding the pipe empty the second time
/// (`AUDIT.md`, "A remote machine's script, and a request piped in").
#[test]
fn agents_are_told_to_pipe_through_the_operations_own_flag() {
    let (manifest, _) = load();
    let told: Vec<&String> = manifest.agent_hints.safety_notes.iter().filter(|note| note.contains("file:///dev/stdin")).collect();
    let [note] = told[..] else { panic!("one note says it: {told:?}") };
    assert!(note.starts_with("Give --cli-input-json and --cli-input-yaml their text inline"), "{note}");
    for call in ["aws ecs run-task --overrides file:///dev/stdin", "aws ssm send-command --parameters file:///dev/stdin", "aws cloudformation validate-template --template-body file:///dev/stdin"] {
        assert!(note.contains(call), "{call}: {note}");
    }
    assert!(!manifest.agent_hints.quick_examples.iter().any(|example| example.contains("--cli-input")), "no example teaches the flags that fail");
}
