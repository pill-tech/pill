//! The server each kept Git token ([`git_token_secrets`]) is for. A profile's
//! secrets are kept by its slug alone, so the next profile of that slug, or
//! one whose server was changed, would have the token sent to its own server:
//! so what each was saved for is noted beside it (`<profile>.json.hosts`), and
//! it is given to a clone, a push ([`Runner::profile_git_token`]) or a run
//! ([`Runner::forge_tokens_fit`]) for that server alone.
//!
//! A note holds for the very token it was made for, told by its SHA-256: beside
//! another, as a machine stopped halfway leaves it, that one is given to nobody.
//! A token with none is from before they were made, or saved by an older hub. It
//! is noted as its hub says that the profile's last check there passed with it,
//! and else given to nobody. No token is in the note, a log or an error.

use super::*;
use pill_proto::integrations_exec::git_token_secrets;

/// The longest note read: two tokens' servers.
const NOTE_MOST: u64 = 16 * 1024;

/// One note changed at a time, and with the secrets it is of: a run is readied
/// under no lock of its profile's.
static NOTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct KeptFor {
    /// The token's SHA-256.
    token: String,
    hosts: Vec<String>,
}

type Noted = BTreeMap<String, KeptFor>;

const AGAIN: &str = "sign in again in Settings, Integrations";

/// The other ways a server the hub names (as [`forge_host_of`] says it) may
/// have been written: with its usual port, a trailing dot, or both. Each is that
/// same server: none that compares as another is given.
///
/// [`forge_host_of`]: pill_proto::integrations::forge_host_of
pub(super) fn also_written(host: &str) -> Vec<String> {
    let dotted = host.rsplit_once(':').map_or_else(|| format!("{host}."), |(name, port)| format!("{name}.:{port}"));
    let server = pill_proto::integrations::forge_host_of(host);
    [format!("{host}:443"), dotted, format!("{host}.:443")].into_iter().filter(|other| other != host && pill_proto::integrations::forge_host_of(other) == server).collect()
}

fn noting() -> std::sync::MutexGuard<'static, ()> {
    NOTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether a note is a plain file of this user's that nobody else may read or
/// write, as its profile's secrets are held to be ([`read_secrets`]).
fn own_note(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: getuid takes nothing and cannot fail.
        let me = unsafe { libc::getuid() };
        if meta.uid() != me || meta.permissions().mode() & 0o077 != 0 {
            return false;
        }
    }
    meta.is_file() && meta.len() <= NOTE_MOST
}

fn sum(token: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(token.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Runner {
    fn hosts_note(&self, integration: &str, profile: &str) -> Result<PathBuf, String> {
        Ok(self.secrets_file(integration, profile)?.with_extension("json.hosts"))
    }

    /// None for a note that is not there; an error for one that does not read,
    /// never taken for none.
    fn noted_hosts(&self, integration: &str, profile: &str) -> Result<Noted, String> {
        let why = || format!("which server the profile's token is for could not be read: {AGAIN}");
        let note = self.hosts_note(integration, profile)?;
        match std::fs::symlink_metadata(&note) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Noted::new()),
            Ok(meta) if own_note(&meta) => {}
            _ => return Err(why()),
        }
        std::fs::read(&note).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).ok_or_else(why)
    }

    fn note_hosts(&self, integration: &str, profile: &str, noted: &Noted) -> Result<(), String> {
        if noted.is_empty() {
            return self.drop_note(integration, profile);
        }
        let note = self.hosts_note(integration, profile)?;
        let folder = note.parent().ok_or("no secrets folder")?;
        for dir in [self.data.join(DIR), self.data.join(DIR).join(SECRETS), folder.to_path_buf()] {
            private_dir(&dir)?;
        }
        let name = note.file_name().and_then(|name| name.to_str()).ok_or("no note file")?;
        let bytes = serde_json::to_vec(noted).map_err(|_| "which server the profile's token is for could not be noted".to_owned())?;
        seed_one(folder, name, &bytes, true).map_err(|why| format!("which server the profile's token is for could not be noted: {why}"))
    }

    /// The profile's note, gone with its secrets.
    pub(super) fn forget_hosts(&self, integration: &str, profile: &str) -> Result<(), String> {
        let _noting = noting();
        self.drop_note(integration, profile)
    }

    /// `write` keeps what is left of a profile's secrets, `kept`, as some are
    /// cleared: what was noted of those goes with them.
    pub(super) fn clear_forge_tokens(&self, integration: &str, profile: &str, kept: &BTreeMap<String, String>, write: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let _noting = noting();
        write()?;
        if !git_token_secrets(integration).iter().any(|name| kept.contains_key(*name)) {
            return self.drop_note(integration, profile);
        }
        // One that does not read gives none of those left to anybody.
        let Ok(mut noted) = self.noted_hosts(integration, profile) else { return Ok(()) };
        let all = noted.len();
        noted.retain(|name, _| kept.contains_key(name));
        if noted.len() == all { Ok(()) } else { self.note_hosts(integration, profile, &noted) }
    }

    fn drop_note(&self, integration: &str, profile: &str) -> Result<(), String> {
        match std::fs::remove_file(self.hosts_note(integration, profile)?) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("the note of the server the profile's token is for could not be removed: {err}")),
            _ => Ok(()),
        }
    }

    /// `write` keeps `saved` among a profile's secrets, each forge's token of
    /// them noted to be for `hosts` before it is: one that could not be noted
    /// is not kept, and one not kept leaves the note as it was. With no host (an
    /// older hub says none), what was noted of the one it replaces goes.
    pub(super) fn bind_forge_tokens(&self, integration: &str, profile: &str, saved: &BTreeMap<String, String>, hosts: &[String], write: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let tokens: Vec<(&String, &String)> = saved.iter().filter(|(name, _)| git_token_secrets(integration).contains(&name.as_str())).collect();
        if tokens.is_empty() {
            return write();
        }
        let mut hosts: Vec<String> = hosts.iter().map(|host| pill_proto::integrations::forge_host_of(host)).filter(|host| !host.is_empty()).collect();
        hosts.sort();
        hosts.dedup();
        let _noting = noting();
        // One that does not read is written over: its tokens are as from before.
        let was = self.noted_hosts(integration, profile);
        let mut noted = was.clone().unwrap_or_default();
        for (name, token) in tokens {
            if hosts.is_empty() {
                noted.remove(name);
            } else {
                noted.insert(name.clone(), KeptFor { token: sum(token), hosts: hosts.clone() });
            }
        }
        if was.as_ref() == Ok(&noted) {
            return write();
        }
        self.note_hosts(integration, profile, &noted)?;
        let written = write();
        if let (Err(_), Ok(was)) = (&written, &was) {
            // Not put back, the one still kept is given to nobody.
            let _ = self.note_hosts(integration, profile, was);
        }
        written
    }

    /// Whether `token`, kept as `name`, may go to `host`; why not, else.
    /// `checked` is what the hub says of one with no note
    /// ([`pill_proto::integrations_exec::ForgeTokenUse::checked`]). None: a hub
    /// from before says nothing, and one with no note goes as it always did.
    pub(super) fn token_goes_to(&self, integration: &str, profile: &str, (name, token): (&str, &str), host: &str, checked: Option<bool>) -> Result<(), String> {
        let host = pill_proto::integrations::forge_host_of(host);
        let _noting = noting();
        let mut noted = self.noted_hosts(integration, profile)?;
        let kept = format!("the token kept for {integration} profile `{profile}` on this machine");
        if let Some(of) = noted.get(name) {
            if of.token != sum(token) {
                return Err(format!("{kept} is not the one its server was noted for: {AGAIN}"));
            }
            // Compared as they are written now, however they were as it was noted.
            return if !host.is_empty() && of.hosts.iter().any(|kept| pill_proto::integrations::forge_host_of(kept) == host) { Ok(()) } else { Err(format!("{kept} was saved for {}, not {}: {AGAIN}", of.hosts.join(" and "), if host.is_empty() { "a server that is not named" } else { &host })) };
        }
        match checked {
            None => Ok(()),
            Some(false) => Err(format!("{kept} was saved before Pill noted which server each is for: {AGAIN}")),
            Some(true) if host.is_empty() => Err(format!("{kept} is for a server, and none is named: {AGAIN}")),
            Some(true) => {
                // Cleared or saved again since it was read: no note is made of
                // what is not kept.
                if read_secrets(&self.secrets_file(integration, profile)?)?.get(name).map(String::as_str) != Some(token) {
                    return Err(format!("{kept} was changed just now: try again"));
                }
                noted.insert(name.to_owned(), KeptFor { token: sum(token), hosts: vec![host] });
                self.note_hosts(integration, profile, &noted)
            }
        }
    }

    /// [`Runner::token_goes_to`] of each Git token `run`'s program is given out
    /// of `kept`, where the hub says which server it asks.
    pub(super) fn forge_tokens_fit(&self, run: &IntegrationRunSpec, kept: &BTreeMap<String, String>) -> Result<(), String> {
        let Some(forge) = &run.forge_token else { return Ok(()) };
        for name in git_token_secrets(&run.integration_id) {
            if let Some(token) = kept.get(*name).filter(|token| !token.is_empty() && run.secret_envs.iter().any(|env| env == name)) {
                self.token_goes_to(&run.integration_id, &run.profile, (name, token), &forge.host, forge.checked)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::integrations_exec::ForgeTokenUse;

    fn runner(tag: &str) -> (PathBuf, Runner) {
        let dir = std::env::temp_dir().join(format!("pill-forge-hosts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let runner = Runner::of_data(&dir);
        (dir, runner)
    }

    async fn save(runner: &Runner, integration: &str, name: &str, token: &str, hosts: &[&str]) {
        let secrets = SecretMap([(name.to_owned(), token.to_owned())].into());
        let op = IntegrationOp::ProfileSecretSet { integration_id: integration.into(), profile: "work".into(), secrets, forge_hosts: hosts.iter().map(|host| (*host).to_owned()).collect() };
        assert!(matches!(runner.answer(op).await, IntegrationResult::SecretsSaved { .. }));
    }

    async fn asked(runner: &Runner, integration: &str, host: &str, checked: Option<bool>) -> Result<String, String> {
        match runner.answer(IntegrationOp::ProfileGitToken { integration_id: integration.into(), profile: "work".into(), host: Some(host.into()), checked }).await {
            IntegrationResult::GitToken { token } => Ok(token.expose().to_owned()),
            IntegrationResult::Refused { reason } => Err(reason),
            other => panic!("{other:?}"),
        }
    }

    fn a_run(host: &str, checked: Option<bool>) -> IntegrationRunSpec {
        IntegrationRunSpec { integration_id: "forgejo".into(), profile: "work".into(), program: "tea".into(), secret_envs: vec!["GITEA_TOKEN".into()], forge_token: Some(ForgeTokenUse { host: host.into(), checked }), ..IntegrationRunSpec::default() }
    }

    /// Saved for one server, a token is given for no other, whatever the hub
    /// says of the profile by then, until one is saved for that other.
    #[tokio::test]
    async fn a_token_is_given_for_the_server_it_was_saved_for_alone() {
        let (dir, runner) = runner("bound");
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &["https://Git.Example.org/", "git.example.org:3000"]).await;
        for host in ["git.example.org", "GIT.example.org", "git.example.org:3000"] {
            assert_eq!(asked(&runner, "forgejo", host, Some(false)).await.as_deref(), Ok("gitea-token-0001"), "{host}");
        }
        for checked in [None, Some(false), Some(true)] {
            let why = asked(&runner, "forgejo", "codeberg.org", checked).await.unwrap_err();
            assert!(why.contains("was saved for git.example.org and git.example.org:3000, not codeberg.org") && !why.contains("gitea-token-0001"), "{why}");
        }
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0002", &["codeberg.org"]).await;
        assert_eq!(asked(&runner, "forgejo", "codeberg.org", None).await.as_deref(), Ok("gitea-token-0002"));
        assert!(asked(&runner, "forgejo", "git.example.org", Some(true)).await.is_err());
        let note = std::fs::read_to_string(runner.hosts_note("forgejo", "work").unwrap()).unwrap();
        assert!(note.contains("codeberg.org") && !note.contains("gitea-token"), "{note}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A server noted as it was written once, its usual port said, is the same
    /// one still; another port is not.
    #[tokio::test]
    async fn a_server_noted_as_it_was_written_before_is_the_same_one() {
        let (dir, runner) = runner("written");
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &["git.example.org"]).await;
        let noted = [("GITEA_TOKEN".to_owned(), KeptFor { token: sum("gitea-token-0001"), hosts: vec!["git.example.org:443".into()] })].into();
        runner.note_hosts("forgejo", "work", &noted).unwrap();
        let goes = |host: &str, checked| runner.token_goes_to("forgejo", "work", ("GITEA_TOKEN", "gitea-token-0001"), host, checked);
        for host in ["git.example.org", "git.example.org:443", "https://octo@git.example.org./x"] {
            assert_eq!(goes(host, Some(false)), Ok(()), "{host}");
        }
        for host in ["git.example.org:8443", "https://git.example.org@evil.example.com", ""] {
            assert!(goes(host, Some(true)).is_err(), "{host}");
        }
        // As a clone asks for it, by its host.
        assert_eq!(asked(&runner, "forgejo", "git.example.org:443", Some(false)).await.as_deref(), Ok("gitea-token-0001"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_servers_other_ways_of_being_written_are_all_its_own() {
        assert_eq!(also_written("git.example.org"), ["git.example.org:443", "git.example.org.", "git.example.org.:443"]);
        assert_eq!(also_written("git.example.org:8443"), ["git.example.org.:8443"]);
        assert_eq!(also_written("[fe80::1]"), ["[fe80::1]:443"]);
        assert!(also_written("fe80::1").is_empty(), "no port can be told from an address with no brackets");
    }

    /// One from before is given where the profile's last check passed, and is
    /// that server's from then on; else to nobody, but for an older hub, which
    /// says nothing of it.
    #[tokio::test]
    async fn a_token_from_before_is_given_only_where_its_check_passed() {
        let (dir, runner) = runner("before");
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &[]).await;
        assert!(asked(&runner, "forgejo", "git.example.org", Some(false)).await.unwrap_err().contains("before Pill noted"));
        assert!(asked(&runner, "forgejo", "git.example.org", None).await.is_ok());
        assert!(!runner.hosts_note("forgejo", "work").unwrap().exists(), "nothing is noted on an older hub's word");
        assert!(asked(&runner, "forgejo", "git.example.org", Some(true)).await.is_ok());
        assert!(asked(&runner, "forgejo", "git.example.org", Some(false)).await.is_ok());
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(true)).await.is_err());
        // Saved again by an older hub, it is as one from before.
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0002", &[]).await;
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(false)).await.unwrap_err().contains("before Pill noted"));
        // One another wrote there, past the note, goes nowhere, whatever a hub
        // says of it: not to the noted server, nor to be noted for another.
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0003", &["codeberg.org"]).await;
        runner.write_secrets(&runner.secrets_file("forgejo", "work").unwrap(), &[("GITEA_TOKEN".to_owned(), "gitea-token-0004".to_owned())].into()).unwrap();
        for (host, checked) in [("codeberg.org", Some(true)), ("git.example.org", Some(true)), ("codeberg.org", Some(false)), ("codeberg.org", None)] {
            let why = asked(&runner, "forgejo", host, checked).await.unwrap_err();
            assert!(why.contains("not the one its server was noted for: sign in again") && !why.contains("gitea-token"), "{host} {checked:?}: {why}");
        }
        // A note that does not read is no leave, and says what to do.
        std::fs::write(runner.hosts_note("forgejo", "work").unwrap(), "{").unwrap();
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(true)).await.unwrap_err().contains("could not be read: sign in again"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// With no server named, one is given only as an older hub asks: never
    /// noted for nowhere, nor taken for the server it was saved for.
    #[tokio::test]
    async fn a_token_goes_nowhere_that_is_not_named() {
        let (dir, runner) = runner("unnamed");
        let goes = |checked| runner.token_goes_to("forgejo", "work", ("GITEA_TOKEN", "gitea-token-0001"), "", checked);
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &[]).await;
        assert!(goes(Some(true)).unwrap_err().contains("none is named: sign in again"));
        assert!(goes(Some(false)).is_err());
        assert_eq!(goes(None), Ok(()));
        assert!(!runner.hosts_note("forgejo", "work").unwrap().exists());
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &["codeberg.org"]).await;
        for checked in [None, Some(false), Some(true)] {
            assert!(goes(checked).unwrap_err().contains("a server that is not named"), "{checked:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A save that fails leaves the token kept before as it was, and its note;
    /// one cleared as it is asked for is not noted again.
    #[tokio::test]
    async fn a_note_is_of_the_token_that_is_kept() {
        let (dir, runner) = runner("together");
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &["git.example.org"]).await;
        let next = [("GITEA_TOKEN".to_owned(), "gitea-token-0002".to_owned())].into();
        assert_eq!(runner.bind_forge_tokens("forgejo", "work", &next, &["codeberg.org".into()], || Err("the disk is full".into())), Err("the disk is full".into()));
        assert_eq!(asked(&runner, "forgejo", "git.example.org", Some(false)).await.as_deref(), Ok("gitea-token-0001"));
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(true)).await.is_err());
        assert!(matches!(runner.answer(IntegrationOp::ProfileSecretClear { integration_id: "forgejo".into(), profile: "work".into(), keys: Vec::new() }).await, IntegrationResult::SecretsCleared { .. }));
        assert!(runner.token_goes_to("forgejo", "work", ("GITEA_TOKEN", "gitea-token-0001"), "codeberg.org", Some(true)).unwrap_err().contains("changed just now"));
        assert!(!runner.hosts_note("forgejo", "work").unwrap().exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One of two tokens cleared, the other's note stays, and its own goes.
    #[tokio::test]
    async fn a_note_goes_with_the_one_token_that_is_cleared() {
        let (dir, runner) = runner("one-cleared");
        save(&runner, "github", "GH_TOKEN", "ghp_kept0001", &["github.com"]).await;
        save(&runner, "github", "GITHUB_TOKEN", "ghp_kept0002", &["ghe.example.org"]).await;
        assert!(matches!(runner.answer(IntegrationOp::ProfileSecretClear { integration_id: "github".into(), profile: "work".into(), keys: vec!["GH_TOKEN".into()] }).await, IntegrationResult::SecretsCleared { .. }));
        assert_eq!(runner.noted_hosts("github", "work").unwrap().into_keys().collect::<Vec<_>>(), ["GITHUB_TOKEN"]);
        assert_eq!(asked(&runner, "github", "ghe.example.org", Some(false)).await.as_deref(), Ok("ghp_kept0002"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A note another may read or write, or that is a link, is not one of this
    /// machine's own: it gives no leave.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_note_anyone_else_may_change_gives_no_leave() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, runner) = runner("note-mode");
        let note = runner.hosts_note("forgejo", "work").unwrap();
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &["codeberg.org"]).await;
        assert_eq!(std::fs::metadata(&note).unwrap().permissions().mode() & 0o777, 0o600);
        for mode in [0o644, 0o620, 0o606] {
            std::fs::set_permissions(&note, std::fs::Permissions::from_mode(mode)).unwrap();
            assert!(asked(&runner, "forgejo", "codeberg.org", Some(true)).await.unwrap_err().contains("could not be read"), "{mode:o}");
        }
        std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(true)).await.is_ok());
        let aside = dir.join("aside");
        std::fs::rename(&note, &aside).unwrap();
        std::os::unix::fs::symlink(&aside, &note).unwrap();
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(true)).await.unwrap_err().contains("could not be read"));
        // Saved again, it is made anew.
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0002", &["codeberg.org"]).await;
        assert_eq!(asked(&runner, "forgejo", "codeberg.org", Some(false)).await.as_deref(), Ok("gitea-token-0002"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `tea` installed as Pill does it: on Windows, where no link is made, a
    /// pointer to it in its version's folder.
    fn install_tea(runner: &Runner) {
        let tea = runner.bin().join("tea");
        std::fs::create_dir_all(runner.bin()).unwrap();
        #[cfg(unix)]
        crate::test_files::write_executable(&tea, "#!/bin/sh\nexit 0\n");
        #[cfg(windows)]
        {
            let installs = runner.data.join(DIR).join(INSTALLS);
            let exe = installs.join("dev.pill.forgejo").join("0.1").join("tea.exe");
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, b"MZ").unwrap();
            std::fs::write(tea, format_pointer(Pointed::Program, &installs, &exe).unwrap()).unwrap();
        }
    }

    /// A run's program is given it on the same terms, and is not run without.
    #[tokio::test]
    async fn a_runs_program_is_given_it_for_its_server_alone() {
        let (dir, runner) = runner("run");
        install_tea(&runner);
        let ready = |run: &IntegrationRunSpec| runner.prepare(run, &run.argv, false, true).map(|prepared| prepared.env.get("GITEA_TOKEN").cloned());
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &["git.example.org"]).await;
        assert_eq!(ready(&a_run("git.example.org", Some(false))), Ok(Some("gitea-token-0001".into())));
        assert!(ready(&a_run("codeberg.org", Some(true))).unwrap_err().contains("not codeberg.org"));
        assert!(ready(&a_run("", Some(false))).unwrap_err().contains("a server that is not named"), "its way in is not chosen");
        assert_eq!(ready(&IntegrationRunSpec { secret_envs: Vec::new(), ..a_run("codeberg.org", Some(false)) }), Ok(None), "one its way in does not keep is not given, nor asked of");
        assert_eq!(ready(&IntegrationRunSpec { forge_token: None, ..a_run("", None) }), Ok(Some("gitea-token-0001".into())), "an older hub names no server");
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0002", &[]).await;
        assert!(ready(&a_run("codeberg.org", Some(false))).unwrap_err().contains("before Pill noted"));
        assert_eq!(ready(&a_run("codeberg.org", Some(true))), Ok(Some("gitea-token-0002".into())));
        assert!(ready(&a_run("git.example.org", Some(true))).unwrap_err().contains("not git.example.org"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The note goes with the token: cleared, or its profile wiped.
    #[tokio::test]
    async fn the_note_goes_with_its_token() {
        let (dir, runner) = runner("gone");
        let note = runner.hosts_note("gitlab", "work").unwrap();
        for op in [IntegrationOp::ProfileSecretClear { integration_id: "gitlab".into(), profile: "work".into(), keys: vec!["GITLAB_TOKEN".into()] }, IntegrationOp::ProfileWipe { integration_id: "gitlab".into(), profile: "work".into() }] {
            save(&runner, "gitlab", "GITLAB_TOKEN", "glpat-kept-0001", &["gitlab.com"]).await;
            assert!(note.exists());
            let said = runner.answer(op).await;
            assert!(!matches!(said, IntegrationResult::Refused { .. }) && !note.exists(), "{said:?}");
        }
        // No other secret is noted.
        save(&runner, "gitlab", "OTHER_SECRET", "another-0001", &["gitlab.com"]).await;
        save(&runner, "example", "GITLAB_TOKEN", "another-0002", &["gitlab.com"]).await;
        assert!(!note.exists() && !runner.hosts_note("example", "work").unwrap().exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
