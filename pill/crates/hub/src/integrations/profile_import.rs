//! `integration.profile_import`: a profile's secrets set up from another
//! built-in's connected profile, on the owner's one click, where the way in's
//! manifest names that other (`auth.providers[].import_from`): Calendar &
//! Contacts from Email's iCloud password, or from Google Workspace's own
//! OAuth client.
//!
//! No secret's value is ever in the command, its answer or an error:
//!
//! - One the other profile's machine keeps (Email's app password) is copied
//!   there, by that machine itself ([`IntegrationOp::ProfileSecretCopy`]):
//!   it never reaches the hub. So both profiles are on that machine.
//! - An OAuth client's secret, which the hub keeps with the other profile's
//!   sign-in ([`crate::remote_mcp::RemoteMcpTokenStore`]), is read in the
//!   hub alone and handed to the new profile's machine over its own line
//!   ([`IntegrationOp::ProfileSecretSet`]), whichever machine that is.
//!
//! The profile is made first, by the record's own command, with the values
//! the manifest names copied from the other; one whose values are another
//! account's is refused, so a secret is never kept beside an account it is
//! not for.

use pill_plugin::integration::{whole_placeholder, SecretKind};
use pill_proto::Rejected;

use super::*;
use crate::remote_mcp::{scrub_text, token_key, RemoteMcpTokenStore};

/// The owner's one click ([`pill_proto::integrations_exec::PROFILE_IMPORT_COMMAND`]).
pub const PROFILE_IMPORT_COMMAND: &str = pill_proto::integrations_exec::PROFILE_IMPORT_COMMAND;

/// Where the secrets are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportFrom {
    /// The machine that keeps the other profile: each of this profile's
    /// variables, and the other's it is copied from.
    Machine(BTreeMap<String, String>),
    /// The hub, which keeps the client `client_id` with the other profile's
    /// sign-in: its secret, kept as `env`.
    Hub { client_id: String, env: String },
}

/// What an import does, checked against both manifests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportOrder {
    /// Each secret it keeps: its manifest name and its variable.
    pub names: Vec<(String, String)>,
    pub from: ImportFrom,
}

/// `integration.profile_import` checked against the manifests of both
/// profiles' integrations and what each profile holds. Built-ins alone, on
/// either side.
pub fn plan_profile_import(target: &Entry, row: &IntegrationProfileRow, provider: Option<&str>, source: &Entry, source_row: &IntegrationProfileRow) -> Result<ImportOrder, String> {
    for entry in [target, source] {
        if !entry.manifest.built_in || entry.package_dir.is_some() {
            return Err(format!("{} is a plugin of your own: only a built-in integration is set up from another", entry.name()));
        }
    }
    let own = target.provider_of(Some(row));
    if provider.is_some() && provider != own {
        return Err("that profile signs in another way: add a profile for this one".into());
    }
    let way = target.manifest.way(own)?;
    let theirs = source.provider_of(Some(source_row));
    let rule = way
        .import_from
        .iter()
        .find(|rule| rule.integration_id == source.manifest.id && rule.provider_id.as_deref() == theirs)
        .ok_or_else(|| format!("{} is not set up from that {} profile", target.name(), source.name()))?;
    let source_way = source.manifest.way(theirs)?;
    let said = |fields: &BTreeMap<String, String>, name: &str| fields.get(name).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
    for (field, from) in &rule.fields {
        let there = said(&source_row.fields, from).ok_or_else(|| format!("that {} profile has no {from}: sign in to it again", source.name()))?;
        if said(&row.fields, field) != Some(there) {
            return Err(format!("that {} profile is for another account", source.name()));
        }
    }
    let mut names = Vec::new();
    let mut map = BTreeMap::new();
    for (secret, from) in &rule.secrets {
        let own = way.secrets.iter().find(|kept| kept.name == *secret && kept.kind != SecretKind::File);
        let there = source_way.secrets.iter().find(|kept| kept.name == *from && kept.kind != SecretKind::File);
        let (Some(own), Some(there)) = (own, there) else { return Err(format!("{}'s manifest names a secret that is not there", target.name())) };
        names.push((own.name.clone(), own.env.clone()));
        map.insert(own.env.clone(), there.env.clone());
    }
    // A way whose sign-in the hub holds itself keeps nothing on a machine:
    // its client's secret is the one thing it has to give.
    let hub_keeps = source.manifest.runtime.mode == RuntimeMode::RemoteMcp || source_way.hub_pkce();
    if !hub_keeps {
        return Ok(ImportOrder { names, from: ImportFrom::Machine(map) });
    }
    let (client_id, client_secret) = match (source_way.remote_mcp_oauth, source_way.oauth) {
        (Some(spec), _) => (spec.client_id.as_deref(), spec.client_secret.as_deref()),
        (None, Some(oauth)) => (oauth.client_id.as_deref(), oauth.client_secret.as_deref()),
        (None, None) => (None, None),
    };
    let (Some(id_field), Some(secret_name)) = (client_id.and_then(whole_placeholder), client_secret.and_then(whole_placeholder)) else {
        return Err(format!("{} keeps no OAuth client of yours", source.name()));
    };
    let mut asked = rule.secrets.values();
    let ([(_, env)], Some(from), None) = (names.as_slice(), asked.next(), asked.next()) else { return Err(format!("{} gives its OAuth client's secret alone", source.name())) };
    if *from != secret_name {
        return Err(format!("{} gives its OAuth client's secret alone", source.name()));
    }
    let client_id = said(&source_row.fields, &id_field).ok_or_else(|| format!("that {} profile has no OAuth client: sign in to it again", source.name()))?;
    let env = env.clone();
    Ok(ImportOrder { names, from: ImportFrom::Hub { client_id, env } })
}

/// The owner's command: `integration_id`, `profile_id` (left out: the one
/// kept as `default`), `provider` and `source_profile_id`. Answered with the
/// names of the secrets kept, as `integration.profile_secret_set` is.
pub(super) async fn command(way: &WayIn, actor: &Actor, args: &Value) -> Result<pill_proto::Applied, Rejected> {
    owner_only(way, actor, PROFILE_IMPORT_COMMAND).await?;
    let output = import(way, args).await?;
    Ok(pill_proto::Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

async fn import(way: &WayIn, args: &Value) -> Result<pill_proto::Output, Rejected> {
    let failed = |error: String| Rejected::Failed { error };
    let source_id = opt_text(args, "source_profile_id")?.ok_or_else(|| Rejected::invalid("name the `source_profile_id`"))?;
    let provider = opt_text(args, "provider")?;
    let mut named = args.clone();
    if opt_text(args, "profile_id")?.is_none() {
        named["profile_id"] = json!(DEFAULT_PROFILE);
    }
    let target = target_of(way, &named, true).await?;
    let Some(row) = &target.row else { return Err(Rejected::invalid("name the `profile_id`")) };
    let wanted = source_id.clone();
    let (source_row, connection) = way
        .record
        .read(move |store| {
            let row = store.find::<IntegrationProfileRow>(&wanted)?;
            let connection = match &row {
                Some(row) => store.integration_connection_of(&row.integration_id)?,
                None => None,
            };
            Ok((row, connection))
        })
        .await
        .map_err(|err| failed(err.to_string()))?;
    let source_row = source_row.ok_or_else(|| Rejected::invalid("the profile to set it up from is gone"))?;
    // The hub's own built-ins: never a plugin that took one's id.
    let source = catalog().get(&source_row.integration_id.to_lowercase()).ok_or_else(|| Rejected::invalid("only a built-in integration's profile is set up from"))?;
    let order = plan_profile_import(&target.entry, row, provider.as_deref(), source, &source_row).map_err(Rejected::invalid)?;
    let files = way.files().ok_or_else(|| failed("the hub is still starting: retry".into()))?;
    let mut hidden = Vec::new();
    let op = match order.from {
        ImportFrom::Machine(map) => {
            let keeps = pair_node(connection.as_ref(), Some(&source_row)).ok_or_else(|| Rejected::invalid(format!("no machine keeps that {} profile", source.name())))?;
            if keeps != target.node {
                return Err(Rejected::invalid(format!("that {} profile's sign-in is kept on {}, and is never moved: set this one up there, or type its password", source.name(), files.name_of(&keeps))));
            }
            IntegrationOp::ProfileSecretCopy { from_integration: source.id.clone(), from_profile: source_row.slug.clone(), to_integration: target.entry.id.clone(), to_profile: row.slug.clone(), map }
        }
        ImportFrom::Hub { client_id, env } => {
            let kept = RemoteMcpTokenStore::new(way.keys.clone()).load(&token_key(&source.id, Some(source_row.id.as_str()))).map(|(tokens, _)| tokens);
            // Only this very client's: one put in its place since the
            // sign-in has a secret of its own the hub was never given.
            let secret = kept.filter(|kept| kept.auth_method.uses_secret() && kept.client_id == client_id).and_then(|kept| kept.client_secret.clone()).filter(|secret| !secret.is_empty());
            let secret = secret.ok_or_else(|| Rejected::invalid(format!("that {} profile is signed out: sign in to it again, or type the client secret", source.name())))?;
            hidden.push(secret.clone());
            IntegrationOp::ProfileSecretSet { integration_id: target.entry.id.clone(), profile: row.slug.clone(), secrets: SecretMap([(env, secret)].into()), forge_hosts: Vec::new() }
        }
    };
    // A copy is of both profiles on that machine; the hub's own secret is the
    // new one's alone there.
    let wait = Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE;
    let answered = match op.copies_from() {
        Some(_) => files.integration_for_profile_copy(&target.node, &source_row.id, &row.id, op, wait).await,
        None => files.integration_for_profile(&target.node, Some(&row.id), op, wait).await,
    };
    match answered.map_err(|why| failed(scrub_text(&why, &hidden)))? {
        IntegrationResult::SecretsSaved { saved } => {
            signed_in_again(way, &target.entry, Some(row));
            Ok(pill_proto::Output::IntegrationSecretsSaved { ok: true, saved_keys: order.names.into_iter().filter(|(_, env)| saved.contains(env)).map(|(name, _)| name).collect() })
        }
        IntegrationResult::Refused { reason } => Err(failed(scrub_text(&reason, &hidden))),
        other => Err(failed(format!("the machine answered something else: {}", kind(&other)))),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::bundled;
    use super::*;

    const CLIENT: &str = "1234567890-abc123.apps.googleusercontent.com";

    fn row(n: i64, integration: &str, provider: Option<&str>, fields: &[(&str, &str)]) -> IntegrationProfileRow {
        let id: pill_proto::IntegrationProfileId = pill_proto::IdGen::new().id(n);
        let mut row: IntegrationProfileRow = serde_json::from_value(json!({ "id": id, "integration_id": integration, "name": "Work", "slug": "work", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        row.provider = provider.map(str::to_owned);
        row.fields = fields.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        row
    }

    fn plan(to: (Option<&str>, &[(&str, &str)]), from: (&str, Option<&str>, &[(&str, &str)])) -> Result<ImportOrder, String> {
        let catalog = bundled();
        plan_profile_import(catalog.get("vdirsyncer").unwrap(), &row(1, "vdirsyncer", to.0, to.1), None, catalog.get(from.0).unwrap(), &row(2, from.0, from.1, from.2))
    }

    #[test]
    fn an_app_password_is_copied_on_its_machine_and_an_oauth_client_comes_from_the_hub() {
        let mail: &[(&str, &str)] = &[("email", "me@icloud.com")];
        for provider in ["icloud", "fastmail"] {
            assert_eq!(
                plan((Some(provider), mail), ("emails", Some(provider), mail)),
                Ok(ImportOrder { names: vec![("password".into(), "VDIRSYNCER_PASSWORD".into())], from: ImportFrom::Machine([("VDIRSYNCER_PASSWORD".to_owned(), "HIMALAYA_PASSWORD".to_owned())].into()) }),
                "{provider}"
            );
        }
        let client: &[(&str, &str)] = &[("client_id", CLIENT)];
        let google = ImportOrder { names: vec![("client_secret".into(), "VDIRSYNCER_GOOGLE_CLIENT_SECRET".into())], from: ImportFrom::Hub { client_id: CLIENT.into(), env: "VDIRSYNCER_GOOGLE_CLIENT_SECRET".into() } };
        assert_eq!(plan((Some("google"), client), ("google-workspace", None, client)).as_ref(), Ok(&google));
        assert_eq!(plan((Some("google"), client), ("emails", Some("google_oauth"), &[("email", "me@gmail.com"), ("client_id", CLIENT)])).as_ref(), Ok(&google));
    }

    #[test]
    fn a_profile_no_rule_names_or_of_another_account_is_refused() {
        let mail: &[(&str, &str)] = &[("email", "me@icloud.com")];
        let client: &[(&str, &str)] = &[("client_id", CLIENT)];
        for (what, to, from, says) in [
            ("another way of the same integration", (Some("icloud"), mail), ("emails", Some("fastmail"), mail), "is not set up from"),
            ("a Gmail app password for Google", (Some("google"), client), ("emails", Some("gmail"), mail), "is not set up from"),
            ("an integration no rule names", (Some("google"), client), ("github", None, client), "is not set up from"),
            ("a way with no rule", (Some("nextcloud"), mail), ("emails", Some("icloud"), mail), "is not set up from"),
            ("another account's password", (Some("icloud"), mail), ("emails", Some("icloud"), &[("email", "you@icloud.com")][..]), "for another account"),
            ("a profile made with no address", (Some("icloud"), &[][..]), ("emails", Some("icloud"), mail), "for another account"),
            ("another client", (Some("google"), client), ("google-workspace", None, &[("client_id", "9-z.apps.googleusercontent.com")][..]), "for another account"),
            ("a source with no client", (Some("google"), client), ("google-workspace", None, &[][..]), "has no client_id"),
        ] {
            let why = plan(to, from).expect_err(what);
            assert!(why.contains(says), "{what}: {why}");
        }
        let catalog = bundled();
        let (calendar, email) = (catalog.get("vdirsyncer").unwrap(), catalog.get("emails").unwrap());
        let (to, from) = (row(1, "vdirsyncer", Some("icloud"), mail), row(2, "emails", Some("icloud"), mail));
        assert!(plan_profile_import(calendar, &to, Some("icloud"), email, &from).is_ok());
        assert!(plan_profile_import(calendar, &to, Some("fastmail"), email, &from).unwrap_err().contains("signs in another way"));
        // A plugin of the owner's own, on either side, whatever it says of itself.
        for (built_in, folder) in [(false, None), (true, Some("/home/me/plugin".to_owned()))] {
            let mut custom = calendar.clone();
            (custom.manifest.built_in, custom.package_dir) = (built_in, folder.clone());
            assert!(plan_profile_import(&custom, &to, None, email, &from).unwrap_err().contains("plugin of your own"));
            let mut custom = email.clone();
            (custom.manifest.built_in, custom.package_dir) = (built_in, folder);
            assert!(plan_profile_import(calendar, &to, None, &custom, &from).unwrap_err().contains("plugin of your own"));
        }
    }

    /// What each built-in names at another is there: the integration, its
    /// way in, and each value and text secret; and what the hub would hand
    /// over is that way's own OAuth client's.
    #[test]
    fn every_import_a_built_in_names_is_there() {
        let catalog = bundled();
        let mut found = Vec::new();
        for entry in catalog.iter() {
            for way in entry.manifest.auth.ways() {
                for rule in way.import_from {
                    let source = catalog.iter().find(|e| e.manifest.id == rule.integration_id).unwrap_or_else(|| panic!("{}: no {}", entry.id, rule.integration_id));
                    let theirs = source.manifest.way(rule.provider_id.as_deref()).unwrap_or_else(|why| panic!("{}: {why}", entry.id));
                    assert_eq!(theirs.provider, rule.provider_id.as_deref(), "{}: a way named as its profiles name it", entry.id);
                    let mut values = BTreeMap::new();
                    for (own, from) in &rule.fields {
                        let (own, from) = (way.fields.iter().find(|f| f.name == *own).unwrap(), theirs.fields.iter().find(|f| f.name == *from).unwrap_or_else(|| panic!("{}: no field {from}", entry.id)));
                        assert_eq!(own.field_type, from.field_type, "{}: {}", entry.id, own.name);
                        values.insert(own.name.clone(), (from.name.clone(), "x".to_owned()));
                    }
                    let own: Vec<(&str, &str)> = values.iter().map(|(own, (_, value))| (own.as_str(), value.as_str())).collect();
                    let from: Vec<(&str, &str)> = values.values().map(|(from, value)| (from.as_str(), value.as_str())).collect();
                    plan_profile_import(entry, &row(1, &entry.id, way.provider, &own), None, source, &row(2, &source.id, theirs.provider, &from)).unwrap_or_else(|why| panic!("{}: {why}", entry.id));
                    found.push((entry.id.clone(), way.provider.unwrap_or_default().to_owned(), source.id.clone()));
                }
            }
        }
        let v = |way: &str, from: &str| ("vdirsyncer".to_owned(), way.to_owned(), from.to_owned());
        assert_eq!(found, [v("icloud", "emails"), v("google", "google-workspace"), v("google", "emails"), v("fastmail", "emails")]);
    }

    /// The connection of the profile one is set up from is read past another
    /// integration's that does not read, and never past its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_source_is_read_past_another_integrations_connection() {
        use super::super::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("import-past", &["docker", "github", "wacli"]).await;
        let source = w.hub.record.read(|store| store.integration_profiles_of("github")).await.unwrap().remove(0).id;
        // Read, it is refused for what it is: no rule names it.
        let refused = async || import(&w.hub.way, &json!({ "integration_id": "docker", "profile_id": "work", "source_profile_id": source })).await.unwrap_err();
        let said = refused().await;
        assert!(said.to_string().contains("is not set up from"), "the premise: {said}");
        assert_eq!(w.spoiled(Unread::CONNECTIONS, "wacli", refused()).await, said, "another's");
        let own = w.spoiled(Unread::CONNECTIONS, "github", refused()).await;
        assert!(matches!(own, Rejected::Failed { .. }), "its own: {own}");
        w.end().await;
    }
}
