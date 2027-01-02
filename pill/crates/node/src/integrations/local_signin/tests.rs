//! Every source's reader over a made home, what is refused to be read, and
//! an adoption end to end against a stand-in program: kept only once the
//! check passes, and the profile untouched where it does not.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunSpec, LocalSigninDetail, LocalSigninFault, LocalSigninSource, OwnerStep, PROFILE_DIR};
use serde_json::json;

use super::super::local_import::note_wipe;
use super::super::{read_secrets, Clipboard, Runner};
use super::*;

const KEY: &str = "AKIAEXAMPLE000000001";
const SECRET: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
const TOKEN: &str = "gho_exampletoken0123456789abcdef";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-signin-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn put(home: &Path, rel: &str, text: &str) -> PathBuf {
    let file = home.join(rel);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    file
}

/// Nobody else in a group, and no access list anywhere.
const ALONE: Alone = Alone { own_group: |_| true, no_lists: |_| true };

fn places(home: &Path, macos: bool) -> Places {
    std::fs::create_dir_all(home.join("node")).unwrap();
    Places { home: home.to_path_buf(), config: None, data: None, gcloud: None, macos, applications: home.join("every-account/Applications"), scratch: Some(home.join("node").join(SECRETS).join(ADOPTING)), alone: ALONE }
}

fn fault(places: &Places, source: LocalSigninSource) -> LocalSigninFault {
    read(places, source).map(|_| ()).expect_err("nothing taken")
}

fn secrets_of(found: &Found) -> BTreeMap<&str, &str> {
    found.secrets.iter().map(|(name, value)| (*name, value.as_str())).collect()
}

fn file_of<'a>(found: &'a Found, path: &str) -> &'a str {
    std::str::from_utf8(&found.files.iter().find(|(at, _)| *at == path).expect(path).1).unwrap()
}

#[test]
fn aws_takes_the_default_profiles_key_alone() {
    let home = scratch("aws");
    let at = places(&home, false);
    assert_eq!(fault(&at, LocalSigninSource::AwsLocalConfig), LocalSigninFault::NotFound);
    put(&home, ".aws/credentials", &format!("[work]\naws_access_key_id = AKIAWORK000000000001\naws_secret_access_key = other-secret-value-0001\n[default]\naws_access_key_id = {KEY}\naws_secret_access_key={SECRET}\n"));
    put(&home, ".aws/config", "[default]\nregion = eu-west-1\ns3 =\n    role_arn = nothing\n[profile work]\nrole_arn = arn:aws:iam::1:role/x\n");
    let found = read(&at, LocalSigninSource::AwsLocalConfig).unwrap();
    assert_eq!(secrets_of(&found), [("AWS_ACCESS_KEY_ID", KEY), ("AWS_SECRET_ACCESS_KEY", SECRET)].into());
    assert!(found.files.is_empty() && !found.temporary);
    assert!(!format!("{found:?}").contains(SECRET), "never printed");
    // A short-lived key, with its token and without.
    put(&home, ".aws/credentials", &format!("[default]\naws_access_key_id = ASIAEXAMPLE000000001\naws_secret_access_key = {SECRET}\naws_session_token = session-token-value-0001\n"));
    let found = read(&at, LocalSigninSource::AwsLocalConfig).unwrap();
    assert!(found.temporary && secrets_of(&found)["AWS_SESSION_TOKEN"] == "session-token-value-0001");
    put(&home, ".aws/credentials", &format!("[default]\naws_access_key_id = ASIAEXAMPLE000000001\naws_secret_access_key = {SECRET}\n"));
    assert_eq!(fault(&at, LocalSigninSource::AwsLocalConfig), LocalSigninFault::NotFound);
}

/// A key that is only the way to something narrower, or none at all.
#[test]
fn aws_never_takes_a_profile_that_signs_in_another_way() {
    for (other, section) in [("role_arn = arn:aws:iam::1:role/reader", "default"), ("credential_process = /usr/bin/true", "default"), ("sso_session = corp", "profile default"), ("source_profile = base", "default"), ("web_identity_token_file = /x", "default")] {
        let home = scratch("aws-other");
        put(&home, ".aws/credentials", &format!("[default]\naws_access_key_id = {KEY}\naws_secret_access_key = {SECRET}\n"));
        put(&home, ".aws/config", &format!("[{section}]\n{other}\n"));
        assert_eq!(fault(&places(&home, false), LocalSigninSource::AwsLocalConfig), LocalSigninFault::NotFound, "{other}");
    }
    // An ID in one file and a secret in the other are no one key.
    let home = scratch("aws-split");
    put(&home, ".aws/credentials", &format!("[default]\naws_access_key_id = {KEY}\n"));
    put(&home, ".aws/config", &format!("[default]\naws_secret_access_key = {SECRET}\n"));
    assert_eq!(fault(&places(&home, false), LocalSigninSource::AwsLocalConfig), LocalSigninFault::NotFound);
}

/// Read as the AWS CLI's own parser reads it (Python's `configparser`), or
/// not at all: what narrows a key is never missed for how it is written, and
/// no other profile's key is ever taken for the default one's.
#[test]
fn aws_reads_its_files_as_the_aws_cli_does() {
    let key = format!("aws_access_key_id = {KEY}\naws_secret_access_key = {SECRET}\n");
    let read_with = |credentials: &str, config: &str| {
        let home = scratch("aws-ini");
        put(&home, ".aws/credentials", credentials);
        put(&home, ".aws/config", config);
        read(&places(&home, false), LocalSigninSource::AwsLocalConfig)
    };
    let own = format!("[default]\n{key}");
    let taken = |credentials: &str, config: &str| secrets_of(&read_with(credentials, config).unwrap()) == [("AWS_ACCESS_KEY_ID", KEY), ("AWS_SECRET_ACCESS_KEY", SECRET)].into();
    for (what, config) in [
        ("indented", "[default]\n    role_arn = arn:aws:iam::1:role/reader\n"),
        ("indented, after another", "[default]\n    region = eu-west-1\n    role_arn = arn:aws:iam::1:role/reader\n"),
        ("a tab in", "[default]\n\trole_arn = arn:aws:iam::1:role/reader\n"),
        ("a colon", "[default]\nrole_arn: arn:aws:iam::1:role/reader\n"),
        ("a comment after the name", "[default] # mine\nrole_arn = arn:aws:iam::1:role/reader\n"),
        ("capitals", "[default]\nRole_ARN = arn:aws:iam::1:role/reader\n"),
        ("quoted", "[profile \"default\"]\nsso_role_name = reader\n"),
        ("less indented than the last", "[default]\n  region = eu-west-1\ncredential_process = /usr/bin/true\n"),
        ("in the section every other shares", "[DEFAULT]\nrole_arn = arn:aws:iam::1:role/reader\nsource_profile = base\n[default]\nregion = eu-west-1\n"),
        ("a program there", "[DEFAULT]\ncredential_process = /usr/bin/true\n"),
        ("there after it", "[default]\nregion = eu-west-1\n[DEFAULT]\nrole_arn: arn:aws:iam::1:role/reader\n"),
        ("anything there", "[DEFAULT]\nregion = eu-west-1\n"),
        ("Windows line ends", "[default]\r\n  role_arn = arn:aws:iam::1:role/reader\r\n"),
    ] {
        assert_eq!(read_with(&own, config).map(|_| ()).unwrap_err(), LocalSigninFault::NotFound, "{what}");
    }
    // Another profile's, whatever follows its name.
    let prod = "[prod] # production\naws_access_key_id = AKIAPROD000000000001\naws_secret_access_key = prod-secret-value-0001\n";
    assert!(taken(&format!("{own}{prod}"), "") && taken(&format!("{prod}{own}"), "[profile prod] ; production\nrole_arn = arn:aws:iam::1:role/x\n"));
    // Shared by every profile in the credentials file, its key included.
    assert_eq!(read_with(&format!("[DEFAULT]\nrole_arn = arn:aws:iam::1:role/reader\n{own}"), "").map(|_| ()).unwrap_err(), LocalSigninFault::NotFound);
    assert_eq!(read_with(&format!("[DEFAULT]\n{key}[default]\n"), "").map(|_| ()).unwrap_err(), LocalSigninFault::NotFound);
    assert!(taken(&own, "[DEFAULT]\nregion =\n[default]\nregion = eu-west-1\n"), "nothing set there");
    // What belongs to the setting above it is not one of its own; a key that
    // goes on is no key.
    assert!(taken(&own, "[default]\ns3 =\n  max_concurrent_requests = 20\n  role_arn = nothing\nregion = eu-west-1\n"));
    assert!(read_with(&format!("[default]\naws_access_key_id = {KEY}\naws_secret_access_key = {SECRET}\n  more\n"), "").is_err());
    // Indented all through, colons, spaces and comments: the key all the same.
    assert!(taken(&format!("# mine\n[default]\n\n  aws_access_key_id : {KEY}\n  ; the secret\n  aws_secret_access_key={SECRET}\n"), ""));
    // In doubt, in either file and in any section: refused whole.
    for (what, doubt) in [
        ("no value", "[default]\nrole_arn\n"),
        ("before any section", "role_arn = x\n[default]\n"),
        ("a section twice", "[default]\n[default]\nrole_arn = x\n"),
        ("a key twice", "[work]\nregion = a\nregion = b\n"),
        ("named both ways", "[default]\nregion = a\n[profile default]\nregion = b\n"),
        ("never closed", "[default\nrole_arn = x\n"),
        ("closed twice", "[default] # [x]\nrole_arn = x\n"),
        ("no name", "[]\nrole_arn = x\n"),
        ("no key", "[default]\n= x\n"),
        ("a return alone", "[default]\nregion = a\rrole_arn = x\n"),
        ("a byte-order mark", "\u{FEFF}[default]\nrole_arn = x\n"),
    ] {
        assert_eq!(read_with(&own, doubt).map(|_| ()).unwrap_err(), LocalSigninFault::Unreadable, "{what}, in the config");
        assert!(read_with(&format!("{doubt}{key}"), "").is_err(), "{what}, in the credentials");
    }
}

#[test]
fn github_takes_its_own_host_alone_in_a_file_gh_reads() {
    let home = scratch("gh");
    let at = places(&home, true);
    put(&home, ".config/gh/hosts.yml", &format!("ghe.example.com:\n    user: jane\n    oauth_token: gho_enterprise0000000000\ngithub.com:\n    git_protocol: ssh\n    users:\n        octocat:\n            oauth_token: {TOKEN}\n        hubot:\n            oauth_token: gho_hubot00000000000000\n    user: octocat\n    oauth_token: {TOKEN}\n"));
    let found = read(&at, LocalSigninSource::GithubLocalConfig).unwrap();
    let hosts = file_of(&found, "hosts.yml");
    assert!(!hosts.contains("enterprise") && !hosts.contains("hubot"), "{hosts}");
    assert_eq!(super::super::gh_hosts_signin(hosts), Some((Some("octocat".into()), TOKEN.into())), "read back as gh's own");
    assert_eq!(found.account.as_deref(), Some("octocat"));
    // Its token in the Keychain: nothing in the file, so nothing found.
    put(&home, ".config/gh/hosts.yml", "github.com:\n    users:\n        octocat:\n    user: octocat\n");
    assert_eq!(fault(&at, LocalSigninSource::GithubLocalConfig), LocalSigninFault::NotFound);
}

#[test]
fn cloudflare_vercel_and_netlify_are_read_where_each_system_keeps_them() {
    let cf = json!({ "oauth_token": "cf-access-token-0001", "expiration_time": "2030-01-01T00:00:00.000Z" }).to_string();
    let vercel = json!({ "token": "vca_exampletoken0001" }).to_string();
    let netlify = json!({ "userId": "u1", "users": { "u0": { "auth": { "token": "nfp_another_token0001" } }, "u1": { "email": "jane.doe@mail.example.com", "auth": { "token": "nfp_exampletoken0001" } } } }).to_string();
    for macos in [false, true] {
        let home = scratch("json");
        let at = places(&home, macos);
        let config = if macos { "Library/Preferences" } else { ".config" };
        put(&home, &format!("{config}/cloudflare/config/default.json"), &cf);
        put(&home, if macos { "Library/Application Support/com.vercel.cli/auth.json" } else { ".local/share/com.vercel.cli/auth.json" }, &vercel);
        put(&home, &format!("{config}/netlify/config.json"), &netlify);
        assert_eq!(file_of(&read(&at, LocalSigninSource::CloudflareLocalConfig).unwrap(), "config/cloudflare/config/default.json"), cf);
        assert_eq!(file_of(&read(&at, LocalSigninSource::VercelLocalConfig).unwrap(), "auth.json"), vercel);
        let found = read(&at, LocalSigninSource::NetlifyLocalConfig).unwrap();
        assert_eq!((secrets_of(&found), found.account.as_deref()), ([("NETLIFY_AUTH_TOKEN", "nfp_exampletoken0001")].into(), Some("jane.doe@mail.example.com")));
        for (file, said) in [(format!("{config}/cloudflare/config/default.json"), "{}"), (format!("{config}/cloudflare/config/default.json"), "[1]"), (format!("{config}/cloudflare/config/default.json"), "{\"oauth_token\": 7}")] {
            put(&home, &file, said);
            assert_eq!(fault(&at, LocalSigninSource::CloudflareLocalConfig), LocalSigninFault::NotFound, "{said}");
        }
    }
    // `XDG_CONFIG_HOME` is the CLI's own word, on either system.
    let home = scratch("xdg");
    put(&home, "xdg/cloudflare/config/default.json", &cf);
    let at = Places { config: Some(home.join("xdg")), ..places(&home, true) };
    assert!(read(&at, LocalSigninSource::CloudflareLocalConfig).is_ok());
}

/// A sign-in whose refresh token is replaced as it is used is the person's
/// alone: a copy's first renewal would sign them out of their own CLI.
#[test]
fn a_sign_in_that_renews_itself_by_a_one_time_token_is_never_taken() {
    for (source, file, token, renewal) in [(LocalSigninSource::CloudflareLocalConfig, ".config/cloudflare/config/default.json", "oauth_token", "refresh_token"), (LocalSigninSource::VercelLocalConfig, ".local/share/com.vercel.cli/auth.json", "token", "refreshToken")] {
        let home = scratch("rotating");
        for (renewal, taken) in [(Value::Null, true), (json!(""), true), (json!("one-time-refresh-token-01"), false), (json!({ "value": "x" }), false)].map(|(value, taken)| ((renewal, value), taken)) {
            put(&home, file, &json!({ token: "an-access-token-0001", renewal.0: renewal.1 }).to_string());
            assert_eq!(read(&places(&home, false), source).map(|_| ()), if taken { Ok(()) } else { Err(LocalSigninFault::NotFound) }, "{source:?} {}", renewal.1);
        }
        // However it is spelled.
        for renewal in ["refresh_token", "refreshToken", "refresh-token", "Refresh-Token"] {
            put(&home, file, &json!({ token: "an-access-token-0001", renewal: "one-time-refresh-token-01" }).to_string());
            assert_eq!(fault(&places(&home, false), source), LocalSigninFault::NotFound, "{renewal}");
        }
    }
}

fn gcloud_home(name: &str, config: &str, kind: &str) -> PathBuf {
    let home = scratch(name);
    put(&home, ".config/gcloud/active_config", "work");
    put(&home, ".config/gcloud/configurations/config_work", config);
    let file = put(&home, ".config/gcloud/credentials.db", "");
    let conn = rusqlite::Connection::open(file).unwrap();
    conn.execute_batch("CREATE TABLE \"credentials\" (account_id TEXT PRIMARY KEY, value BLOB)").unwrap();
    for account in ["jane@example.com", "other@example.com"] {
        conn.execute("INSERT INTO credentials VALUES (?1, ?2)", [account, &json!({ "type": kind, "refresh_token": format!("1//refresh-{account}") }).to_string()]).unwrap();
    }
    home
}

#[test]
fn gcloud_takes_the_active_account_and_writes_its_settings_anew() {
    let home = gcloud_home("gcloud", "[core]\naccount = jane@example.com\nproject = my-project\ndisable_usage_reporting = False\n[compute]\nregion = europe-west1\nzone = bad;zone\n[proxy]\naddress = 10.0.0.1\n", "authorized_user");
    let found = read(&places(&home, false), LocalSigninSource::GcpLocalConfig).unwrap();
    assert_eq!(file_of(&found, "configurations/config_default"), "[core]\naccount = jane@example.com\nproject = my-project\n\n[compute]\nregion = europe-west1\n");
    let dir = scratch("gcloud-runner");
    let runner = runner(&dir);
    let staged = Staged::make(&runner, "gcp", &found).unwrap();
    let file = runner.profile_dir("gcp", &staged.slug).unwrap().join("credentials.db");
    assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
    let conn = rusqlite::Connection::open(&file).unwrap();
    let accounts: Vec<String> = conn.prepare("SELECT account_id FROM credentials").unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(accounts, ["jane@example.com"], "never another account's");
}

#[test]
fn gcloud_acting_as_someone_else_or_elsewhere_is_not_taken() {
    for more in ["[auth]\nimpersonate_service_account = sa@p.iam.gserviceaccount.com\n", "[auth]\ncredential_file_override = /tmp/x.json\n", "[api_endpoint_overrides]\nstorage = https://example.com/\n", "[auth]\n    impersonate_service_account = sa@p.iam.gserviceaccount.com\n", "[auth]\n    credential_file_override: /tmp/x.json\n", "[auth] # as\nimpersonate_service_account = sa@p.iam.gserviceaccount.com\n", "[DEFAULT]\nimpersonate_service_account = sa@p.iam.gserviceaccount.com\n"] {
        let home = gcloud_home("gcloud-as", &format!("[core]\naccount = jane@example.com\n{more}"), "authorized_user");
        assert_eq!(fault(&places(&home, false), LocalSigninSource::GcpLocalConfig), LocalSigninFault::NotFound, "{more}");
    }
    let home = gcloud_home("gcloud-doubt", "[core]\naccount = jane@example.com\n[auth]\nimpersonate_service_account\n", "authorized_user");
    assert_eq!(fault(&places(&home, false), LocalSigninSource::GcpLocalConfig), LocalSigninFault::Unreadable);
    // One that runs a program or reads a file for its token.
    let home = gcloud_home("gcloud-ext", "[core]\naccount = jane@example.com\n", "external_account");
    assert_eq!(fault(&places(&home, false), LocalSigninSource::GcpLocalConfig), LocalSigninFault::Unsupported);
    let home = gcloud_home("gcloud-none", "[core]\naccount = gone@example.com\n", "authorized_user");
    assert_eq!(fault(&places(&home, false), LocalSigninSource::GcpLocalConfig), LocalSigninFault::NotFound);
    let home = gcloud_home("gcloud-name", "", "authorized_user");
    put(&home, ".config/gcloud/active_config", "../../x");
    assert_eq!(fault(&places(&home, false), LocalSigninSource::GcpLocalConfig), LocalSigninFault::NotFound);
}

const GCLOUD: &str = "[core]\naccount = jane@example.com\n";

/// gcloud makes its two settings files by the umask, `0664` on Ubuntu, where
/// each user has a group of their own; its credentials it makes `0600`.
#[test]
fn gclouds_settings_may_be_its_groups_to_write_and_its_credentials_never() {
    let home = gcloud_home("gcloud-umask", GCLOUD, "authorized_user");
    put(&home, ".config/gcloud/configurations/config_default", GCLOUD);
    put(&home, ".config/gcloud/active_config", "default");
    let at = places(&home, false);
    let mode = |file: &str, mode: u32| std::fs::set_permissions(home.join(".config/gcloud").join(file), std::fs::Permissions::from_mode(mode)).unwrap();
    mode("active_config", 0o664);
    mode("configurations/config_default", 0o664);
    assert!(read(&at, LocalSigninSource::GcpLocalConfig).is_ok());
    for (file, no, yes) in [("active_config", 0o666, 0o664), ("configurations/config_default", 0o646, 0o664), ("credentials.db", 0o660, 0o600), ("credentials.db", 0o602, 0o600)] {
        mode(file, no);
        assert_eq!(fault(&at, LocalSigninSource::GcpLocalConfig), LocalSigninFault::Unreadable, "{file} {no:o}");
        mode(file, yes);
    }
    assert!(read(&at, LocalSigninSource::GcpLocalConfig).is_ok());
}

/// They say which account is taken and what narrows it, so a group with
/// anyone else in it may not write them, unless a folder on the way to them
/// lets nobody else through.
#[test]
fn gclouds_settings_another_person_may_change_are_refused() {
    let home = gcloud_home("gcloud-shared", GCLOUD, "authorized_user");
    let mode = |rel: &str, mode: u32| std::fs::set_permissions(home.join(rel), std::fs::Permissions::from_mode(mode)).unwrap();
    for dir in ["", ".config", ".config/gcloud", ".config/gcloud/configurations"] {
        mode(dir, 0o755);
    }
    let shared = Places { alone: Alone { own_group: |_| false, no_lists: |_| true }, ..places(&home, false) };
    let source = LocalSigninSource::GcpLocalConfig;
    for file in [".config/gcloud/active_config", ".config/gcloud/configurations/config_work"] {
        mode(file, 0o664);
        assert_eq!(fault(&shared, source), LocalSigninFault::Unreadable, "{file}");
        assert!(read(&places(&home, false), source).is_ok(), "{file}: the group is this user's alone");
        for dir in ["", ".config", ".config/gcloud"] {
            mode(dir, 0o700);
            assert!(read(&shared, source).is_ok(), "{file}: nobody else gets past {dir:?}");
            mode(dir, 0o710);
            assert_eq!(fault(&shared, source), LocalSigninFault::Unreadable, "{file}: {dir:?} lets the group through");
            mode(dir, 0o755);
        }
        mode(file, 0o644);
        assert!(read(&shared, source).is_ok(), "{file}: the group may only read it");
    }
}

/// A mode says who gets in only where no access list lets in more: with one
/// on the file, or on the folder that would shut others out, or where none
/// can be ruled out, a file its group may write is refused.
#[test]
fn gclouds_settings_an_access_list_may_open_are_refused() {
    let source = LocalSigninSource::GcpLocalConfig;
    let home = gcloud_home("gcloud-lists", GCLOUD, "authorized_user");
    let mode = |rel: &str, mode: u32| std::fs::set_permissions(home.join(rel), std::fs::Permissions::from_mode(mode)).unwrap();
    for dir in ["", ".config", ".config/gcloud", ".config/gcloud/configurations"] {
        mode(dir, 0o700);
    }
    let with = |own_group: fn(u32) -> bool, no_lists: fn(&std::fs::File) -> bool| Places { alone: Alone { own_group, no_lists }, ..places(&home, false) };
    let on_a_folder = |file: &std::fs::File| !file.metadata().unwrap().is_dir();
    let on_the_file = |file: &std::fs::File| file.metadata().unwrap().is_dir();
    for file in [".config/gcloud/active_config", ".config/gcloud/configurations/config_work"] {
        mode(file, 0o664);
        assert!(read(&with(|_| false, |_| true), source).is_ok(), "{file}: behind a folder of this user's alone");
        assert_eq!(fault(&with(|_| false, on_a_folder), source), LocalSigninFault::Unreadable, "{file}: that folder has a list");
        assert!(read(&with(|_| true, on_a_folder), source).is_ok(), "{file}: the group's word does not rest on the folder");
        assert_eq!(fault(&with(|_| true, on_the_file), source), LocalSigninFault::Unreadable, "{file}: it has a list");
        assert_eq!(fault(&with(|_| true, |_| false), source), LocalSigninFault::Unreadable, "{file}: none can be ruled out");
        mode(file, 0o644);
        assert!(read(&with(|_| false, on_the_file), source).is_ok(), "{file}: it has a list, and nobody else gets to it");
        assert_eq!(fault(&with(|_| false, |_| false), source), LocalSigninFault::Unreadable, "{file}: a list may let others get to it, and write it");
    }
}

/// A mode of `0644`, or `0600`, says no more than another: a Mac's list lets
/// others write past either and leaves both as they were. Refused where the
/// file has one and others can get to it, by its folders' modes or by a list
/// on the one that would keep them out.
#[test]
fn a_list_on_a_file_only_its_owner_may_write_is_refused_where_others_get_to_it() {
    type NoLists = fn(&std::fs::File) -> bool;
    let lists: [(&str, NoLists); 4] = [
        ("none", |_| true),
        ("on the file", |file| file.metadata().unwrap().is_dir()),
        ("on the folders", |file| !file.metadata().unwrap().is_dir()),
        ("on both", |_| false),
    ];
    let token = json!({ "user": { "token": "railway-example-token-01" } }).to_string();
    for (folders, list, taken) in [
        (0o755, "none", true),
        (0o755, "on the file", false),
        (0o755, "on the folders", true),
        (0o755, "on both", false),
        (0o700, "none", true),
        (0o700, "on the file", true),
        (0o700, "on the folders", true),
        (0o700, "on both", false),
    ] {
        let no_lists = lists.iter().find(|(name, _)| *name == list).unwrap().1;
        let home = gcloud_home("lists-any-mode", GCLOUD, "authorized_user");
        put(&home, ".railway/config.json", &token);
        let mode = |rel: &str, mode: u32| std::fs::set_permissions(home.join(rel), std::fs::Permissions::from_mode(mode)).unwrap();
        for dir in ["", ".config", ".config/gcloud", ".config/gcloud/configurations", ".railway"] {
            mode(dir, folders);
        }
        let at = Places { alone: Alone { own_group: |_| false, no_lists }, ..places(&home, false) };
        let expected = if taken { Ok(()) } else { Err(LocalSigninFault::Unreadable) };
        for file_mode in [0o644, 0o600] {
            for file in [".config/gcloud/active_config", ".config/gcloud/configurations/config_work", ".railway/config.json"] {
                mode(file, file_mode);
            }
            // Settings a group may ever write, and a secret none may.
            for source in [LocalSigninSource::GcpLocalConfig, LocalSigninSource::RailwayLocalConfig] {
                assert_eq!(read(&at, source).map(|_| ()), expected, "{source:?}: {folders:o}, {file_mode:o}, a list {list}");
            }
            // One that only looks holds gcloud's database to the same.
            assert_eq!(read(&Places { scratch: None, ..at.clone() }, LocalSigninSource::GcpLocalConfig).map(|_| ()), expected);
        }
    }
    // One folder shut to all is enough, wherever on the way it is.
    let home = gcloud_home("lists-one-folder", GCLOUD, "authorized_user");
    for dir in ["", ".config", ".config/gcloud", ".config/gcloud/configurations"] {
        std::fs::set_permissions(home.join(dir), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let at = Places { alone: Alone { own_group: |_| false, no_lists: |file| file.metadata().unwrap().is_dir() }, ..places(&home, false) };
    for dir in ["", ".config", ".config/gcloud"] {
        assert_eq!(fault(&at, LocalSigninSource::GcpLocalConfig), LocalSigninFault::Unreadable);
        std::fs::set_permissions(home.join(dir), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(read(&at, LocalSigninSource::GcpLocalConfig).is_ok(), "{dir:?}");
        std::fs::set_permissions(home.join(dir), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A Mac's own lists, put on with its own `chmod`: what they let in is seen,
/// though no mode shows it, and macOS's own `deny delete` lets nobody in.
#[cfg(target_os = "macos")]
#[test]
fn a_macs_own_lists_are_read_and_only_what_lets_others_in_is_refused() {
    let list = |entry: &str, path: &Path| {
        let done = std::process::Command::new("/bin/chmod").args(["+a", entry]).arg(path).status().unwrap();
        assert!(done.success(), "chmod +a {entry:?} {}", path.display());
    };
    let unlisted = |path: &Path| no_lists(&std::fs::File::open(path).unwrap());
    let settings = ".config/gcloud/configurations/config_work";
    let made = |name: &str, folders: u32| {
        let home = gcloud_home(name, GCLOUD, "authorized_user");
        for dir in ["", ".config", ".config/gcloud", ".config/gcloud/configurations"] {
            std::fs::set_permissions(home.join(dir), std::fs::Permissions::from_mode(folders)).unwrap();
        }
        for file in [".config/gcloud/active_config", settings] {
            std::fs::set_permissions(home.join(file), std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        home
    };
    let real = |home: &Path| Places { alone: Alone { own_group, no_lists }, ..places(home, true) };
    let source = LocalSigninSource::GcpLocalConfig;

    // None at all, behind a folder of this user's alone or not.
    for folders in [0o700, 0o755] {
        let home = made("mac-clean", folders);
        assert!(unlisted(&home) && unlisted(&home.join(settings)), "{folders:o}");
        assert!(read(&real(&home), source).is_ok(), "{folders:o}");
    }
    // What macOS puts on a home itself: still shut, so a list on the file
    // lets nobody in.
    let home = made("mac-deny", 0o700);
    list("everyone deny delete", &home);
    assert!(unlisted(&home) && read(&real(&home), source).is_ok());
    list("everyone allow write", &home.join(settings));
    assert!(!unlisted(&home.join(settings)) && read(&real(&home), source).is_ok(), "nobody else gets to it");
    // Denying first does not hide what is let in after.
    list("everyone allow search", &home);
    assert!(!unlisted(&home));
    // Others may write it, and get to it by its folders' modes.
    let home = made("mac-file", 0o755);
    list("everyone allow write", &home.join(settings));
    assert_eq!(std::fs::metadata(home.join(settings)).unwrap().mode() & 0o777, 0o644, "its mode says nothing of it");
    assert!(!unlisted(&home.join(settings)));
    assert_eq!(fault(&real(&home), source), LocalSigninFault::Unreadable);
    // Or by a list on each folder that would keep them out.
    let home = made("mac-both", 0o700);
    list("everyone allow write", &home.join(settings));
    for dir in ["", ".config", ".config/gcloud", ".config/gcloud/configurations"] {
        assert!(read(&real(&home), source).is_ok(), "{dir:?} is shut still");
        list("everyone allow search", &home.join(dir));
        assert_eq!(std::fs::metadata(home.join(dir)).unwrap().mode() & 0o777, 0o700);
        assert!(!unlisted(&home.join(dir)));
    }
    assert_eq!(fault(&real(&home), source), LocalSigninFault::Unreadable);
    // A secret of `0600` is held to the same.
    let home = made("mac-secret", 0o755);
    list("everyone allow read,write", &home.join(".config/gcloud/credentials.db"));
    assert_eq!(fault(&real(&home), source), LocalSigninFault::Unreadable);
    // Its last entry taken off again, it lets nobody in.
    let off = std::process::Command::new("/bin/chmod").args(["-a#", "0"]).arg(home.join(".config/gcloud/credentials.db")).status().unwrap();
    assert!(off.success() && read(&real(&home), source).is_ok());
}

/// [`no_lists`] asked of the system: on Linux only of what has neither list,
/// on a Mac of what has none ([`a_macs_own_lists_are_read_and_only_what_lets_others_in_is_refused`]),
/// and known nowhere else.
#[test]
fn a_list_is_ruled_out_only_where_the_system_says_there_is_none() {
    let dir = scratch("lists");
    let folder = dir.join("private");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(folder.join("file"), "").unwrap();
    let ruled_out = |path: &Path| no_lists(&std::fs::File::open(path).unwrap());
    #[cfg(target_os = "macos")]
    assert!(ruled_out(&folder) && ruled_out(&folder.join("file")));
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    assert!(!ruled_out(&folder) && !ruled_out(&folder.join("file")));
    #[cfg(target_os = "linux")]
    for list in [c"system.posix_acl_access", c"system.posix_acl_default"] {
        use std::os::fd::AsRawFd;
        // One more named in it, and a mask that keeps the mode at 0700.
        // SAFETY: getuid takes nothing and cannot fail.
        let entries: [(u16, u16, u32); 5] = [(1, 7, u32::MAX), (2, 5, unsafe { libc::getuid() }), (4, 0, u32::MAX), (16, 0, u32::MAX), (32, 0, u32::MAX)];
        let mut value = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in entries {
            value.extend(tag.to_le_bytes().into_iter().chain(perm.to_le_bytes()).chain(id.to_le_bytes()));
        }
        let file = std::fs::File::open(&folder).unwrap();
        // SAFETY: a descriptor held here, NUL-ended names and a buffer with
        // its own length.
        let (set, why) = unsafe { (libc::fsetxattr(file.as_raw_fd(), list.as_ptr(), value.as_ptr().cast(), value.len(), 0), std::io::Error::last_os_error()) };
        if set != 0 {
            // No such lists here: nothing says there is none.
            eprintln!("no access lists in {}: {why}", dir.display());
            assert_eq!(why.raw_os_error(), Some(libc::EOPNOTSUPP), "{why}");
            assert!(!no_lists(&file));
            continue;
        }
        assert_eq!(std::fs::metadata(&folder).unwrap().mode() & 0o777, 0o700, "its mode says nothing of it");
        assert!(!no_lists(&file), "{list:?}");
        // SAFETY: as above.
        assert_eq!(unsafe { libc::fremovexattr(file.as_raw_fd(), list.as_ptr()) }, 0);
        assert!(no_lists(&file) && ruled_out(&folder.join("file")));
    }
}

#[test]
fn a_group_is_this_users_alone_only_where_nothing_says_otherwise() {
    let accounts = "root:x:0:0:root:/root:/bin/sh\njane:x:1000:1000::/home/jane:/bin/sh\nsam:x:1001:1001::/home/sam:/bin/sh\n";
    let own = |group: &str, members: &[&str], accounts: &str| of_one("jane", 1000, group, &members.iter().map(|m| (*m).to_owned()).collect::<Vec<_>>(), accounts);
    assert!(own("jane", &[], accounts) && own("jane", &["jane"], accounts));
    assert!(!own("staff", &[], accounts), "not by their name");
    assert!(!own("jane", &["jane", "sam"], accounts), "another in it");
    assert!(!own("jane", &[], &format!("{accounts}kim:x:1002:1000::/home/kim:/bin/sh\n")), "another's first group");
    // Asked of this system: whoever runs this has a name, and so has their
    // group; a group nobody has is nobody's.
    // SAFETY: getuid takes nothing and cannot fail.
    let (user, first) = user_of(unsafe { libc::getuid() }).unwrap();
    assert!(!user.is_empty() && group_of(first).is_some_and(|(group, _)| !group.is_empty()));
    assert!(!own_group(u32::MAX - 7));
}

/// A link at `.config` itself, or at the CLI's folder in it, is one like any
/// other: both are walked from the home.
#[test]
fn a_linked_config_folder_is_not_followed() {
    for (rel, source) in [(".config", LocalSigninSource::GcpLocalConfig), (".config/gcloud", LocalSigninSource::GcpLocalConfig), (".config", LocalSigninSource::GithubLocalConfig), (".config/gh", LocalSigninSource::GithubLocalConfig)] {
        let home = gcloud_home("config-link", GCLOUD, "authorized_user");
        put(&home, ".config/gh/hosts.yml", &format!("github.com:\n    user: octocat\n    oauth_token: {TOKEN}\n"));
        assert!(read(&places(&home, false), source).is_ok());
        std::fs::rename(home.join(rel), home.join("elsewhere")).unwrap();
        symlink(home.join("elsewhere"), home.join(rel)).unwrap();
        assert_eq!(fault(&places(&home, false), source), LocalSigninFault::Unreadable, "{rel}");
    }
}

/// Makes a file wrong at a path.
type Spoil<'a> = &'a dyn Fn(&Path);

/// A sheet that only looks copies nothing, gcloud's database included, and
/// still says nothing is there where a file of it is not one to read.
#[test]
fn looking_for_gclouds_sign_in_writes_nothing() {
    let home = gcloud_home("gcloud-look", GCLOUD, "authorized_user");
    let at = Places { scratch: None, ..places(&home, false) };
    let found = read(&at, LocalSigninSource::GcpLocalConfig).unwrap();
    assert!(found.account.as_deref() == Some("jane@example.com") && found.gcloud.is_none() && found.files.is_empty());
    assert_eq!(std::fs::read_dir(home.join("node")).unwrap().count(), 0);
    std::fs::set_permissions(home.join(".config/gcloud/credentials.db"), std::fs::Permissions::from_mode(0o666)).unwrap();
    assert_eq!(fault(&at, LocalSigninSource::GcpLocalConfig), LocalSigninFault::Unreadable);
    std::fs::remove_file(home.join(".config/gcloud/credentials.db")).unwrap();
    assert_eq!(fault(&at, LocalSigninSource::GcpLocalConfig), LocalSigninFault::NotFound);
}

/// What SQLite keeps beside the database is held to the same as it: a link,
/// a second name, one others may write or one too large, each refused.
#[test]
fn what_lies_beside_gclouds_database_is_held_to_the_same() {
    for suffix in ["-wal", "-shm", "-journal"] {
        let spoils: [(&str, Spoil); 5] = [
            ("link", &|file| symlink("/etc/hostname", file).unwrap()),
            ("hard link", &|file| {
                std::fs::write(file.with_extension("twin"), "").unwrap();
                std::fs::hard_link(file.with_extension("twin"), file).unwrap();
            }),
            ("others write", &|file| {
                std::fs::write(file, "").unwrap();
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o666)).unwrap();
            }),
            ("folder", &|file| std::fs::create_dir(file).unwrap()),
            ("large", &|file| {
                std::fs::File::create(file).unwrap().set_len(DATABASE_MOST + 1).unwrap();
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)).unwrap();
            }),
        ];
        for (what, spoil) in spoils {
            let home = gcloud_home("gcloud-beside", GCLOUD, "authorized_user");
            spoil(&home.join(format!(".config/gcloud/credentials.db{suffix}")));
            assert_eq!(fault(&places(&home, false), LocalSigninSource::GcpLocalConfig), LocalSigninFault::Unreadable, "{suffix}: {what}");
        }
    }
}

/// The files checked are the files read: another put in the database's place
/// is not looked at, and its being there is seen.
#[test]
fn gclouds_database_is_read_from_the_files_that_were_checked() {
    let home = gcloud_home("gcloud-swapped", GCLOUD, "authorized_user");
    let rel = ".config/gcloud/credentials.db";
    let source = Database::open(&home, rel, ALONE).unwrap();
    let other = gcloud_home("gcloud-other", GCLOUD, "service_account");
    std::fs::rename(other.join(rel), home.join(rel)).unwrap();
    let copy = scratch("gcloud-copy");
    source.copy_into(&copy).unwrap();
    let Ok(SqlValue::Text(value)) = credential_in(&copy.join("credentials.db"), "jane@example.com") else { panic!("read") };
    assert!(value.contains("authorized_user") && !value.contains("service_account"), "{value}");
    assert_eq!(std::fs::metadata(copy.join("credentials.db")).unwrap().mode() & 0o777, 0o600);
    assert!(source.stamps().is_some() && source.stamps() != Database::open(&home, rel, ALONE).unwrap().stamps(), "a swap is seen");
    // Nothing of a read is left on the node.
    let at = places(&home, false);
    assert!(read(&at, LocalSigninSource::GcpLocalConfig).is_ok());
    assert_eq!(std::fs::read_dir(at.scratch.as_ref().unwrap()).unwrap().count(), 0);
}

/// A sign-in still in the write-ahead log is read, one in it too long to be
/// one is not, and gcloud's own files are left as they were.
#[test]
fn a_credential_in_the_write_ahead_log_is_read_and_measured() {
    let home = gcloud_home("gcloud-wal", GCLOUD, "authorized_user");
    let folder = home.join(".config/gcloud");
    let writer = rusqlite::Connection::open(folder.join("credentials.db")).unwrap();
    writer.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;").unwrap();
    let put_value = |value: &str| {
        writer.execute("UPDATE credentials SET value = ?1 WHERE account_id = 'jane@example.com'", [value]).unwrap();
        for suffix in ["-wal", "-shm"] {
            std::fs::set_permissions(folder.join(format!("credentials.db{suffix}")), std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    };
    put_value(&json!({ "type": "authorized_user", "refresh_token": "1//only-in-the-log" }).to_string());
    let names = || {
        let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        names
    };
    let before = names();
    let found = read(&places(&home, false), LocalSigninSource::GcpLocalConfig).unwrap();
    assert!(matches!(&found.gcloud, Some((_, SqlValue::Text(value))) if value.contains("only-in-the-log")));
    assert_eq!(names(), before);
    put_value(&json!({ "type": "authorized_user", "refresh_token": "x".repeat(FILE_MOST as usize) }).to_string());
    assert!(std::fs::metadata(folder.join("credentials.db")).unwrap().len() < FILE_MOST, "it is in the log alone");
    assert_eq!(fault(&places(&home, false), LocalSigninSource::GcpLocalConfig), LocalSigninFault::Unreadable);
}

#[test]
fn the_dev_clis_tokens_are_read_from_their_files() {
    let home = scratch("dev");
    let at = places(&home, false);
    put(&home, ".fly/config.yml", "last_login: 2026-01-01T00:00:00Z\naccess_token: FlyV1 fm2_exampletoken0001,fm2_another\nauto_update: true\n");
    assert_eq!(secrets_of(&read(&at, LocalSigninSource::FlyctlLocalConfig).unwrap()), [("FLY_API_TOKEN", "FlyV1 fm2_exampletoken0001,fm2_another")].into());
    put(&home, ".fly/config.yml", "access_token: FlyV1\n    fm2_exampletoken0001\nauto_update: true\n");
    assert_eq!(secrets_of(&read(&at, LocalSigninSource::FlyctlLocalConfig).unwrap()), [("FLY_API_TOKEN", "FlyV1 fm2_exampletoken0001")].into(), "a folded line");
    put(&home, ".fly/config.yml", "access_token: \"\"\n");
    assert_eq!(fault(&at, LocalSigninSource::FlyctlLocalConfig), LocalSigninFault::NotFound);

    put(&home, ".railway/config.json", &json!({ "projects": {}, "user": { "token": "railway-example-token-01" } }).to_string());
    assert_eq!(secrets_of(&read(&at, LocalSigninSource::RailwayLocalConfig).unwrap()), [("RAILWAY_API_TOKEN", "railway-example-token-01")].into());
    // An hour's token, whose renewal two programs may not share.
    put(&home, ".railway/config.json", &json!({ "user": { "token": null, "accessToken": "railway-access-token-01", "refreshToken": "railway-refresh-token-01" } }).to_string());
    assert_eq!(fault(&at, LocalSigninSource::RailwayLocalConfig), LocalSigninFault::NotFound);

    put(&home, ".netrc", "# mine\nmachine git.heroku.com\n  login jane@example.com\n  password HRKU-git-0000000001\nmacdef init\nmachine api.heroku.com login x password macro-password-01\n\nmachine api.heroku.com\n  login jane@example.com\n  password HRKU-example-0000001\ndefault login anonymous password x\n");
    let found = read(&at, LocalSigninSource::HerokuLocalConfig).unwrap();
    assert_eq!((secrets_of(&found), found.account.as_deref()), ([("HEROKU_API_KEY", "HRKU-example-0000001")].into(), Some("jane@example.com")));

    let planetscale = put(&home, ".config/planetscale/access-token", "pscale-example-token-0001");
    assert_eq!(file_of(&read(&at, LocalSigninSource::PlanetscaleLocalConfig).unwrap(), PLANETSCALE_IN_PROFILE), "pscale-example-token-0001");
    assert_eq!(fault(&places(&home, true), LocalSigninSource::PlanetscaleLocalConfig), LocalSigninFault::NotFound, "a Mac's is in its Keychain");
    let bound = json!({ "type": "dpop", "access_token": "pscale-bound-token-0001", "dpop_key": "-----BEGIN PRIVATE KEY-----\nMIGHAgEAMBMGByqGSM49\n-----END PRIVATE KEY-----\n" }).to_string();
    std::fs::write(&planetscale, &bound).unwrap();
    assert!(read(&at, LocalSigninSource::PlanetscaleLocalConfig).is_ok());
    for before in ["", " \n", "\u{FEFF}", "\u{FEFF}\n"] {
        assert!(planetscale_secrets(format!("{before}{bound}\n").as_bytes()).unwrap().contains(&"pscale-bound-token-0001".to_owned()), "{before:?}");
        assert_eq!(planetscale_secrets(format!("{before}pscale-example-token-0001\n").as_bytes()).unwrap(), ["pscale-example-token-0001"], "{before:?}");
    }
}

/// A link anywhere under the home, a second name, a FIFO, a file others may
/// write and one too large: each refused, and the FIFO never waited on.
#[test]
fn only_a_plain_file_of_this_persons_own_is_read() {
    let rel = ".railway/config.json";
    let text = json!({ "user": { "token": "railway-example-token-01" } }).to_string();
    let refused = |name: &str, spoil: &dyn Fn(&Path)| {
        let home = scratch(name);
        put(&home, rel, &text);
        assert!(read(&places(&home, false), LocalSigninSource::RailwayLocalConfig).is_ok());
        spoil(&home);
        assert_eq!(fault(&places(&home, false), LocalSigninSource::RailwayLocalConfig), LocalSigninFault::Unreadable, "{name}");
    };
    refused("link", &|home| {
        std::fs::rename(home.join(rel), home.join("real.json")).unwrap();
        symlink(home.join("real.json"), home.join(rel)).unwrap();
    });
    refused("folder-link", &|home| {
        std::fs::rename(home.join(".railway"), home.join("elsewhere")).unwrap();
        symlink(home.join("elsewhere"), home.join(".railway")).unwrap();
    });
    refused("hard-link", &|home| std::fs::hard_link(home.join(rel), home.join("twin")).unwrap());
    refused("fifo", &|home| {
        std::fs::remove_file(home.join(rel)).unwrap();
        let path = std::ffi::CString::new(home.join(rel).to_str().unwrap()).unwrap();
        // SAFETY: mkfifo(3) of a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    });
    refused("others-write", &|home| std::fs::set_permissions(home.join(rel), std::fs::Permissions::from_mode(0o620)).unwrap());
    refused("large", &|home| std::fs::write(home.join(rel), vec![b' '; FILE_MOST as usize + 1]).unwrap());
    refused("folder", &|home| {
        std::fs::remove_file(home.join(rel)).unwrap();
        std::fs::create_dir(home.join(rel)).unwrap();
    });
}

#[test]
fn a_tailnet_is_found_only_where_it_is_up() {
    let said = |state: &str| json!({ "BackendState": state, "Self": { "HostName": "studio" }, "CurrentTailnet": { "Name": "jane@example.com" } }).to_string();
    assert_eq!(tailnet(said("Running").as_bytes()), Ok(Some("jane@example.com".into())));
    for state in ["NeedsLogin", "Stopped", "Starting"] {
        assert_eq!(tailnet(said(state).as_bytes()), Err(LocalSigninFault::NotFound), "{state}");
    }
    assert!(tailnet(b"not json").is_err());
}

#[test]
fn dia_is_a_macs_app_alone() {
    let home = scratch("dia");
    assert_eq!(dia(&places(&home, true)), None);
    std::fs::create_dir_all(home.join("Applications/Dia.app")).unwrap();
    assert_eq!(dia(&places(&home, true)), Some(LocalSigninDetail::Installed));
    std::fs::create_dir_all(home.join("Library/Application Support/Dia")).unwrap();
    assert_eq!(dia(&places(&home, true)), Some(LocalSigninDetail::SetUp));
    assert_eq!(dia(&places(&home, false)), None);
    // Where every account's apps are, and only there.
    let home = scratch("dia-shared");
    let at = places(&home, true);
    std::fs::create_dir_all(at.applications.join("Dia.app")).unwrap();
    assert_eq!(dia(&at), Some(LocalSigninDetail::Installed));
    assert_eq!(Places::here(None).applications, Path::new("/Applications"));
}

/// No Keychain, whatever is added here: the module's own text names no way
/// to one, and starts no program but `tailscale`.
#[test]
fn no_keychain_is_ever_asked() {
    let code: String = include_str!("../local_signin.rs").lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    for word in ["find-generic-password", "dump-keychain", "\"security\"", "SecItem", "SecKeychain", "osascript"] {
        assert!(!code.contains(word), "{word}");
    }
    assert_eq!(code.matches("Command::new").count(), 1);
}

// ---------------------------------------------------------- an adoption

fn runner(dir: &Path) -> Runner {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    Runner { data: dir.join("data"), path: OsString::from(format!("{}:/usr/bin:/bin", bin.display())), clipboard: Clipboard::Unavailable, mcp: None }
}

fn program(dir: &Path, name: &str, script: &str) {
    crate::test_files::write_executable(&dir.join("bin").join(name), format!("#!/bin/sh\n{script}\n"));
}

fn railway_run() -> IntegrationRunSpec {
    IntegrationRunSpec {
        integration_id: "railway".into(),
        profile: "work".into(),
        program: "railway".into(),
        argv: vec!["whoami".into()],
        secret_envs: vec!["RAILWAY_API_TOKEN".into()],
        required_secret_envs: vec!["RAILWAY_API_TOKEN".into()],
        ..IntegrationRunSpec::default()
    }
}

fn vercel_run() -> IntegrationRunSpec {
    IntegrationRunSpec { integration_id: "vercel".into(), profile: "work".into(), program: "vercel".into(), prefix_args: vec!["--global-config".into(), PROFILE_DIR.into()], argv: vec!["whoami".into()], ..IntegrationRunSpec::default() }
}

async fn adopted(runner: &Runner, run: IntegrationRunSpec, source: LocalSigninSource, home: &Path) -> (bool, Vec<String>, Option<LocalSigninFault>) {
    pressed(runner, run, source, home, "").await
}

/// Held by each test whose presses have an id. [`PRESSES`] is the whole
/// process's, and one test filling it lets go of what another has ended and
/// still asks about. Async, so it may be held while a press is awaited.
static PRESSING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// With an `attempt`, the test holds [`PRESSING`].
async fn pressed(runner: &Runner, run: IntegrationRunSpec, source: LocalSigninSource, home: &Path, attempt: &str) -> (bool, Vec<String>, Option<LocalSigninFault>) {
    match adopt_from(runner, run, source, 20_000, &BTreeMap::new(), attempt, places(home, false)).await {
        IntegrationResult::LocalSigninAdopted { adopted, saved, fault, .. } => (adopted, saved, fault),
        other => panic!("{other:?}"),
    }
}

/// Nothing staged is left: in the profiles, the secrets or the records.
fn no_copies(runner: &Runner) {
    assert_eq!(under_way(&runner.data), Ok(Vec::new()));
    for kind in [PROFILES, SECRETS] {
        for integration in std::fs::read_dir(runner.data.join(DIR).join(kind)).into_iter().flatten().flatten() {
            for entry in std::fs::read_dir(integration.path()).into_iter().flatten().flatten() {
                assert!(!entry.file_name().to_string_lossy().starts_with(STAGING), "{:?}", entry.path());
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_is_sealed_only_once_its_check_passes() {
    let (dir, home) = (scratch("token"), scratch("token-home"));
    let runner = runner(&dir);
    put(&home, ".railway/config.json", &json!({ "user": { "token": "railway-example-token-01" } }).to_string());
    let file = runner.secrets_file("railway", "work").unwrap();
    // Revoked: the profile keeps what it had.
    runner.secrets_set("railway", "work", &SecretMap([("RAILWAY_API_TOKEN".to_owned(), "the-old-token-kept-001".to_owned())].into())).unwrap();
    program(&dir, "railway", "echo \"Unauthorized $RAILWAY_API_TOKEN $HOME\" >&2; exit 1");
    assert_eq!(adopted(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home).await, (false, vec![], Some(LocalSigninFault::Rejected)));
    assert_eq!(read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"], "the-old-token-kept-001");
    program(&dir, "railway", "echo 'error sending request: connection refused' >&2; exit 1");
    assert_eq!(adopted(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home).await.2, Some(LocalSigninFault::Unreachable));
    no_copies(&runner);
    // Good: the check ran with the copy, and it is the profile's now.
    program(&dir, "railway", "[ \"$RAILWAY_API_TOKEN\" = railway-example-token-01 ]");
    assert_eq!(adopted(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home).await, (true, vec!["RAILWAY_API_TOKEN".to_owned()], None));
    assert_eq!(read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"], "railway-example-token-01");
    assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
    no_copies(&runner);
    assert!(home.join(".railway/config.json").exists(), "the person's own file is left as it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_config_folder_is_moved_in_whole_with_what_its_check_renewed() {
    let (dir, home) = (scratch("config"), scratch("config-home"));
    let runner = runner(&dir);
    put(&home, ".local/share/com.vercel.cli/auth.json", "{\"token\":\"vca_exampletoken0001\"}");
    let live = runner.profile_dir("vercel", "work").unwrap();
    put(&live, "auth.json", "{\"token\":\"vca_before_0000000001\"}");
    let kept = || std::fs::read_to_string(live.join("auth.json")).unwrap();
    program(&dir, "vercel", "echo 'Error: Not authorized' >&2; exit 1");
    assert_eq!(adopted(&runner, vercel_run(), LocalSigninSource::VercelLocalConfig, &home).await.2, Some(LocalSigninFault::Rejected));
    assert!(kept().contains("vca_before"), "as it was");
    program(&dir, "vercel", "grep -q vca_exampletoken0001 \"$2/auth.json\" && echo '{\"token\":\"vca_renewed_000000001\"}' > \"$2/auth.json\"");
    assert_eq!(adopted(&runner, vercel_run(), LocalSigninSource::VercelLocalConfig, &home).await, (true, vec![], None));
    assert!(kept().contains("vca_renewed"), "{}", kept());
    assert_eq!(std::fs::metadata(&live).unwrap().mode() & 0o777, 0o700);
    no_copies(&runner);
}

/// Removed while its check ran: nothing is brought back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_removed_meanwhile_keeps_nothing() {
    let (dir, home) = (scratch("wiped"), scratch("wiped-home"));
    let runner = runner(&dir);
    put(&home, ".railway/config.json", &json!({ "user": { "token": "railway-example-token-01" } }).to_string());
    let (here, go) = (dir.join("here"), dir.join("go"));
    program(&dir, "railway", &format!(": > '{}'; while [ ! -e '{}' ]; do sleep 0.05; done", here.display(), go.display()));
    let task = tokio::spawn({
        let (runner, home) = (runner.clone(), home.clone());
        async move { adopted(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home).await }
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !here.exists() {
        assert!(std::time::Instant::now() < deadline, "the check never ran");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    note_wipe(&runner, "railway", "work");
    std::fs::write(&go, "").unwrap();
    assert_eq!(task.await.unwrap(), (false, vec![], Some(LocalSigninFault::Removed)));
    assert!(!runner.secrets_file("railway", "work").unwrap().exists());
    no_copies(&runner);
}

/// Canceled while its check runs: a new profile is given nothing and one
/// signed in already keeps what it had, however the check ends. A cancel
/// that comes before its press stops it too, one that comes after it was
/// kept says so, and none stops another press.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_press_canceled_while_it_is_checked_changes_nothing() {
    let _pressing = PRESSING.lock().await;
    for had in [false, true] {
        let (dir, home) = (scratch("cancel"), scratch("cancel-home"));
        let runner = runner(&dir);
        let file = runner.secrets_file("railway", "work").unwrap();
        if had {
            runner.secrets_set("railway", "work", &SecretMap([("RAILWAY_API_TOKEN".to_owned(), "the-old-token-kept-001".to_owned())].into())).unwrap();
        }
        let as_it_was = || read_secrets(&file).unwrap().get("RAILWAY_API_TOKEN").map(String::as_str) == had.then_some("the-old-token-kept-001");
        put(&home, ".railway/config.json", &json!({ "user": { "token": "railway-example-token-01" } }).to_string());
        let (here, go) = (dir.join("here"), dir.join("go"));
        program(&dir, "railway", &format!(": > '{}'; while [ ! -e '{}' ]; do sleep 0.05; done", here.display(), go.display()));
        let task = tokio::spawn({
            let (runner, home) = (runner.clone(), home.clone());
            async move { pressed(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home, "press-0001").await }
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !here.exists() {
            assert!(std::time::Instant::now() < deadline, "the check never ran");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let cancel = |attempt: &str| runner.answer(IntegrationOp::ProfileLocalSigninCancel { integration_id: "railway".into(), profile: "work".into(), attempt: attempt.into() });
        // Answered while the check still waits.
        assert_eq!(cancel("press-0001").await, IntegrationResult::LocalSigninCancelled { stopped: true });
        std::fs::write(&go, "").unwrap();
        assert_eq!(task.await.unwrap(), (false, vec![], Some(LocalSigninFault::Cancelled)), "{had}");
        assert!(as_it_was(), "{had}");
        // Before its press, which then runs no program.
        assert_eq!(cancel("press-0002").await, IntegrationResult::LocalSigninCancelled { stopped: true });
        std::fs::remove_file(&here).unwrap();
        assert_eq!(pressed(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home, "press-0002").await.2, Some(LocalSigninFault::Cancelled));
        assert!(!here.exists() && as_it_was());
        // The next one is its own; canceled too late, that is said.
        assert!(pressed(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home, "press-0003").await.0);
        assert_eq!(cancel("press-0003").await, IntegrationResult::LocalSigninCancelled { stopped: false });
        assert_eq!(read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"], "railway-example-token-01");
        no_copies(&runner);
    }
}

/// Canceled, and then its check fails: that is a cancel, never a sign-in
/// that expired, which the hub would write on the profile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_press_canceled_before_its_check_fails_is_a_cancel() {
    let _pressing = PRESSING.lock().await;
    for ends in ["echo 'Unauthorized' >&2; exit 1", "echo 'connection refused' >&2; exit 1", "exit 3"] {
        let (dir, home) = (scratch("cancel-fails"), scratch("cancel-fails-home"));
        let runner = runner(&dir);
        put(&home, ".railway/config.json", &json!({ "user": { "token": "railway-example-token-01" } }).to_string());
        let (here, go) = (dir.join("here"), dir.join("go"));
        program(&dir, "railway", &format!(": > '{}'; while [ ! -e '{}' ]; do sleep 0.05; done; {ends}", here.display(), go.display()));
        let task = tokio::spawn({
            let (runner, home) = (runner.clone(), home.clone());
            async move { pressed(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home, "press-0001").await }
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !here.exists() {
            assert!(std::time::Instant::now() < deadline, "the check never ran");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(cancel(&runner, "railway", "work", "press-0001"), IntegrationResult::LocalSigninCancelled { stopped: true });
        // Any number of others, canceled and done with, never push it out.
        for other in 0..PRESSES_MOST + 10 {
            cancel(&runner, "railway", "work", &format!("another-{other}"));
        }
        std::fs::write(&go, "").unwrap();
        assert_eq!(task.await.unwrap(), (false, vec![], Some(LocalSigninFault::Cancelled)), "{ends}");
        no_copies(&runner);
    }
}

/// What is known of a press is let go of oldest first, and never while the
/// press runs.
#[test]
fn a_press_still_running_is_never_forgotten() {
    let _pressing = PRESSING.blocking_lock();
    let press = |id: usize| (PathBuf::from("/a-node-of-its-own"), "railway".to_owned(), "work".to_owned(), format!("press-{id}"));
    let running = UnderWay::begin(Some(press(0)));
    settle(&press(0), Fate::Cancelled);
    for id in 1..=PRESSES_MOST * 2 {
        settle(&press(id), Fate::Kept);
    }
    assert!(running.canceled());
    assert!(presses().len() <= PRESSES_MOST + 1);
    drop(running);
    for id in 1..=PRESSES_MOST * 2 {
        settle(&press(PRESSES_MOST * 2 + id), Fate::Kept);
    }
    assert!(!presses().iter().any(|known| known.press == press(0)), "ended, it makes room");
}

/// Only the service's own word that a sign-in is over says so.
#[test]
fn a_check_that_did_not_finish_never_says_the_sign_in_is_over() {
    for (reason, fault) in [
        ("its test failed: gh: Bad credentials (HTTP 401)", LocalSigninFault::Rejected),
        ("its test failed: An error occurred (InvalidClientTokenId)", LocalSigninFault::Rejected),
        ("its test failed: An error occurred (ExpiredToken)", LocalSigninFault::Rejected),
        ("its test failed: Error: Not authorized", LocalSigninFault::Rejected),
        ("its test's JSON does not say `tokenValid` is true: it says false", LocalSigninFault::Rejected),
        ("its test failed: error connecting: connection refused", LocalSigninFault::Unreachable),
        ("its test timed out after 60s", LocalSigninFault::Unreachable),
        ("its test failed: HTTP 500: Internal Server Error", LocalSigninFault::CheckFailed),
        ("its test failed: request failed with status 503", LocalSigninFault::CheckFailed),
        ("its test failed: HTTP 429: too many requests, unauthorized for now", LocalSigninFault::CheckFailed),
        ("its test failed: HTTP 403: Forbidden", LocalSigninFault::CheckFailed),
        ("its test failed: certificate has expired", LocalSigninFault::CheckFailed),
        ("gh could not be run: Permission denied (os error 13)", LocalSigninFault::CheckFailed),
        ("its test failed", LocalSigninFault::CheckFailed),
        ("", LocalSigninFault::CheckFailed),
    ] {
        assert_eq!(fault_of(reason), fault, "{reason}");
    }
}

/// What a check said is logged without a word of the sign-in's.
#[test]
fn nothing_of_a_sign_in_is_in_the_words_logged() {
    let mut found = Found::files(vec![("auth.json", format!("{{\"token\":\"{TOKEN}\"}}").into_bytes())], None);
    found.secrets = vec![("RAILWAY_API_TOKEN", "railway-example-token-01".into())];
    found.gcloud = Some(("jane@example.com".into(), SqlValue::Text("{\"refresh_token\": \"1//refresh-example-token\"}".into())));
    let said = redacted(&format!("turned down {TOKEN}, railway-example-token-01 and 1//refresh-example-token"), &found.private_words());
    assert_eq!(said, "turned down [private], [private] and [private]");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_may_not_be_adopted_is_refused_before_anything_is_read() {
    let (dir, home) = (scratch("refused"), scratch("refused-home"));
    let runner = runner(&dir);
    put(&home, ".railway/config.json", &json!({ "user": { "token": "railway-example-token-01" } }).to_string());
    let unsupported = (false, vec![], Some(LocalSigninFault::Unsupported));
    let run = |edit: &dyn Fn(&mut IntegrationRunSpec)| {
        let mut run = railway_run();
        edit(&mut run);
        run
    };
    let typed_key = run(&|run| {
        run.integration_id = "aws".into();
        run.profile_env.insert("AWS_ACCESS_KEY_ID".into(), KEY.into());
    });
    for (what, run, source) in [
        ("another's source", railway_run(), LocalSigninSource::HerokuLocalConfig),
        ("a newer source", railway_run(), LocalSigninSource::Unknown),
        ("Dia", run(&|run| run.integration_id = "dia".into()), LocalSigninSource::DiaLocalApp),
        ("no check", run(&|run| run.argv.clear()), LocalSigninSource::RailwayLocalConfig),
        ("a call from elsewhere", run(&|run| run.proxied = true), LocalSigninSource::RailwayLocalConfig),
        ("a bad slug", run(&|run| run.profile = "../x".into()), LocalSigninSource::RailwayLocalConfig),
        ("a typed key ID", typed_key, LocalSigninSource::AwsLocalConfig),
    ] {
        assert_eq!(adopted(&runner, run, source, &home).await, unsupported, "{what}");
    }
    assert_eq!(adopted(&runner, railway_run(), LocalSigninSource::RailwayLocalConfig, &home).await.2, Some(LocalSigninFault::NotInstalled));
    let elsewhere = runner.answer(IntegrationOp::LocalSigninDetect { integration_id: "railway".into(), source: LocalSigninSource::GithubLocalConfig }).await;
    assert!(matches!(elsewhere, IntegrationResult::Refused { .. }), "{elsewhere:?}");
    no_copies(&runner);
}

/// PlanetScale's way in asks for a service token: its own sign-in stands in
/// for one, in a check and in a run, and is scrubbed from what is printed.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn planetscales_own_sign_in_stands_in_for_a_service_token() {
    let (dir, home) = (scratch("pscale"), scratch("pscale-home"));
    let runner = runner(&dir);
    put(&home, ".config/planetscale/access-token", "pscale-example-token-0001");
    let run = IntegrationRunSpec {
        integration_id: "planetscale".into(),
        profile: "work".into(),
        program: "pscale".into(),
        argv: vec!["org".into(), "list".into()],
        secret_envs: vec!["PLANETSCALE_SERVICE_TOKEN".into()],
        required_secret_envs: vec!["PLANETSCALE_SERVICE_TOKEN".into()],
        ..IntegrationRunSpec::default()
    };
    program(&dir, "pscale", "cat \"$HOME/.config/planetscale/access-token\"");
    let exec = |run: &IntegrationRunSpec| IntegrationOp::Exec { run: run.clone(), timeout_ms: 20_000, max_output_bytes: 4096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
    assert!(matches!(runner.answer(exec(&run)).await, IntegrationResult::Refused { .. }), "no sign-in yet");
    assert_eq!(adopted(&runner, run.clone(), LocalSigninSource::PlanetscaleLocalConfig, &home).await, (true, vec![], None));
    let IntegrationResult::Ran(out) = runner.answer(exec(&run)).await else { panic!("it runs") };
    assert!(out.exit_code == Some(0) && !out.stdout.contains("pscale-example-token-0001"), "{out:?}");
    // Signed in by its browser way and out again: never as what it had here.
    let browser = IntegrationRunSpec { secret_envs: vec!["PLANETSCALE_API_TOKEN".into()], required_secret_envs: vec!["PLANETSCALE_API_TOKEN".into()], ..run.clone() };
    assert!(matches!(runner.answer(exec(&browser)).await, IntegrationResult::Refused { .. }));
    // A service token's ID with no token: the CLI would refuse the pair.
    let mut typed = run;
    typed.profile_env.insert("PLANETSCALE_SERVICE_TOKEN_ID".into(), "abc".into());
    assert!(matches!(runner.answer(exec(&typed)).await, IntegrationResult::Refused { .. }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tailscale_is_adopted_by_its_own_status_alone() {
    let (dir, home) = (scratch("tail"), scratch("tail-home"));
    let runner = runner(&dir);
    let run = IntegrationRunSpec { integration_id: "tailscale".into(), profile: "this-node".into(), program: "tailscale".into(), ..IntegrationRunSpec::default() };
    let asked = dir.join("asked");
    let up = |state: &str| format!("echo \"$@\" > '{}'; echo '{{\"BackendState\":\"{state}\",\"Self\":{{\"HostName\":\"studio\"}}}}'", asked.display());
    program(&dir, "tailscale", &up("Stopped"));
    assert_eq!(adopted(&runner, run.clone(), LocalSigninSource::TailscaleLocalDaemon, &home).await.2, Some(LocalSigninFault::NotFound));
    program(&dir, "tailscale", &up("Running"));
    assert_eq!(adopted(&runner, run, LocalSigninSource::TailscaleLocalDaemon, &home).await, (true, vec![], None));
    assert_eq!(std::fs::read_to_string(&asked).unwrap().trim(), "status --json --peers=false");
    let found = runner.answer(IntegrationOp::LocalSigninDetect { integration_id: "tailscale".into(), source: LocalSigninSource::TailscaleLocalDaemon }).await;
    assert_eq!(found, IntegrationResult::LocalSigninDetected { found: true, account_hint: Some("studio".into()), detail: Some(LocalSigninDetail::Running) });
    assert!(!runner.data.join(DIR).exists(), "nothing written to look");
}

/// A copy of `found` for Railway's `work`, with what it had before if `had`.
fn half_way(name: &str, had: bool) -> (Runner, PathBuf, PathBuf) {
    let runner = runner(&scratch(name));
    let (live, file) = (runner.profile_dir("railway", "work").unwrap(), runner.secrets_file("railway", "work").unwrap());
    if had {
        put(&live, "auth.json", "before");
        runner.secrets_set("railway", "work", &SecretMap([("RAILWAY_API_TOKEN".to_owned(), "the-old-token-kept-001".to_owned()), ("OTHER".to_owned(), "another-value-kept".to_owned())].into())).unwrap();
    }
    (runner, live, file)
}

fn both_kinds() -> Found {
    let mut found = Found::secrets(vec![("RAILWAY_API_TOKEN", "railway-example-token-01".into())], None);
    found.files = vec![("auth.json", b"after".to_vec())];
    found
}

/// The node stopped dead at each step of a swap: at its next start the
/// profile is whole, as it was before or as it is after, never between.
#[test]
fn a_crash_at_any_step_leaves_the_profile_whole() {
    for had in [false, true] {
        for stop in [Step::SecretsSaved, Step::Recorded, Step::FolderSetAside, Step::CopyMovedIn, Step::SecretsWritten, Step::Done] {
            let (runner, live, file) = half_way("crash", had);
            let mut staged = std::mem::ManuallyDrop::new(Staged::make(&runner, "railway", &both_kinds()).unwrap());
            let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|step| assert!(step != stop, "stopped"))));
            assert!(crashed.is_err(), "{stop:?}");
            assert_eq!(sweep(&runner.data), 1, "{had} {stop:?}");
            let kept = read_secrets(&file).unwrap();
            let folder = std::fs::read_to_string(live.join("auth.json")).ok();
            if stop == Step::Done {
                assert_eq!((folder.as_deref(), kept["RAILWAY_API_TOKEN"].as_str(), kept.contains_key("OTHER")), (Some("after"), "railway-example-token-01", had), "{had} {stop:?}");
            } else {
                assert_eq!((folder.as_deref(), kept.get("RAILWAY_API_TOKEN").map(String::as_str), kept.contains_key("OTHER")), (had.then_some("before"), had.then_some("the-old-token-kept-001"), had), "{had} {stop:?}");
                assert_eq!(live.exists(), had, "{had} {stop:?}");
            }
            no_copies(&runner);
            assert_eq!(sweep(&runner.data), 0);
        }
    }
}

/// Stopped again while it is being put back: the start after that finishes.
#[test]
fn putting_a_profile_back_may_itself_be_cut_short() {
    let (runner, live, file) = half_way("crash-twice", true);
    let mut staged = std::mem::ManuallyDrop::new(Staged::make(&runner, "railway", &both_kinds()).unwrap());
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|step| assert!(step != Step::SecretsWritten))));
    std::fs::rename(&live, staged.at.join(AFTER)).unwrap();
    assert_eq!(sweep(&runner.data), 1);
    assert_eq!((std::fs::read_to_string(live.join("auth.json")).unwrap().as_str(), read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"].as_str()), ("before", "the-old-token-kept-001"));
    no_copies(&runner);
}

/// This thread without the two capabilities that let root into what a file's
/// mode shuts it out of, until dropped: another test may run on it next.
#[cfg(target_os = "linux")]
struct HeldToModes([u32; 6]);

#[cfg(target_os = "linux")]
impl HeldToModes {
    /// `_LINUX_CAPABILITY_VERSION_3` (linux/capability.h), and the caller.
    const HEAD: [u32; 2] = [0x2008_0522, 0];
    /// `CAP_DAC_OVERRIDE` and `CAP_DAC_READ_SEARCH`.
    const PAST_MODES: u32 = 1 << 1 | 1 << 2;

    fn new() -> Self {
        // Effective, permitted and inheritable, in two halves.
        let (mut head, mut had) = (Self::HEAD, [0u32; 6]);
        // SAFETY: capget(2) of this thread alone, filling in the sets.
        assert_eq!(unsafe { libc::syscall(libc::SYS_capget, head.as_mut_ptr(), had.as_mut_ptr()) }, 0, "{}", std::io::Error::last_os_error());
        let mut held = had;
        // Out of the effective set alone: what is still permitted may be taken up again.
        held[0] &= !Self::PAST_MODES;
        Self::set(&held).unwrap();
        Self(had)
    }

    fn set(sets: &[u32; 6]) -> std::io::Result<()> {
        // SAFETY: capset(2) of this thread alone, reading the two.
        match unsafe { libc::syscall(libc::SYS_capset, Self::HEAD.as_ptr(), sets.as_ptr()) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for HeldToModes {
    fn drop(&mut self) {
        let back = Self::set(&self.0);
        // Never a second panic, which would hide the first.
        if !std::thread::panicking() {
            back.unwrap();
        }
    }
}

/// A folder a run shut its owner out of (`chmod 000`) goes with what an
/// adoption keeps, as it is cleared and as the profile is put back, and what a
/// link in it leads to stays. Root is held to a folder's mode as anyone is, on
/// Linux ([`HeldToModes`]); elsewhere nothing is shut to root and this fails, so
/// run it as another user.
#[test]
fn what_an_adoption_keeps_goes_with_a_folder_a_run_made_unreadable() {
    #[cfg(target_os = "linux")]
    let _held = HeldToModes::new();
    let set_mode = |folder: &Path, mode| std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    let outside = scratch("adoption-shut-outside");
    put(&outside, "keep", "x");
    set_mode(&outside, 0o500);
    let shut_in = |folder: &Path| {
        let shut = folder.join("made/shut");
        put(&shut, "f", "x");
        symlink(&outside, shut.join("link")).unwrap();
        set_mode(&shut, 0o000);
        let listed = std::fs::read_dir(&shut).map(drop).map_err(|err| err.kind());
        assert_eq!(listed, Err(std::io::ErrorKind::PermissionDenied), "the premise: chmod 000 shuts this user out. Root it does on Linux alone: elsewhere, run this as another user");
    };

    // Done but for the cleaning: what was before goes.
    let (runner, live, _, at) = cut_short("shut-before", Step::Done);
    shut_in(&at.join(BEFORE));
    assert_eq!(sweep(&runner.data), 1, "what was before is cleared");
    assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "after");
    no_copies(&runner);

    // Put back: the copy is set aside, and then cleared.
    let (runner, live, _, at) = cut_short("shut-copy", Step::SecretsWritten);
    shut_in(&live);
    let mut record = Record::read(&at).unwrap().unwrap();
    restore(&runner, &at, &mut record).unwrap();
    assert!(at.join(AFTER).join("made/shut").is_dir(), "the premise: the copy is set aside with it");
    clear(&runner, &at, Some(&record)).unwrap();
    assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "before");
    no_copies(&runner);

    // Put back where one set aside earlier is in the way.
    let (runner, live, _, at) = cut_short("shut-after", Step::SecretsWritten);
    shut_in(&at.join(AFTER));
    let record = Record::read(&at).unwrap().unwrap();
    put_back(&runner, &at, &record).unwrap();
    assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "before");
    assert!(!at.join(AFTER).join("made").exists(), "the earlier one is gone");
    assert_eq!(sweep(&runner.data), 1);
    no_copies(&runner);

    assert!(outside.join("keep").exists(), "a link's target stays");
    assert_eq!(std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777, 0o500, "and is not opened up");
    set_mode(&outside, 0o700);
}

/// Put back, with the cleaning after it cut short: what the person does with
/// the profile from then on is theirs, and no later start undoes it.
#[test]
fn a_profile_put_back_is_not_put_back_again() {
    for had in [false, true] {
        let (runner, live, file) = half_way("put-back-once", had);
        let mut staged = std::mem::ManuallyDrop::new(Staged::make(&runner, "railway", &both_kinds()).unwrap());
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|step| assert!(step != Step::SecretsWritten))));
        let at = staged.at.clone();
        let mut record = Record::read(&at).unwrap().unwrap();
        restore(&runner, &at, &mut record).unwrap();
        assert_eq!(live.exists(), had);
        let _ = std::fs::remove_file(at.join(BEFORE_SECRETS));
        put(&live, "auth.json", "since");
        runner.secrets_set("railway", "work", &SecretMap([("RAILWAY_API_TOKEN".to_owned(), "a-token-saved-since-01".to_owned())].into())).unwrap();
        assert_eq!(sweep(&runner.data), 1, "{had}");
        assert_eq!((std::fs::read_to_string(live.join("auth.json")).unwrap().as_str(), read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"].as_str()), ("since", "a-token-saved-since-01"), "{had}");
        no_copies(&runner);
    }
}

/// One that fails while the node runs is put back there and then.
#[test]
fn a_swap_that_fails_is_undone_at_once() {
    let (runner, live, file) = half_way("swap-fails", true);
    let mut staged = Staged::make(&runner, "railway", &both_kinds()).unwrap();
    // The copy gone from under it, once the profile's own is set aside.
    let copy = runner.profile_dir("railway", &staged.slug).unwrap();
    assert_eq!(staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|step| if step == Step::FolderSetAside { std::fs::remove_dir_all(&copy).unwrap() }), Err(()));
    drop(staged);
    assert_eq!((std::fs::read_to_string(live.join("auth.json")).unwrap().as_str(), read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"].as_str()), ("before", "the-old-token-kept-001"));
    no_copies(&runner);
}

/// Removed before it could be put right: a later start brings none of it
/// back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_removed_after_a_crash_is_never_put_back() {
    let (runner, live, file) = half_way("crash-removed", true);
    let mut staged = std::mem::ManuallyDrop::new(Staged::make(&runner, "railway", &both_kinds()).unwrap());
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|step| assert!(step != Step::FolderSetAside))));
    let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "railway".into(), profile: "work".into() }).await;
    assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_secrets: true, .. }), "{wiped:?}");
    assert_eq!(sweep(&runner.data), 0);
    assert!(!live.exists() && !file.exists());
    no_copies(&runner);
}

/// A swap stopped at `step`, its record and what was before still there.
fn cut_short(name: &str, stop: Step) -> (Runner, PathBuf, PathBuf, PathBuf) {
    let (runner, live, file) = half_way(name, true);
    let mut staged = std::mem::ManuallyDrop::new(Staged::make(&runner, "railway", &both_kinds()).unwrap());
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|step| assert!(step != stop))));
    let at = staged.at.clone();
    (runner, live, file, at)
}

/// An adoption of `profile` a crash cut short, for the tests of what else
/// signs it in: its folder. Put back, the profile is as it is now.
pub(in super::super) fn left_open(runner: &Runner, integration: &str, profile: &str) -> PathBuf {
    let found = Found::secrets(vec![("AN_ADOPTED_KEY", "an-adopted-value-01".into())], None);
    let mut staged = std::mem::ManuallyDrop::new(Staged::make(runner, integration, &found).unwrap());
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| staged.keep(profile, &[], &|step| assert!(step != Step::SecretsWritten))));
    assert!(staged.record.is_open());
    staged.at.clone()
}

async fn removed(runner: &Runner) -> IntegrationResult {
    runner.answer(IntegrationOp::ProfileWipe { integration_id: "railway".into(), profile: "work".into() }).await
}

/// Removed while what a crash left of it cannot be cleared: it is said, and
/// no start after ever brings the sign-in back, however often it fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_profile_stays_removed_where_the_cleaning_fails() {
    let (runner, live, file, at) = cut_short("bar-clear", Step::FolderSetAside);
    // The first thing cleared is no folder: nothing after it goes.
    let copy = runner.profile_dir("railway", &Record::read(&at).unwrap().unwrap().copy).unwrap();
    std::fs::remove_dir_all(&copy).unwrap();
    std::fs::write(&copy, "").unwrap();
    let said = removed(&runner).await;
    assert!(matches!(&said, IntegrationResult::ProfileWiped { left: Some(left), .. } if left.contains("never used again") && !left.contains(runner.data.to_str().unwrap())), "{said:?}");
    assert!(at.join(BEFORE).join("auth.json").exists() && at.join(BEFORE_SECRETS).exists(), "what was before is still there");
    for _ in 0..2 {
        assert_eq!(sweep(&runner.data), 0);
        assert!(!live.exists() && !file.exists());
    }
    std::fs::remove_file(&copy).unwrap();
    assert_eq!(sweep(&runner.data), 1);
    assert!(!live.exists() && !file.exists());
    no_copies(&runner);
}

/// A record that cannot be read as the profile is removed, and can at a
/// later start: it is still never put back. Another profile's is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_that_reads_again_later_brings_no_removed_profile_back() {
    for removed_too in [true, false] {
        let (runner, live, file, at) = cut_short("bar-unread", Step::CopyMovedIn);
        let record = std::fs::read(at.join(RECORD)).unwrap();
        std::fs::write(at.join(RECORD), "{").unwrap();
        let profile = if removed_too { "work" } else { "other" };
        let said = runner.answer(IntegrationOp::ProfileWipe { integration_id: "railway".into(), profile: profile.into() }).await;
        // Removed, and that something may be left of it is said: never a
        // refusal, which a new profile of that name would wait on for good.
        assert!(matches!(&said, IntegrationResult::ProfileWiped { left: Some(left), .. } if left.contains("may be left") && !left.contains(runner.data.to_str().unwrap())), "{said:?}");
        assert_eq!((live.exists(), file.exists()), (!removed_too, !removed_too));
        assert!(at.join(BEFORE).join("auth.json").exists(), "it may be another's: it is left");
        assert_eq!(sweep(&runner.data), 0, "it still does not read");
        std::fs::write(at.join(RECORD), record).unwrap();
        assert_eq!(sweep(&runner.data), 1);
        assert_eq!((live.exists(), file.exists()), (!removed_too, !removed_too));
        if !removed_too {
            assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "before");
        }
        no_copies(&runner);
    }
}

/// Where not even that can be said, nothing of the profile is touched: a
/// start after would bring back what was removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_whose_return_cannot_be_ruled_out_is_not_removed() {
    let (runner, live, file, at) = cut_short("bar-refused", Step::SecretsWritten);
    // Neither the mark nor the record's going: what holds them is no folder.
    let aside = at.with_extension("aside");
    std::fs::rename(&at, &aside).unwrap();
    std::fs::write(&at, "").unwrap();
    let said = removed(&runner).await;
    assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("was not removed")), "{said:?}");
    assert!(live.exists() && file.exists());
    std::fs::remove_file(&at).unwrap();
    std::fs::rename(&aside, &at).unwrap();
    assert!(matches!(removed(&runner).await, IntegrationResult::ProfileWiped { .. }));
    assert_eq!(sweep(&runner.data), 0);
    assert!(!live.exists() && !file.exists());
    no_copies(&runner);
}

/// A record that names no copy of ours is no order to remove one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_naming_another_profile_as_its_copy_removes_none() {
    let (runner, live, _, at) = cut_short("bar-copy", Step::CopyMovedIn);
    let other = runner.profile_dir("railway", "other").unwrap();
    put(&other, "auth.json", "mine");
    let record = Record { copy: "other".into(), ..Record::read(&at).unwrap().unwrap() };
    record.write(&at).unwrap();
    assert!(matches!(removed(&runner).await, IntegrationResult::ProfileWiped { left: Some(_), .. }));
    assert_eq!(sweep(&runner.data), 0);
    assert!(other.join("auth.json").exists() && !live.exists());
}

/// A profile that could not be put back, then signed in another way: the
/// new sign-in is what every later start finds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_signed_in_another_way_is_never_put_back_over_it() {
    for mended in [true, false] {
        let (runner, live, file, at) = cut_short("closed", Step::CopyMovedIn);
        if !mended {
            // What was before cannot be read: it cannot be put back.
            std::fs::write(at.join(BEFORE_SECRETS), "{").unwrap();
        }
        let secrets = SecretMap([("RAILWAY_API_TOKEN".to_owned(), "a-token-saved-since-01".to_owned())].into());
        let said = runner.answer(IntegrationOp::ProfileSecretSet { integration_id: "railway".into(), profile: "work".into(), secrets, forge_hosts: Vec::new() }).await;
        assert!(matches!(said, IntegrationResult::SecretsSaved { .. }), "{said:?}");
        assert_eq!(sweep(&runner.data), 0, "closed already");
        assert_eq!(read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"], "a-token-saved-since-01");
        assert!(live.exists());
        no_copies(&runner);
    }
    // One that only looks closes nothing, and nor does another integration's.
    let (runner, _, _, at) = cut_short("closed-not", Step::CopyMovedIn);
    runner.answer(IntegrationOp::ProfileSecretsStatus { integration_id: "railway".into(), profile: "work".into() }).await;
    runner.answer(IntegrationOp::ProfileSecretClear { integration_id: "gitlab".into(), profile: "work".into(), keys: Vec::new() }).await;
    assert!(Record::read(&at).unwrap().unwrap().is_open());
    // Kept from an app by the integration of that app alone, whose sign-in
    // is never adopted: it has nothing to close.
    assert!(!adoptable(super::super::local_import::FLIGHTY_ID) && adoptable("railway"));
}

/// The orders that change how a profile signs in, by name.
fn changes(dir: &Path) -> Vec<(&'static str, IntegrationOp)> {
    // A sign-in that keeps something in the profile's folder.
    program(dir, "railway", "echo in > \"$1/signed-in\"");
    let step = |step| IntegrationOp::OwnerStep { run: IntegrationRunSpec { prefix_args: vec![PROFILE_DIR.into()], ..railway_run() }, step, timeout_ms: 20_000, code: None };
    let of = || ("railway".to_owned(), "work".to_owned());
    let secrets = SecretMap([("RAILWAY_API_TOKEN".to_owned(), "a-token-saved-since-01".to_owned())].into());
    let ((set_id, set), (clear_id, clear)) = (of(), of());
    vec![
        ("set", IntegrationOp::ProfileSecretSet { integration_id: set_id, profile: set, secrets, forge_hosts: Vec::new() }),
        ("clear", IntegrationOp::ProfileSecretClear { integration_id: clear_id, profile: clear, keys: vec!["OTHER".into()] }),
        ("sign-in", step(OwnerStep::Login)),
        ("sign-out", step(OwnerStep::Logout)),
        ("sign-in, live", IntegrationOp::OwnerStepStart { session_id: format!("adopt_{}", uuid::Uuid::new_v4().simple()), run: IntegrationRunSpec { prefix_args: vec![PROFILE_DIR.into()], ..railway_run() }, step: OwnerStep::Login, timeout_ms: 20_000, stdin_pipe: false }),
    ]
}

/// Waits for `order` a moment: it is in line for the profile's turn by then,
/// and has not ended.
async fn queued(order: &mut (impl std::future::Future<Output = IntegrationResult> + Unpin)) {
    assert!(tokio::time::timeout(Duration::from_millis(50), order).await.is_err(), "it waits its turn");
}

/// A removal and a change of one profile, each waiting for its turn: what is
/// left open is closed in the change's own turn, so whichever goes first the
/// removed profile is never made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_removed_beside_a_change_of_it_is_never_made_again() {
    for change in 0..5 {
        for removal_first in [true, false] {
            let (runner, live, file, _) = cut_short("one-turn", Step::CopyMovedIn);
            let (name, op) = changes(runner.data.parent().unwrap()).swap_remove(change);
            let turn = runner.profile_lock("railway", "work").lock_owned().await;
            let (mut changing, mut removing) = (Box::pin(runner.answer(op)), Box::pin(removed(&runner)));
            if removal_first {
                // The order came before the removal was counted, and gets its
                // turn after it.
                queued(&mut removing).await;
                queued(&mut changing).await;
            } else {
                queued(&mut changing).await;
                queued(&mut removing).await;
            }
            drop(turn);
            let (changed, wiped) = tokio::join!(changing, removing);
            assert!(matches!(wiped, IntegrationResult::ProfileWiped { .. }), "{name}, {removal_first}: {wiped:?}");
            if removal_first {
                assert_eq!(changed, IntegrationResult::Refused { reason: super::super::owner_step::PROFILE_REMOVED.to_owned() }, "{name}");
            }
            assert!(!live.exists() && !file.exists(), "{name}, {removal_first}: {changed:?}");
            assert_eq!(sweep(&runner.data), 0);
            no_copies(&runner);
        }
    }
}

/// Each of them closes what was left open before it changes anything: the
/// profile it changes is the one from before, and no later start undoes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_change_of_a_profile_closes_what_was_left_open_first() {
    for change in 0..5 {
        let (runner, live, file, _) = cut_short("closes-first", Step::SecretsWritten);
        let (name, op) = changes(runner.data.parent().unwrap()).swap_remove(change);
        let said = runner.answer(op).await;
        assert!(!matches!(said, IntegrationResult::Refused { .. }), "{name}: {said:?}");
        assert_eq!(sweep(&runner.data), 0, "{name}: closed already");
        // A live one has only started.
        for _ in 0..500 {
            if name != "sign-in, live" || live.join("signed-in").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "before", "{name}");
        assert_eq!(live.join("signed-in").exists(), name.starts_with("sign-"), "{name}");
        let kept = read_secrets(&file).unwrap();
        assert_eq!(kept["RAILWAY_API_TOKEN"], if name == "set" { "a-token-saved-since-01" } else { "the-old-token-kept-001" }, "{name}");
        assert_eq!(kept.contains_key("OTHER"), name != "clear", "{name}");
        no_copies(&runner);
    }
}

/// Where what is under way cannot be listed, what is there is not known: no
/// profile is removed, changed or adopted over until it can be.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_changed_while_what_is_left_open_cannot_be_listed() {
    let (runner, live, file, _) = cut_short("unlisted", Step::SecretsWritten);
    let (adoptions, aside) = (adopting(&runner.data), runner.data.join("aside"));
    let was = (std::fs::read_to_string(live.join("auth.json")).unwrap(), std::fs::read(&file).unwrap());
    std::fs::rename(&adoptions, &aside).unwrap();
    // No folder; and a link to one that is away, which reads as none.
    for link in [false, true] {
        if link {
            symlink(runner.data.join("away"), &adoptions).unwrap();
        } else {
            std::fs::write(&adoptions, "").unwrap();
        }
        assert!(under_way(&runner.data).is_err());
        let said = removed(&runner).await;
        assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("was not removed") && !reason.contains(runner.data.to_str().unwrap())), "{said:?}");
        for (name, op) in changes(runner.data.parent().unwrap()) {
            let said = runner.answer(op).await;
            assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("could not be closed")), "{name}: {said:?}");
        }
        assert_eq!(sweep(&runner.data), 0);
        assert_eq!((std::fs::read_to_string(live.join("auth.json")).unwrap(), std::fs::read(&file).unwrap()), was);
        assert!(!live.join("signed-in").exists());
        // Another integration's profile is never one of them.
        let other = runner.answer(IntegrationOp::ProfileWipe { integration_id: "gitlab".into(), profile: "work".into() }).await;
        assert!(matches!(other, IntegrationResult::ProfileWiped { .. }), "{other:?}");
        std::fs::remove_file(&adoptions).unwrap();
    }
    std::fs::rename(&aside, &adoptions).unwrap();
    // It lists again: the removal goes ahead, and no start undoes it.
    assert!(matches!(removed(&runner).await, IntegrationResult::ProfileWiped { .. }));
    assert_eq!(sweep(&runner.data), 0);
    assert!(!live.exists() && !file.exists());
    no_copies(&runner);
}

/// An adoption's record that does not read may be of the profile another is
/// put in the place of: it is never put back over it later.
#[test]
fn an_adoption_is_not_undone_by_one_whose_record_reads_again_later() {
    let (runner, live, file, at) = cut_short("bar-swap", Step::CopyMovedIn);
    let record = std::fs::read(at.join(RECORD)).unwrap();
    std::fs::write(at.join(RECORD), "{").unwrap();
    let mut staged = Staged::make(&runner, "railway", &both_kinds()).unwrap();
    assert!(staged.keep("work", &["RAILWAY_API_TOKEN".into()], &|_| ()).is_ok());
    drop(staged);
    std::fs::write(at.join(RECORD), record).unwrap();
    assert_eq!(sweep(&runner.data), 1);
    assert_eq!((std::fs::read_to_string(live.join("auth.json")).unwrap().as_str(), read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"].as_str()), ("after", "railway-example-token-01"));
    no_copies(&runner);
}

/// Secrets the swap never came to are not written as it is undone, so a
/// disk too full to keep the copy is not too full to put things right.
#[test]
fn secrets_that_never_changed_are_not_written_back() {
    let (runner, live, file, _) = cut_short("unwritten", Step::CopyMovedIn);
    let before = std::fs::metadata(&file).unwrap();
    assert_eq!(sweep(&runner.data), 1);
    let after = std::fs::metadata(&file).unwrap();
    assert_eq!((before.ino(), before.mtime_nsec()), (after.ino(), after.mtime_nsec()), "the very file it was");
    assert_eq!(std::fs::read_to_string(live.join("auth.json")).unwrap(), "before");
}

/// A slug of the very kind a copy is given is a person's own to choose: only
/// a record says which is a copy.
#[test]
fn a_persons_own_profile_named_like_a_copy_is_left_alone() {
    let runner = runner(&scratch("sweep"));
    let own = "adopt-0123456789abcdef0123456789abcdef";
    assert!(is_staging(own));
    let (live, file) = (runner.profile_dir("railway", own).unwrap(), runner.secrets_file("railway", own).unwrap());
    put(&live, "auth.json", "mine");
    runner.secrets_set("railway", own, &SecretMap([("RAILWAY_API_TOKEN".to_owned(), "my-own-token-kept-001".to_owned())].into())).unwrap();
    // Beside one a crash did leave, and a read's.
    std::mem::forget(Staged::make(&runner, "railway", &both_kinds()).unwrap());
    std::mem::forget(Scratch::make(&adopting(&runner.data)).unwrap());
    assert_eq!(sweep(&runner.data), 2);
    assert_eq!((std::fs::read_to_string(live.join("auth.json")).unwrap().as_str(), read_secrets(&file).unwrap()["RAILWAY_API_TOKEN"].as_str()), ("mine", "my-own-token-kept-001"));
    assert_eq!(std::fs::read_dir(live.parent().unwrap()).unwrap().count(), 1);
    assert_eq!(sweep(&runner.data), 0);
}

// --------------------------------------------- a sign-in this machine shares

/// A profile's `gcloud`: `script` run with its folder as `$CLOUDSDK_CONFIG`,
/// each run of it said in `ran`.
fn gcloud_program(dir: &Path, script: &str) {
    program(dir, "gcloud", &format!("echo \"$*\" >> '{}'\n{script}", dir.join("ran").display()));
}

fn gcloud_run(argv: &[&str]) -> IntegrationRunSpec {
    IntegrationRunSpec { integration_id: "gcp".into(), profile: "work".into(), program: "gcloud".into(), argv: argv.iter().map(|word| (*word).to_owned()).collect(), profile_env: [("CLOUDSDK_CONFIG".to_owned(), PROFILE_DIR.to_owned())].into(), ..IntegrationRunSpec::default() }
}

fn gcloud_ran(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("ran")).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// `gcp/work` signed in with this machine's own gcloud sign-in.
async fn shares_gcloud(name: &str) -> (PathBuf, Runner, PathBuf) {
    let (dir, home) = (scratch(name), gcloud_home(&format!("{name}-home"), GCLOUD, "authorized_user"));
    let runner = runner(&dir);
    gcloud_program(&dir, "exit 0");
    assert_eq!(adopted(&runner, gcloud_run(&["projects", "list"]), LocalSigninSource::GcpLocalConfig, &home).await, (true, vec![], None));
    let live = runner.profile_dir("gcp", "work").unwrap();
    assert_eq!(std::fs::metadata(live.join(SHARED)).unwrap().mode() & 0o777, 0o600);
    assert!(home.join(".config/gcloud/credentials.db").exists());
    std::fs::remove_file(dir.join("ran")).unwrap();
    (dir, runner, live)
}

/// This machine's person's home, for what this test's thread asks: let go of
/// with the test.
struct ThisMachine;

impl ThisMachine {
    fn at(home: &Path) -> ThisMachine {
        crate::harness_tools::TEST_REAL_HOME.with(|at| *at.borrow_mut() = Some(home.to_path_buf()));
        ThisMachine
    }
}

impl Drop for ThisMachine {
    fn drop(&mut self) {
        crate::harness_tools::TEST_REAL_HOME.with(|at| *at.borrow_mut() = None);
    }
}

/// `gcp/work` signed in on its own as `signed_in`, never adopted; its gcloud
/// says `revoked` whatever it is run for.
fn own_gcloud(name: &str, signed_in: &[&str]) -> (PathBuf, Runner, PathBuf) {
    let dir = scratch(name);
    let runner = runner(&dir);
    gcloud_program(&dir, "echo revoked");
    let live = runner.profile_dir("gcp", "work").unwrap();
    std::fs::create_dir_all(&live).unwrap();
    for account in signed_in {
        gcloud_signs_in(&live, account, "1//her-own");
    }
    std::fs::set_permissions(live.join("credentials.db"), std::fs::Permissions::from_mode(0o600)).unwrap();
    (dir, runner, live)
}

/// Signs `gcp/work` out, as one step or as a live session: what it said.
async fn signs_out(runner: &Runner, live: bool) -> String {
    if live {
        let session = format!("out_{}", uuid::Uuid::new_v4().simple());
        let started = runner.answer(IntegrationOp::OwnerStepStart { session_id: session.clone(), run: gcloud_run(&["auth", "revoke", "--all"]), step: OwnerStep::Logout, timeout_ms: 20_000, stdin_pipe: false }).await;
        assert!(matches!(started, IntegrationResult::OwnerStepStarted { .. }), "{started:?}");
        let (state, code, said) = ended(runner, &session).await;
        assert_eq!((state, code), (pill_proto::integrations_exec::OwnerStepSessionState::Done, Some(0)));
        said.trim().to_owned()
    } else {
        match runner.answer(gcloud_step(OwnerStep::Logout)).await {
            IntegrationResult::Ran(out) => {
                assert_eq!(out.exit_code, Some(0));
                out.stdout.trim().to_owned()
            }
            other => panic!("{other:?}"),
        }
    }
}

/// What gcloud's own sign-in leaves in a profile: `account` signed in.
fn gcloud_signs_in(live: &Path, account: &str, token: &str) {
    let conn = credentials(live, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_CREATE).unwrap();
    conn.execute_batch("CREATE TABLE IF NOT EXISTS \"credentials\" (account_id TEXT PRIMARY KEY, value BLOB)").unwrap();
    conn.execute("REPLACE INTO credentials VALUES (?1, ?2)", [account, &json!({ "type": "authorized_user", "refresh_token": token }).to_string()]).unwrap();
}

fn accounts(live: &Path) -> Vec<String> {
    let conn = credentials(live, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    conn.prepare("SELECT account_id FROM credentials ORDER BY 1").unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn gcloud_step(step: OwnerStep) -> IntegrationOp {
    let argv: &[&str] = if step == OwnerStep::Logout { &["auth", "revoke", "--all"] } else { &["auth", "login"] };
    IntegrationOp::OwnerStep { run: gcloud_run(argv), step, timeout_ms: 20_000, code: None }
}

/// Reads a live session to its end: how it ended, and what it said.
async fn ended(runner: &Runner, session: &str) -> (pill_proto::integrations_exec::OwnerStepSessionState, Option<i32>, String) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let (mut after, mut text) = (0, String::new());
    loop {
        assert!(std::time::Instant::now() < deadline, "it never ended: {text}");
        match runner.answer(IntegrationOp::OwnerStepPoll { session_id: session.into(), after_seq: after, wait_ms: 1_000 }).await {
            IntegrationResult::OwnerStepEvents { state, seq, chunks, exit_code, .. } => {
                after = seq;
                chunks.iter().for_each(|chunk| text.push_str(&chunk.text));
                if state.is_terminal() {
                    return (state, exit_code, text);
                }
            }
            other => panic!("{other:?}"),
        }
    }
}

/// One token for the profile and for this machine's own gcloud: signed out,
/// the profile's copy goes and `gcloud auth revoke`, which would end it for
/// both, is never run, whether as one step or as a live session. A profile
/// with a sign-in of its own is signed out by gcloud, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_sharing_this_machines_gcloud_is_signed_out_without_revoking_it() {
    let (dir, runner, live) = shares_gcloud("shared-out").await;
    runner.secrets_set("gcp", "work", &SecretMap([("A_KEPT_SECRET".to_owned(), "a-kept-secret-0001".to_owned())].into())).unwrap();
    match runner.answer(gcloud_step(OwnerStep::Logout)).await {
        IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.as_str()), (Some(0), SHARED_REMOVED)),
        other => panic!("{other:?}"),
    }
    assert_eq!(gcloud_ran(&dir), Vec::<String>::new(), "no program is run");
    assert!(!live.exists() && !runner.secrets_file("gcp", "work").unwrap().exists());

    // A live session of it, the same.
    let (dir, runner, live) = shares_gcloud("shared-out-live").await;
    let session = format!("shared_{}", uuid::Uuid::new_v4().simple());
    let started = runner.answer(IntegrationOp::OwnerStepStart { session_id: session.clone(), run: gcloud_run(&["auth", "revoke", "--all"]), step: OwnerStep::Logout, timeout_ms: 20_000, stdin_pipe: false }).await;
    assert!(matches!(started, IntegrationResult::OwnerStepStarted { .. }), "{started:?}");
    let (state, code, said) = ended(&runner, &session).await;
    assert_eq!((state, code, said.trim()), (pill_proto::integrations_exec::OwnerStepSessionState::Done, Some(0), SHARED_REMOVED.trim()));
    assert!(gcloud_ran(&dir).is_empty() && !live.exists());

    // Never adopted, on a machine with no gcloud sign-in of its own.
    let _machine = ThisMachine::at(&scratch("own-out-home"));
    let (dir, runner, live) = own_gcloud("own-out", &["jane@example.com"]);
    assert_eq!(signs_out(&runner, false).await, "revoked");
    assert_eq!(gcloud_ran(&dir), ["auth revoke --all"]);
    assert!(live.exists());
}

/// Signed in on its own, never adopted, as an account this machine's gcloud
/// has too: `--all` would end that one as well, so Pill's copy goes and
/// nothing is run. However the account is written, whichever of this machine's
/// it is, and whoever else is signed in to the profile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_signed_in_on_its_own_as_this_machines_account_is_never_revoked() {
    let home = gcloud_home("same-home", GCLOUD, "authorized_user");
    let _machine = ThisMachine::at(&home);
    let database = home.join(".config/gcloud/credentials.db");
    let before = std::fs::read(&database).unwrap();
    for live_one in [false, true] {
        for (signed_in, said) in [
            (&["jane@example.com"][..], SAME_ACCOUNT_REMOVED),
            (&["Jane@Example.com"], SAME_ACCOUNT_REMOVED),
            (&["other@example.com"], SAME_ACCOUNT_REMOVED),
            (&["jane@example.com", "other@example.com"], SAME_ACCOUNT_REMOVED),
            (&["new@example.com", "JANE@example.com"], SAME_ACCOUNT_AND_OTHERS_REMOVED),
        ] {
            let (dir, runner, live) = own_gcloud("same", signed_in);
            runner.secrets_set("gcp", "work", &SecretMap([("A_KEPT_SECRET".to_owned(), "a-kept-secret-0001".to_owned())].into())).unwrap();
            assert_eq!(signs_out(&runner, live_one).await, said.trim(), "{signed_in:?}, {live_one}");
            assert_eq!(gcloud_ran(&dir), Vec::<String>::new(), "{signed_in:?}, {live_one}: no program is run");
            assert!(!live.exists() && !runner.secrets_file("gcp", "work").unwrap().exists(), "{signed_in:?}, {live_one}");
            no_copies(&runner);
        }
    }
    assert_eq!(std::fs::read(&database).unwrap(), before, "this machine's own is as it was");
}

/// None of its accounts are this machine's: signed out by gcloud, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_with_no_account_of_this_machines_is_revoked() {
    let empty = gcloud_home("none-home", GCLOUD, "authorized_user");
    rusqlite::Connection::open(empty.join(".config/gcloud/credentials.db")).unwrap().execute("DELETE FROM credentials", []).unwrap();
    // A config folder kept elsewhere, with no gcloud in it.
    let linked = scratch("linked-home");
    std::fs::create_dir(linked.join("dotfiles")).unwrap();
    symlink("dotfiles", linked.join(".config")).unwrap();
    for home in [gcloud_home("differs-home", GCLOUD, "authorized_user"), empty, linked, scratch("no-gcloud-home")] {
        let _machine = ThisMachine::at(&home);
        for live_one in [false, true] {
            let (dir, runner, live) = own_gcloud("differs", &["new@example.com", "jane@example.org"]);
            assert_eq!(signs_out(&runner, live_one).await, "revoked", "{home:?}, {live_one}");
            assert_eq!(gcloud_ran(&dir), ["auth revoke --all"], "{home:?}, {live_one}");
            assert!(live.exists());
            no_copies(&runner);
        }
    }
}

/// Which accounts this machine's gcloud has, or the profile, cannot be read:
/// nothing is revoked, and what is said does not claim they are the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn where_this_machines_accounts_cannot_be_read_nothing_is_revoked() {
    let garbled = gcloud_home("garbled-home", GCLOUD, "authorized_user");
    std::fs::write(garbled.join(".config/gcloud/credentials.db"), "not a database at all, however long this text of it is").unwrap();
    let open = gcloud_home("open-home", GCLOUD, "authorized_user");
    std::fs::set_permissions(open.join(".config/gcloud/credentials.db"), std::fs::Permissions::from_mode(0o666)).unwrap();
    // On a disk that is away, and may be back.
    let away = scratch("away-home");
    symlink("/nowhere/at/all", away.join(".config")).unwrap();
    for home in [garbled, open, away] {
        let _machine = ThisMachine::at(&home);
        let (dir, runner, live) = own_gcloud("unsure", &["new@example.com"]);
        assert_eq!(signs_out(&runner, false).await, UNSURE_REMOVED.trim(), "{home:?}");
        assert!(gcloud_ran(&dir).is_empty() && !live.exists(), "{home:?}");
    }
    // The profile's own: only where this machine has an account to lose.
    for (home, said) in [(gcloud_home("whose-home", GCLOUD, "authorized_user"), UNSURE_REMOVED.trim()), (scratch("nobody-home"), "revoked")] {
        let _machine = ThisMachine::at(&home);
        let (dir, runner, live) = own_gcloud("unsure-own", &["new@example.com"]);
        std::fs::write(live.join("credentials.db"), "not a database at all, however long this text of it is").unwrap();
        assert_eq!(signs_out(&runner, false).await, said);
        assert_eq!(gcloud_ran(&dir).is_empty(), said != "revoked");
    }
}

/// A linked gcloud folder is this machine's own still, and one its own
/// variable names is read beside the home's, or with no home known.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn this_machines_accounts_are_read_where_its_gcloud_keeps_them() {
    let (dir, _runner, live) = own_gcloud("where", &["jane@example.com"]);
    let read_in = dir.join("data").join(DIR).join(SECRETS).join(ADOPTING);
    let kept = gcloud_home("where-kept", GCLOUD, "authorized_user").join(".config/gcloud");
    let home = scratch("where-home");
    assert_eq!(same_account(&places(&home, false), &live, &read_in), None);
    let named = Places { gcloud: Some(kept.clone()), ..places(&home, false) };
    let same = Some(HereOnly::SameAccount { others: false });
    assert_eq!(same_account(&named, &live, &read_in), same);
    for home in ["", "not/absolute"] {
        let homeless = |gcloud| Places { home: home.into(), gcloud, ..places(&dir, false) };
        assert_eq!(compared(homeless(Some(kept.clone())), live.clone(), read_in.clone()).await, same, "{home:?}");
        assert_eq!(compared(homeless(None), live.clone(), read_in.clone()).await, None, "{home:?}");
    }
    std::fs::create_dir(home.join(".config")).unwrap();
    symlink(&kept, home.join(".config/gcloud")).unwrap();
    assert_eq!(same_account(&places(&home, false), &live, &read_in), same);
    // Both name one folder: it is read once.
    assert_eq!(gcloud_folders(&Places { gcloud: Some(kept.clone()), ..places(&home, false) }), [Ok(kept)]);
}

/// Two folders of this machine's, one its variable names and the home's: an
/// account in either is held to, and so is a doubt about either.
#[test]
fn an_account_in_either_of_this_machines_gcloud_folders_is_its_own() {
    let (dir, _runner, live) = own_gcloud("either", &["jane@example.com", "new@example.com"]);
    let read_in = dir.join("data").join(DIR).join(SECRETS).join(ADOPTING);
    let has = |name: &str, accounts: &[&str]| {
        let home = gcloud_home(name, GCLOUD, "authorized_user");
        rusqlite::Connection::open(home.join(".config/gcloud/credentials.db")).unwrap().execute("DELETE FROM credentials", []).unwrap();
        accounts.iter().for_each(|account| gcloud_signs_in(&home.join(".config/gcloud"), account, "1//its-own"));
        home
    };
    let (jane, new, strangers, empty) = (has("either-jane", &["JANE@example.com"]), has("either-new", &["new@example.com"]), has("either-strangers", &["who@example.com"]), has("either-empty", &[]));
    let (none, garbled) = (scratch("either-none"), has("either-garbled", &[]));
    std::fs::write(garbled.join(".config/gcloud/credentials.db"), "not a database at all, however long this text of it is").unwrap();
    let (one, both) = (Some(HereOnly::SameAccount { others: true }), Some(HereOnly::SameAccount { others: false }));
    for (a, b, why) in [
        (&jane, &strangers, one),
        (&jane, &none, one),
        (&jane, &empty, one),
        (&jane, &garbled, one),
        (&jane, &new, both),
        (&strangers, &garbled, Some(HereOnly::Unsure)),
        (&none, &garbled, Some(HereOnly::Unsure)),
        (&strangers, &none, None),
        (&strangers, &empty, None),
        (&none, &empty, None),
    ] {
        for (named, home) in [(a, b), (b, a)] {
            let at = Places { gcloud: Some(named.join(".config/gcloud")), ..places(home, false) };
            assert_eq!(same_account(&at, &live, &read_in), why, "{named:?}, {home:?}");
        }
    }
}

/// Nobody signed in to the profile: its own gcloud is run, as before. Nor is
/// any other integration asked about.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_gcloud_profile_somebody_is_signed_in_to_is_asked_about() {
    let _machine = ThisMachine::at(&gcloud_home("asked-home", GCLOUD, "authorized_user"));
    let (_dir, runner, live) = own_gcloud("asked", &["jane@example.com"]);
    assert_eq!(signs_out_here(&runner, "gcp", "work").await, Ok(Some(HereOnly::SameAccount { others: false })));
    std::fs::remove_file(live.join("credentials.db")).unwrap();
    assert_eq!(signs_out_here(&runner, "gcp", "work").await, Ok(None));
    let other = runner.profile_dir("vercel", "work").unwrap();
    std::fs::create_dir_all(&other).unwrap();
    gcloud_signs_in(&other, "jane@example.com", "1//her-own");
    assert_eq!(signs_out_here(&runner, "vercel", "work").await, Ok(None));
}

/// Pill's copy of an account this machine has too cannot be removed: refused,
/// and nothing is run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_same_account_that_cannot_be_removed_is_not_revoked_either() {
    let _machine = ThisMachine::at(&gcloud_home("same-stuck-home", GCLOUD, "authorized_user"));
    let (dir, runner, live) = own_gcloud("same-stuck", &["jane@example.com"]);
    std::fs::remove_file(live.join("credentials.db")).unwrap();
    std::fs::create_dir(live.join("credentials.db")).unwrap();
    let said = runner.answer(gcloud_step(OwnerStep::Logout)).await;
    assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("could not be removed")), "{said:?}");
    assert!(gcloud_ran(&dir).is_empty() && live.exists());
}

/// The same of a live session: refused, nothing is run, and its place is given
/// back, so the same session may be asked for again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_sign_out_of_a_same_account_that_cannot_be_removed_gives_its_place_back() {
    let _machine = ThisMachine::at(&gcloud_home("same-stuck-live-home", GCLOUD, "authorized_user"));
    let (dir, runner, live) = own_gcloud("same-stuck-live", &["jane@example.com"]);
    let session = format!("stuck_{}", uuid::Uuid::new_v4().simple());
    let sign_out = async || runner.answer(IntegrationOp::OwnerStepStart { session_id: session.clone(), run: gcloud_run(&["auth", "revoke", "--all"]), step: OwnerStep::Logout, timeout_ms: 20_000, stdin_pipe: false }).await;
    std::fs::rename(live.join("credentials.db"), dir.join("aside.db")).unwrap();
    std::fs::create_dir(live.join("credentials.db")).unwrap();
    let said = sign_out().await;
    assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("could not be removed")), "{said:?}");
    assert!(gcloud_ran(&dir).is_empty() && live.exists());
    let polled = runner.answer(IntegrationOp::OwnerStepPoll { session_id: session.clone(), after_seq: 0, wait_ms: 0 }).await;
    assert!(matches!(polled, IntegrationResult::Refused { .. }), "no session is left: {polled:?}");

    std::fs::remove_dir(live.join("credentials.db")).unwrap();
    std::fs::rename(dir.join("aside.db"), live.join("credentials.db")).unwrap();
    let said = sign_out().await;
    assert!(matches!(said, IntegrationResult::OwnerStepStarted { .. }), "{said:?}");
    let (state, code, said) = ended(&runner, &session).await;
    assert_eq!((state, code, said.trim()), (pill_proto::integrations_exec::OwnerStepSessionState::Done, Some(0), SAME_ACCOUNT_REMOVED.trim()));
    assert!(gcloud_ran(&dir).is_empty() && !live.exists());
}

/// Where the mark cannot be told, or the copy not removed, nothing is run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_sign_in_that_cannot_be_removed_is_not_revoked_either() {
    let (dir, runner, live) = shares_gcloud("shared-stuck").await;
    std::fs::remove_file(live.join("credentials.db")).unwrap();
    std::fs::create_dir(live.join("credentials.db")).unwrap();
    let said = runner.answer(gcloud_step(OwnerStep::Logout)).await;
    assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("could not be removed")), "{said:?}");
    assert!(gcloud_ran(&dir).is_empty() && live.join(SHARED).exists(), "marked still");
}

/// Runs `gcp/work`'s sign-in, as one step or as a live session, to `code`.
async fn signs_in(runner: &Runner, live: bool, code: i32) {
    if live {
        let session = format!("anew_{}", uuid::Uuid::new_v4().simple());
        runner.answer(IntegrationOp::OwnerStepStart { session_id: session.clone(), run: gcloud_run(&["auth", "login"]), step: OwnerStep::Login, timeout_ms: 20_000, stdin_pipe: false }).await;
        assert_eq!(ended(runner, &session).await.1, Some(code));
    } else {
        let said = runner.answer(gcloud_step(OwnerStep::Login)).await;
        assert!(matches!(&said, IntegrationResult::Ran(out) if out.exit_code == Some(code)), "{said:?}");
    }
}

/// A `gcloud` whose sign-in leaves `signed_in` in the profile, beside what is
/// there: each an account and its token.
fn gcloud_leaves(dir: &Path, live: &Path, signed_in: &[(&str, &str)]) {
    let next = scratch("anew-next");
    std::fs::copy(live.join("credentials.db"), next.join("credentials.db")).unwrap();
    for (account, token) in signed_in {
        gcloud_signs_in(&next, account, token);
    }
    gcloud_program(dir, &format!("[ \"$2\" != login ] || cp '{}' \"$CLOUDSDK_CONFIG/credentials.db\"", next.join("credentials.db").display()));
}

/// Google ends all an account gave gcloud at once, whichever of its tokens is
/// revoked. So a profile signed in again as the account it shares, however
/// that is written, shares it still: its sign-out removes Pill's copy alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_signed_in_again_as_the_shared_account_is_never_revoked() {
    for (live_one, account) in [(false, "jane@example.com"), (true, "jane@example.com"), (false, "JANE@EXAMPLE.COM"), (true, "JANE@EXAMPLE.COM")] {
        let (dir, runner, live) = shares_gcloud("again").await;
        // Failed, or passed with nothing new there.
        for code in [1, 0] {
            gcloud_program(&dir, &format!("exit {code}"));
            signs_in(&runner, live_one, code).await;
            assert!(live.join(SHARED).exists(), "{account}, {live_one}, {code}");
        }
        gcloud_leaves(&dir, &live, &[(account, "1//a-new-one")]);
        signs_in(&runner, live_one, 0).await;
        assert!(live.join(SHARED).exists(), "{account}, {live_one}");
        assert!(accounts(&live).contains(&account.to_owned()), "it is signed in");
        std::fs::remove_file(dir.join("ran")).unwrap();
        match runner.answer(gcloud_step(OwnerStep::Logout)).await {
            IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.as_str()), (Some(0), SHARED_REMOVED)),
            other => panic!("{other:?}"),
        }
        assert!(gcloud_ran(&dir).is_empty() && !live.exists(), "{account}, {live_one}");
    }
    // One whose database is gone, or does not read, is held to share it too.
    for text in [None, Some("not a database at all, however long this text of it is")] {
        let (dir, runner, live) = shares_gcloud("again-unread").await;
        std::fs::remove_file(live.join("credentials.db")).unwrap();
        if let Some(text) = text {
            std::fs::write(live.join("credentials.db"), text).unwrap();
        }
        gcloud_program(&dir, "exit 0");
        signs_in(&runner, false, 0).await;
        assert!(live.join(SHARED).exists(), "{text:?}");
    }
}

/// Signed in as another account, a profile's sign-in is its own, and its
/// sign-out revokes it. The shared one is out of gcloud's database by then,
/// whatever became of its token and however it is written, for `--all` would
/// end it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_of_another_account_ends_what_a_profile_shares_with_this_machine() {
    let new = ("new@example.com", "1//a-new-one");
    let _machine = ThisMachine::at(&gcloud_home("anew-machine", GCLOUD, "authorized_user"));
    for live_one in [false, true] {
        for signed_in in [&[new][..], &[new, ("jane@example.com", "1//renewed")], &[new, ("Jane@Example.com", "1//renewed")]] {
            let (dir, runner, live) = shares_gcloud("anew").await;
            gcloud_leaves(&dir, &live, signed_in);
            signs_in(&runner, live_one, 0).await;
            assert!(!live.join(SHARED).exists(), "{signed_in:?}, {live_one}");
            assert_eq!(accounts(&live), ["new@example.com"], "{signed_in:?}, {live_one}");
            std::fs::remove_file(dir.join("ran")).unwrap();
            assert!(matches!(runner.answer(gcloud_step(OwnerStep::Logout)).await, IntegrationResult::Ran(_)));
            assert_eq!(gcloud_ran(&dir), ["auth revoke --all"], "{signed_in:?}, {live_one}");
        }
    }
}

/// Taken out of the database, the shared token is in none of its files, the
/// log SQLite may keep beside it included.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_token_taken_out_is_left_in_no_file() {
    for wal in [false, true] {
        let (_dir, runner, live) = shares_gcloud("token-out").await;
        let shared = shared_before(&runner, "gcp", "work", OwnerStep::Login).unwrap();
        gcloud_signs_in(&live, "new@example.com", "1//a-new-one");
        // Held open, so its log is not emptied for it as the last one closes.
        let held = credentials(&live, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
        if wal {
            held.pragma_update(None, "journal_mode", "wal").unwrap();
        }
        let held_token = || {
            std::fs::read_dir(&live).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("credentials.db")).any(|entry| {
                let bytes = std::fs::read(entry.path()).unwrap();
                bytes.windows(17).any(|part| part == b"1//refresh-jane@e")
            })
        };
        assert!(held_token(), "the premise");
        signed_in_anew(&runner, "gcp", "work", &shared);
        assert!(!live.join(SHARED).exists() && !held_token(), "wal: {wal}");
        drop(held);
    }
}

/// Another program in the middle of a read of the database: its log cannot be
/// emptied, and SQLite says so in its answer alone. The mark stays, so nothing
/// shared is ever revoked, and the next sign-in of its own empties it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_log_that_cannot_be_emptied_keeps_a_profile_marked() {
    let (_dir, runner, live) = shares_gcloud("log-busy").await;
    let shared = shared_before(&runner, "gcp", "work", OwnerStep::Login).unwrap();
    gcloud_signs_in(&live, "new@example.com", "1//a-new-one");
    let reads = credentials(&live, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    reads.pragma_update(None, "journal_mode", "wal").unwrap();
    reads.execute_batch("BEGIN; SELECT count(*) FROM credentials;").unwrap();
    signed_in_anew(&runner, "gcp", "work", &shared);
    assert!(live.join(SHARED).exists(), "its log still has the shared token");
    reads.execute_batch("COMMIT").unwrap();
    let shared = shared_before(&runner, "gcp", "work", OwnerStep::Login).unwrap();
    signed_in_anew(&runner, "gcp", "work", &shared);
    assert!(!live.join(SHARED).exists());
}

/// Waiting for another program that reads the database holds up nothing else
/// this machine does, however the profile signed in: at once, as a live
/// session, or by a sign-in's second step.
#[tokio::test]
async fn a_wait_to_empty_the_log_holds_nothing_else_up() {
    for way in ["at once", "live", "second step"] {
        let (_dir, runner, live) = shares_gcloud("log-waits").await;
        gcloud_signs_in(&live, "new@example.com", "1//a-new-one");
        let reads = credentials(&live, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
        reads.pragma_update(None, "journal_mode", "wal").unwrap();
        reads.execute_batch("BEGIN; SELECT count(*) FROM credentials;").unwrap();
        // On the one thread everything here runs on: when it last got a turn,
        // and the longest it went without one.
        let turns = std::sync::Arc::new(std::sync::Mutex::new((std::time::Instant::now(), Duration::ZERO)));
        let ticks = tokio::spawn({
            let turns = turns.clone();
            async move {
                loop {
                    {
                        let (last, longest) = &mut *turns.lock().unwrap();
                        *longest = (*longest).max(last.elapsed());
                        *last = std::time::Instant::now();
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        });
        let began = std::time::Instant::now();
        if way == "second step" {
            let run = gcloud_run(&["auth", "login", pill_proto::integrations_exec::OWNER_STEP_CODE_ARG]);
            let said = runner.answer(IntegrationOp::OwnerStep { run, step: OwnerStep::LoginComplete, timeout_ms: 20_000, code: Some(pill_proto::integrations_exec::SecretString::new("4/a-code-0001")) }).await;
            assert!(matches!(&said, IntegrationResult::Ran(out) if out.exit_code == Some(0)), "{said:?}");
        } else {
            signs_in(&runner, way == "live", 0).await;
        }
        // With the wait it is still in: this may go on before it has its turn.
        let longest = {
            let (last, longest) = *turns.lock().unwrap();
            longest.max(last.elapsed())
        };
        ticks.abort();
        assert!(began.elapsed() >= LOG_EMPTIED_WITHIN && live.join(SHARED).exists(), "the premise: it waited, {way}");
        assert!(longest < LOG_EMPTIED_WITHIN, "{way}: {longest:?}");
    }
}

/// A live sign-out refused for its session, one of that name running or as
/// many as may run, has removed nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_sign_out_refused_its_session_removes_nothing() {
    let (dir, runner, live) = shares_gcloud("no-session").await;
    let go = dir.join("go");
    program(&dir, "railway", &format!("while [ ! -e '{}' ]; do sleep 0.05; done", go.display()));
    let start = async |session: &str, profile: usize| {
        let run = IntegrationRunSpec { profile: format!("p{profile}"), ..railway_run() };
        let said = runner.answer(IntegrationOp::OwnerStepStart { session_id: session.into(), run, step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await;
        assert!(matches!(said, IntegrationResult::OwnerStepStarted { .. }), "{said:?}");
    };
    let sign_out = async |session: &str| runner.answer(IntegrationOp::OwnerStepStart { session_id: session.into(), run: gcloud_run(&["auth", "revoke", "--all"]), step: OwnerStep::Logout, timeout_ms: 20_000, stdin_pipe: false }).await;
    let whole = || live.join("credentials.db").exists() && live.join(SHARED).exists() && gcloud_ran(&dir).is_empty();
    let id = |n: usize| format!("busy_{n}_{}", uuid::Uuid::new_v4().simple());
    let first = id(0);
    start(&first, 0).await;
    let said = sign_out(&first).await;
    assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("runs already")), "{said:?}");
    assert!(whole());
    let mut ids = vec![first];
    for n in 1..pill_proto::integrations_exec::OWNER_STEP_CONCURRENT_MOST {
        ids.push(id(n));
        start(&ids[n], n).await;
    }
    let late = id(99);
    let said = sign_out(&late).await;
    assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("finish or stop one")), "{said:?}");
    assert!(whole());
    std::fs::write(&go, "").unwrap();
    for session in &ids {
        ended(&runner, session).await;
    }
    // A copy that cannot be removed gives its place back: the same session
    // may be asked for again.
    std::fs::rename(live.join("credentials.db"), dir.join("aside.db")).unwrap();
    std::fs::create_dir(live.join("credentials.db")).unwrap();
    let said = sign_out(&late).await;
    assert!(matches!(&said, IntegrationResult::Refused { reason } if reason.contains("could not be removed")), "{said:?}");
    std::fs::remove_dir(live.join("credentials.db")).unwrap();
    std::fs::rename(dir.join("aside.db"), live.join("credentials.db")).unwrap();
    let said = sign_out(&late).await;
    assert!(matches!(said, IntegrationResult::OwnerStepStarted { .. }), "{said:?}");
    assert_eq!(ended(&runner, &late).await.1, Some(0));
    assert!(!live.exists() && gcloud_ran(&dir).is_empty());
}

/// Adopted for again while a sign-in ran: the mark is the new copy's, and
/// that sign-in's end does not take it off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_that_came_after_a_sign_in_began_stays_marked() {
    let (_dir, runner, live) = shares_gcloud("mark-of-another").await;
    let before = shared_before(&runner, "gcp", "work", OwnerStep::Login).unwrap();
    let home = gcloud_home("mark-again-home", GCLOUD, "authorized_user");
    assert!(adopted(&runner, gcloud_run(&["projects", "list"]), LocalSigninSource::GcpLocalConfig, &home).await.0);
    gcloud_signs_in(&live, "new@example.com", "1//a-new-one");
    signed_in_anew(&runner, "gcp", "work", &before);
    assert!(live.join(SHARED).exists());
    assert!(shared_before(&runner, "gcp", "work", OwnerStep::Probe).is_none() && shared_before(&runner, "gcp", "other", OwnerStep::Login).is_none());
}
