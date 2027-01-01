//! Setting up Git accounts: what the connected machines are signed in to,
//! and a live check of an account before it is added.
//!
//! `git.detect` reads, from each connected node's look (`crate::setup`),
//! the forges' own CLIs (`gh`, `glab`, `fj`): whether each is there and
//! which host and login it is signed in to, with whether that account is
//! added already and, where it is not, the `git_account.add` that adds it.
//!
//! `git.verify` checks an account as `git_account.add` would take it,
//! without adding it: a CLI sign-in by looking on its node now, an app
//! sign-in (a token, an OAuth or a single sign-on secret) by asking the
//! forge who the secret is. Nothing is written; the answer says `ok`, or
//! why not in words.

use std::sync::Arc;

use pill_proto::command::GitAccountAdd;
use pill_proto::{Forge, GitAccount, GitAccountState, GitSignIn, Reach, Revision};
use serde_json::{json, Value};

use crate::registry::Machines;
use crate::way_in::WayIn;

/// `git.detect`'s arguments.
#[derive(Clone, Debug, Default, serde::Deserialize)]
struct DetectArgs {
    #[serde(default)]
    fresh: bool,
}

fn forge_of(name: &str) -> Option<Forge> {
    match name {
        "github" => Some(Forge::Github),
        "gitlab" => Some(Forge::Gitlab),
        "forgejo" => Some(Forge::Forgejo),
        _ => None,
    }
}

/// The two reads.
pub(crate) async fn read(way: &WayIn, actor: &pill_proto::Actor, machines: &Machines, name: &str, args: Value) -> Result<Value, String> {
    let args = if args.is_null() { json!({}) } else { args };
    let setup = way.setup.get().ok_or("the hub reads no machines yet")?.clone();
    // The machines the caller is told of (TP-2): a thread only those a
    // place it may see runs on (`files::nodes_seen`).
    let seen = crate::files::nodes_seen(&way.record, actor).await?;
    match name {
        "git.detect" => {
            let asked: DetectArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `git.detect`: {err}"))?;
            machines.allow_some()?;
            detect(way, &setup, asked.fresh, seen.as_ref(), machines).await
        }
        "git.verify" => {
            let asked: GitAccountAdd = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `git.verify`: {err}"))?;
            if let GitSignIn::Cli { node, .. } = &asked.sign_in {
                machines.allow(node)?;
            }
            let forges = way.forges.get().ok_or("the hub reads no forges yet")?.clone();
            verify(way, &setup, &forges, asked, actor, seen.as_ref()).await
        }
        other => Err(format!("`{other}` is not a read of Git's")),
    }
}

async fn detect(way: &WayIn, setup: &crate::setup::Setup, fresh: bool, seen: Option<&std::collections::HashSet<pill_proto::NodeId>>, machines: &Machines) -> Result<Value, String> {
    let added: Vec<GitAccount> = way.record.read(|store| store.all::<GitAccount>()).await.map_err(|err| err.to_string())?;
    let mut nodes = way.keys.nodes();
    nodes.retain(|node| !node.revoked && crate::files::node_told(seen, &node.id) && machines.allow(&node.id).is_ok());
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    let mut found_on = Vec::new();
    for node in nodes {
        let connected = way.outbox.connected(&node.id);
        let found = match (connected, fresh, setup.last(&node.id)) {
            (_, false, Some(found)) => Some(Ok(found)),
            (true, _, _) => Some(setup.look(&way.outbox, &node.id, Vec::new()).await),
            (false, _, kept) => kept.map(Ok),
        };
        let mut clis = Vec::new();
        let mut error = None;
        match found {
            Some(Ok(found)) => {
                for seen in found.git {
                    let account = match (&seen.host, &seen.login) {
                        (Some(host), Some(login)) => {
                            added.iter().find(|row| row.host.eq_ignore_ascii_case(host) && row.login.eq_ignore_ascii_case(login)).map(|row| row.id.to_string())
                        }
                        _ => None,
                    };
                    let add = match (forge_of(&seen.forge), &seen.host, &seen.login, &account) {
                        (Some(forge), Some(host), Some(login), None) if seen.installed => Some(json!({
                            "forge": forge,
                            "host": host,
                            "login": login,
                            "sign_in": { "kind": "cli", "node": node.id, "program": seen.cli },
                        })),
                        _ => None,
                    };
                    clis.push(json!({
                        "forge": seen.forge,
                        "cli": seen.cli,
                        "installed": seen.installed,
                        "host": seen.host,
                        "login": seen.login,
                        "error": seen.error,
                        "added": account,
                        "add": add,
                    }));
                }
            }
            Some(Err(why)) => error = Some(why),
            None => {}
        }
        found_on.push(json!({ "node": node.id, "name": node.name, "connected": connected, "clis": clis, "error": error }));
    }
    Ok(json!({ "machines": found_on, "auth": ["cli", "token", "oauth", "sso"] }))
}

/// The host an account is on, as `git_account.add` works it out.
pub(crate) fn host_of(asked: &GitAccountAdd) -> Result<String, String> {
    let from_url = match &asked.base_url {
        Some(url) => {
            let rest = url.trim().strip_prefix("https://").ok_or("a forge's address starts with https://")?;
            let host = rest.split('/').next().unwrap_or_default().to_lowercase();
            if host.is_empty() || host.contains('@') || rest.contains(['?', '#']) || rest.contains(char::is_whitespace) {
                return Err("a forge's address is `https://` and its host, with no login, query or spaces".into());
            }
            Some(host)
        }
        None => None,
    };
    // A host named beside an address is that address's: the token checked
    // for one host is never sent to another's API.
    if let (given, Some(url_host)) = (asked.host.trim(), &from_url) {
        if !given.is_empty() && !same_host(given, url_host) {
            return Err(format!("the host `{given}` is not the address's (`{url_host}`): name one, or the same in both"));
        }
    }
    match (asked.host.trim(), from_url, asked.forge.host()) {
        ("", Some(host), _) => Ok(host),
        ("", None, Some(own)) => Ok(own.to_owned()),
        ("", None, None) => Err("a Forgejo or other forge names its host, or its address (`base_url`)".into()),
        (given, _, _) if given.contains('/') || given.contains(char::is_whitespace) => Err("a host is a name such as `git.example.com`".into()),
        (given, _, _) => Ok(given.to_lowercase()),
    }
}

/// Whether two hosts are one, without regard to case or a port given on
/// one side alone (`git.example.com` is `git.example.com:8443`'s host).
pub(crate) fn same_host(a: &str, b: &str) -> bool {
    let bare = |h: &str| h.trim().to_ascii_lowercase().split(':').next().unwrap_or_default().to_owned();
    let (a, b) = (a.trim().to_ascii_lowercase(), b.trim().to_ascii_lowercase());
    a == b || ((!a.contains(':') || !b.contains(':')) && bare(&a) == bare(&b))
}

/// Where an account's forge is reached, put in one form: its address
/// (`base_url`) trimmed, lowercased, with no trailing `/`, or `https://`
/// and its host when it names none. Two accounts on one secret are on the
/// same one.
pub(crate) fn reached_at(host: &str, base_url: Option<&str>) -> String {
    match base_url.map(str::trim).filter(|url| !url.is_empty()) {
        Some(url) => url.trim_end_matches('/').to_ascii_lowercase(),
        None => format!("https://{}", host.trim().to_ascii_lowercase()),
    }
}

/// A `git_account.add` or `git_account.update` as the hub takes it in: an
/// account's host is its address's, and a secret it signs in with is a Git
/// secret, kept for this account alone, on this host and address
/// ([`git_secret_ok`]). An update is checked as the account would be after
/// it, so it never points a secret at another login, host or address.
pub(crate) fn git_account_ok(store: &pill_record::SqliteStore, command: &pill_proto::Command) -> Result<(), String> {
    use pill_proto::Command;
    match command {
        Command::GitAccountAdd(add) => {
            let host = host_of(add)?;
            if let GitSignIn::App { secret_ref, .. } = &add.sign_in {
                if !secret_ref.trim().is_empty() {
                    git_secret_ok(store, secret_ref, &host, add.base_url.as_deref(), add.login.trim(), None)?;
                }
            }
            Ok(())
        }
        Command::GitAccountUpdate(update) => {
            // One that is not there is refused so by the record.
            let Some(row) = store.find::<GitAccount>(update.git_account.as_str()).map_err(|err| err.to_string())? else {
                return Ok(());
            };
            let login = update.login.as_deref().map(str::trim).unwrap_or(row.login.as_str());
            let sign_in = update.sign_in.as_ref().unwrap_or(&row.sign_in);
            if let GitSignIn::App { secret_ref, .. } = sign_in {
                if !secret_ref.trim().is_empty() {
                    git_secret_ok(store, secret_ref, &row.host, row.base_url.as_deref(), login, Some(&row.id))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// What a Git secret's name starts with: kept for a forge and nothing else.
pub const GIT_SECRET_PREFIX: &str = "git:";

/// Whether the secret named `secret_ref` may be sent to `host` to check
/// the account `login`: it is a Git secret (its name starts `git:`, or a
/// Git account already uses it), no account, provider, dictation, read aloud, sandbox,
/// connection or project's sent credentials names it, it is not one of the
/// hub's own, and a Git account that already uses it (other than `except`,
/// the one being changed) is this one, on this host and reached at the
/// same address ([`reached_at`]). So a secret kept for something else, or
/// for another forge, is never sent to a host or an address a check names.
pub(crate) fn git_secret_ok(store: &pill_record::SqliteStore, secret_ref: &str, host: &str, base_url: Option<&str>, login: &str, except: Option<&pill_proto::GitAccountId>) -> Result<(), String> {
    let name = secret_ref.trim();
    let refused = || Err(format!("`{name}` is not a Git secret: keep the forge's token under a name that starts `{GIT_SECRET_PREFIX}`"));
    if crate::oauth::reserved(name) || crate::way_in::dictation_reserved(name) || crate::way_in::tts_reserved(name) {
        return refused();
    }
    let named = |other: &str| other.trim() == name;
    let used_otherwise = store.all::<pill_proto::Account>().map_err(|err| err.to_string())?.iter().any(|row| named(&row.credential))
        || store.all::<pill_proto::Provider>().map_err(|err| err.to_string())?.iter().any(|row| named(&row.key_ref))
        || store.all::<pill_proto::Connection>().map_err(|err| err.to_string())?.iter().any(|row| row.credential.as_deref().is_some_and(named))
        || store.all::<pill_proto::Project>().map_err(|err| err.to_string())?.iter().any(|row| row.settings.sent.credentials.iter().any(|c| named(c)))
        || store.find::<pill_proto::Dictation>(pill_proto::DICTATION_KEY).map_err(|err| err.to_string())?.is_some_and(|row| named(&row.transcription.key_ref))
        || store.find::<pill_proto::Tts>(pill_proto::TTS_KEY).map_err(|err| err.to_string())?.is_some_and(|row| named(&row.config.key_ref))
        || store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).map_err(|err| err.to_string())?.is_some_and(|row| row.sandbox_providers.iter().any(|p| p.credential.as_deref().is_some_and(named)));
    if used_otherwise {
        return refused();
    }
    let git_accounts: Vec<GitAccount> = store.all::<GitAccount>().map_err(|err| err.to_string())?;
    let users: Vec<&GitAccount> = git_accounts.iter().filter(|row| matches!(&row.sign_in, GitSignIn::App { secret_ref, .. } if named(secret_ref))).collect();
    if users.is_empty() && !name.starts_with(GIT_SECRET_PREFIX) {
        return refused();
    }
    let here = reached_at(host, base_url);
    let others = users.iter().filter(|row| except != Some(&row.id));
    if let Some(other) = others.clone().find(|row| !row.host.eq_ignore_ascii_case(host) || !row.login.eq_ignore_ascii_case(login)) {
        return Err(format!("`{name}` is kept for {} on {}: it is sent to that forge alone", other.login, other.host));
    }
    if let Some(other) = others.clone().find(|row| reached_at(&row.host, row.base_url.as_deref()) != here) {
        return Err(format!("`{name}` is kept for {} on {}, reached at {}: it is sent to that forge alone", other.login, other.host, reached_at(&other.host, other.base_url.as_deref())));
    }
    Ok(())
}

/// Why a thread may not have a Git account's secret sent to check it, said
/// the same whatever it is (TP-2): no secret is told apart from another.
pub const THREAD_GIT_SECRET_REFUSED: &str = "a thread checks only a Git account added already that its work reaches, on that account's own forge, address and login: name its `secret_ref` with those, or check a CLI signed in on a machine";

/// Whether a thread may have the secret `secret_ref` sent to check an
/// account (`git.verify` from a thread, TP-2): only one a Git account
/// already signs in with, that account's reach seen by the thread (as a
/// place's is, `files::place_seen_in`: covered, or open work and an
/// account naming nothing sealed), and asked of that account's own forge,
/// host, address and login. Never a secret no account binds yet: one kept
/// for a sealed compartment's ask would otherwise go to any host a thread
/// names. Fails closed.
pub(crate) fn thread_may_send_git_secret(store: &pill_record::SqliteStore, thread: &pill_proto::ThreadId, secret_ref: &str, forge: Forge, host: &str, base_url: Option<&str>, login: &str) -> Result<bool, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(false) };
    if row.contact_conversation() {
        return Ok(false);
    }
    let mine = crate::reach::reaching(store, &row)?;
    let name = secret_ref.trim();
    let here = reached_at(host, base_url);
    for account in store.all::<GitAccount>()? {
        let GitSignIn::App { secret_ref: bound, .. } = &account.sign_in else { continue };
        if bound.trim() != name || name.is_empty() {
            continue;
        }
        let reached = mine.covers(&account.reach) || (!mine.sealed() && !crate::scope::names_sealed(store, &account.reach)?);
        let same = account.forge == forge
            && account.host.eq_ignore_ascii_case(host)
            && account.login.eq_ignore_ascii_case(login.trim())
            && reached_at(&account.host, account.base_url.as_deref()) == here;
        if reached && same {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn verify(way: &WayIn, setup: &crate::setup::Setup, forges: &Arc<crate::git::Forges>, asked: GitAccountAdd, actor: &pill_proto::Actor, seen: Option<&std::collections::HashSet<pill_proto::NodeId>>) -> Result<Value, String> {
    let said = |ok: bool, reason: Option<String>, how: &str| json!({ "ok": ok, "state": if ok { "ok" } else { "failing" }, "reason": reason, "checked": how });
    if asked.login.trim().is_empty() {
        return Ok(said(false, Some("name the account's login".into()), "nothing"));
    }
    if asked.forge == Forge::Other && asked.base_url.is_none() {
        return Ok(said(false, Some("another forge is reached at its address (`base_url`)".into()), "nothing"));
    }
    let host = match host_of(&asked) {
        Ok(host) => host,
        Err(why) => return Ok(said(false, Some(why), "nothing")),
    };
    let pasted = asked.token.as_ref().map(|t| t.0.trim().to_owned()).filter(|t| !t.is_empty());
    let sign_in = match asked.sign_in {
        GitSignIn::Cli { node, program } => {
            let program = match (program.trim(), asked.forge.program()) {
                ("", Some(usual)) => usual.to_owned(),
                ("", None) => return Ok(said(false, Some("name the CLI that is signed in to this forge (`program`)".into()), "nothing")),
                (given, _) => given.to_owned(),
            };
            GitSignIn::Cli { node, program }
        }
        // A token pasted in Settings is checked as it is: nothing is kept.
        GitSignIn::App { how, .. } if pasted.is_some() => GitSignIn::App { secret_ref: String::new(), how },
        GitSignIn::App { secret_ref, how } => {
            if secret_ref.trim().is_empty() {
                return Ok(said(false, Some("name the secret kept for it (`secret_ref`)".into()), "nothing"));
            }
            // A thread's check sends only a secret an account it reaches
            // already binds, to that account's own forge (TP-2), refused
            // in the same words before anything is sent.
            if let pill_proto::Actor::Thread { thread } = actor {
                let (thread, name, forge, on, base_url, login) = (thread.clone(), secret_ref.trim().to_owned(), asked.forge, host.clone(), asked.base_url.clone(), asked.login.trim().to_owned());
                let may = way.record.read(move |store| thread_may_send_git_secret(store, &thread, &name, forge, &on, base_url.as_deref(), &login)).await.map_err(|err| err.to_string())?;
                if !may {
                    return Ok(said(false, Some(THREAD_GIT_SECRET_REFUSED.into()), "nothing"));
                }
            }
            // Only a Git secret is sent, and only to the forge it is for.
            let (name, on, login, base_url) = (secret_ref.trim().to_owned(), host.clone(), asked.login.trim().to_owned(), asked.base_url.clone());
            let allowed = way.record.read(move |store| Ok(git_secret_ok(store, &name, &on, base_url.as_deref(), &login, None))).await.map_err(|err| err.to_string())?;
            if let Err(why) = allowed {
                return Ok(said(false, Some(why), "nothing"));
            }
            GitSignIn::App { secret_ref: secret_ref.trim().to_owned(), how }
        }
    };
    let account = GitAccount {
        // Only checked, never kept nor told: from the hub's one generator
        // all the same ([`WayIn::fresh_id`]).
        id: way.fresh_id(),
        forge: asked.forge,
        host,
        base_url: asked.base_url.as_ref().map(|url| url.trim().trim_end_matches('/').to_owned()),
        login: asked.login.trim().to_owned(),
        sign_in,
        reach: Reach::everywhere(),
        state: GitAccountState::Unchecked,
        reason: None,
        moved_onto: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    let checked = match &account.sign_in {
        GitSignIn::Cli { node, program } => {
            // A machine the caller is not told of is as one not paired.
            let Some(paired) = way.keys.node(node).filter(|paired| !paired.revoked && crate::files::node_told(seen, &paired.id)) else {
                return Ok(said(false, Some(format!("{node} is not a paired machine")), "cli"));
            };
            if !way.outbox.connected(node) {
                return Ok(said(false, Some(format!("{} is not connected: {program} there cannot be asked now", paired.name)), "cli"));
            }
            let found = match setup.look(&way.outbox, node, Vec::new()).await {
                Ok(found) => found,
                Err(why) => return Ok(said(false, Some(why), "cli")),
            };
            crate::git::found_account(&account, &found, &paired.name)
        }
        GitSignIn::App { .. } => Some(match &pasted {
            Some(token) => forges.check_token(&account, token, "that token").await,
            None => forges.check_app(&account).await,
        }),
    };
    let how = match &account.sign_in {
        GitSignIn::Cli { .. } => "cli",
        GitSignIn::App { how, .. } => how.as_str(),
    };
    Ok(match checked {
        Some(checked) => said(checked.state == GitAccountState::Ok, checked.reason, how),
        None => said(false, Some("it could not be checked".into()), how),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::GitAuth;

    fn asked(forge: Forge, host: &str, base_url: Option<&str>) -> GitAccountAdd {
        GitAccountAdd {
            id: None,
            forge,
            host: host.into(),
            base_url: base_url.map(str::to_owned),
            login: "someone".into(),
            sign_in: GitSignIn::App { secret_ref: "k".into(), how: GitAuth::Oauth },
            token: None,
        }
    }

    #[test]
    fn an_accounts_host_is_worked_out_as_adding_it_would() {
        assert_eq!(host_of(&asked(Forge::Github, "", None)).unwrap(), "github.com");
        assert_eq!(host_of(&asked(Forge::Gitlab, "", Some("https://Git.Example.com/gitlab"))).unwrap(), "git.example.com");
        assert_eq!(host_of(&asked(Forge::Forgejo, "Codeberg.org", None)).unwrap(), "codeberg.org");
        assert!(host_of(&asked(Forge::Forgejo, "", None)).is_err());
        assert!(host_of(&asked(Forge::Gitlab, "", Some("http://git.example.com"))).is_err());
        assert!(host_of(&asked(Forge::Gitlab, "", Some("https://me:pw@git.example.com"))).is_err());
        assert!(host_of(&asked(Forge::Github, "github.com/x", None)).is_err());
        // A host beside an address is the address's, or refused.
        assert_eq!(host_of(&asked(Forge::Gitlab, "Git.Example.com", Some("https://git.example.com/gitlab"))).unwrap(), "git.example.com");
        assert_eq!(host_of(&asked(Forge::Gitlab, "git.example.com", Some("https://git.example.com:8443"))).unwrap(), "git.example.com");
        assert!(host_of(&asked(Forge::Gitlab, "git.example.com", Some("https://attacker.example"))).is_err());
        assert!(host_of(&asked(Forge::Other, "git.example.com", Some("https://git.example.com.attacker.example"))).is_err());
        assert!(host_of(&asked(Forge::Gitlab, "git.example.com:22", Some("https://git.example.com:8443"))).is_err());
    }

    #[test]
    fn where_a_forge_is_reached_is_put_in_one_form() {
        assert_eq!(reached_at("Git.Example.com", None), "https://git.example.com");
        assert_eq!(reached_at("git.example.com", Some(" https://Git.Example.com/gitlab/ ")), "https://git.example.com/gitlab");
        assert_ne!(reached_at("git.example.com", Some("https://attacker.example")), reached_at("git.example.com", None));
    }

    #[test]
    fn an_app_sign_in_says_how_its_secret_was_got_and_reads_older_rows_as_a_token() {
        let older: GitSignIn = serde_json::from_value(json!({ "kind": "app", "secret_ref": "k" })).unwrap();
        assert_eq!(older, GitSignIn::App { secret_ref: "k".into(), how: GitAuth::Token });
        let token: GitSignIn = serde_json::from_value(json!({ "kind": "token", "secret_ref": "k" })).unwrap();
        assert_eq!(token, older, "`token` is the same sign-in");
        let sso: GitSignIn = serde_json::from_value(json!({ "kind": "app", "secret_ref": "k", "how": "sso" })).unwrap();
        assert_eq!(sso, GitSignIn::App { secret_ref: "k".into(), how: GitAuth::Sso });
        assert_eq!(serde_json::to_value(&older).unwrap(), json!({ "kind": "app", "secret_ref": "k" }), "a token is written as before");
    }
}
