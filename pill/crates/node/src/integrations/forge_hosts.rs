//! The server each kept Git token ([`git_token_secrets`]) is for. A profile's
//! secrets are kept by its slug alone, so the next profile of that slug, or
//! one whose server was changed, would have the token sent to its own server:
//! so what each was saved for is noted beside it (`<profile>.json.hosts`), and
//! it is given to a clone, a push ([`Runner::profile_git_token`]) or a run
//! ([`Runner::forge_tokens_fit`]) for that server alone.
//!
//! A note holds for the very token it was made for, told by its SHA-256: one
//! put there since, by an older hub or as a machine stopped halfway, is as one
//! with no note. A token with none is from before they were made. It is noted
//! as its hub says that the profile's last check there passed with it, and
//! else given to nobody. No token is in the note, a log or an error.

use super::*;
use pill_proto::integrations_exec::git_token_secrets;

/// The longest note read: two tokens' servers.
const NOTE_MOST: u64 = 16 * 1024;

/// One note changed at a time: a run is readied under no lock of its profile's.
static NOTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct KeptFor {
    /// The token's SHA-256.
    token: String,
    hosts: Vec<String>,
}

type Noted = BTreeMap<String, KeptFor>;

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
        const WHY: &str = "which server the profile's token is for could not be read";
        let note = self.hosts_note(integration, profile)?;
        match std::fs::symlink_metadata(&note) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Noted::new()),
            Ok(meta) if meta.is_file() && meta.len() <= NOTE_MOST => {}
            _ => return Err(WHY.into()),
        }
        std::fs::read(&note).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).ok_or_else(|| WHY.into())
    }

    fn note_hosts(&self, integration: &str, profile: &str, noted: &Noted) -> Result<(), String> {
        if noted.is_empty() {
            return self.forget_hosts(integration, profile);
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
        match std::fs::remove_file(self.hosts_note(integration, profile)?) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("the note of the server the profile's token is for could not be removed: {err}")),
            _ => Ok(()),
        }
    }

    /// Notes that each forge's token of `saved` is for `hosts`, before it is
    /// kept: one that could not be noted is not. With no host (an older hub
    /// says none), what was noted of the one it replaces goes.
    pub(super) fn bind_forge_tokens(&self, integration: &str, profile: &str, saved: &BTreeMap<String, String>, hosts: &[String]) -> Result<(), String> {
        let tokens: Vec<(&String, &String)> = saved.iter().filter(|(name, _)| git_token_secrets(integration).contains(&name.as_str())).collect();
        if tokens.is_empty() {
            return Ok(());
        }
        let mut hosts: Vec<String> = hosts.iter().map(|host| pill_proto::integrations::forge_host_of(host)).filter(|host| !host.is_empty()).collect();
        hosts.sort();
        hosts.dedup();
        let _noting = NOTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
        if was.as_ref() == Ok(&noted) { Ok(()) } else { self.note_hosts(integration, profile, &noted) }
    }

    /// Whether `token`, kept as `name`, may go to `host`; why not, else.
    /// `checked` is what the hub says of one with no note
    /// ([`pill_proto::integrations_exec::ForgeTokenUse::checked`]). None: a hub
    /// from before says nothing, and it goes as it always did.
    pub(super) fn token_goes_to(&self, integration: &str, profile: &str, (name, token): (&str, &str), host: &str, checked: Option<bool>) -> Result<(), String> {
        let host = pill_proto::integrations::forge_host_of(host);
        let _noting = NOTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut noted = self.noted_hosts(integration, profile)?;
        let kept = format!("the token kept for {integration} profile `{profile}` on this machine");
        const AGAIN: &str = "sign in again in Settings, Integrations";
        if let Some(of) = noted.get(name).filter(|of| of.token == sum(token)) {
            return if of.hosts.contains(&host) { Ok(()) } else { Err(format!("{kept} was saved for {}, not {}: {AGAIN}", of.hosts.join(" and "), if host.is_empty() { "a server that is not named" } else { &host })) };
        }
        match checked {
            None => Ok(()),
            Some(false) => Err(format!("{kept} was saved before Pill noted which server each is for: {AGAIN}")),
            // Another's note is of a token being saved right now: left to it.
            Some(true) if host.is_empty() || noted.contains_key(name) => Ok(()),
            Some(true) => {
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
        // As is one another wrote there, past the note.
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0003", &["codeberg.org"]).await;
        runner.write_secrets(&runner.secrets_file("forgejo", "work").unwrap(), &[("GITEA_TOKEN".to_owned(), "gitea-token-0004".to_owned())].into()).unwrap();
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(false)).await.unwrap_err().contains("before Pill noted"));
        // A note that does not read is no leave.
        std::fs::write(runner.hosts_note("forgejo", "work").unwrap(), "{").unwrap();
        assert!(asked(&runner, "forgejo", "codeberg.org", Some(true)).await.unwrap_err().contains("could not be read"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A run's program is given it on the same terms, and is not run without.
    #[tokio::test]
    async fn a_runs_program_is_given_it_for_its_server_alone() {
        let (dir, runner) = runner("run");
        std::fs::create_dir_all(runner.bin()).unwrap();
        crate::test_files::write_executable(&runner.bin().join("tea"), "#!/bin/sh\nexit 0\n");
        let ready = |run: &IntegrationRunSpec| runner.prepare(run, &run.argv, false, true).map(|prepared| prepared.env.get("GITEA_TOKEN").cloned());
        save(&runner, "forgejo", "GITEA_TOKEN", "gitea-token-0001", &["git.example.org"]).await;
        assert_eq!(ready(&a_run("git.example.org", Some(false))), Ok(Some("gitea-token-0001".into())));
        assert!(ready(&a_run("codeberg.org", Some(true))).unwrap_err().contains("not codeberg.org"));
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
