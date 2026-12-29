//! Agent vault writes (AVW-1, wiki `security/agent-vault-writes`): a thread
//! keeps a credential in the owner's vault (`secret.store`), and the owner
//! puts an earlier version of one back (`secret.restore_version`) or says
//! whose it is (`secret.set_owner`).
//!
//! What a thread keeps is its own project's (or Home's) to use at once and
//! everyone else's to ask for. It never writes over a secret the owner made,
//! one a password manager syncs, one the hub signs in with, or one another
//! project's agents made: that is settled in the write's own transaction
//! (`crate::keys::authored`), after what the record alone knows (who the
//! thread works for, and which rows name the secret) is checked here. All
//! of it is dark until the hub offers [`FEATURE`].

use pill_proto::vault::{self as v, GrantMode, GrantRule, SecretKind, VaultPolicy};
use pill_proto::{Actor, Applied, Command, Output, ProjectId, Reaching, Rejected, ThreadId, WORKSPACE_KEY};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::keys::authored::{AgentRefused, AgentWrite, AgentWrote, AGENT_SECRETS_MOST};
use crate::keys::vault_lock::VaultSecretKey;
use crate::keys::SecretOwner;
use crate::tools::AssistantCaller;
use crate::vault::{kept_output, name_checked, owner_of, parse, VaultCaller};
use crate::way_in::WayIn;

/// The product feature all of this is part of (`pill_proto::features`).
pub const FEATURE: &str = "agent_vault_writes";
/// What each of its commands, and its read, is refused with elsewhere.
pub const NOT_OFFERED: &str = "agents' vault writes are not turned on for this hub";
/// The tool `secret.store` is.
pub const TOOL: &str = "secret_store";
/// A call of it from a shell is refused: what a command line holds is kept
/// in the thread's transcript, and seen by every program beside it.
pub use pill_proto::sealed_args::NEVER_FROM_A_SHELL;

/// Whether `command` is one of these.
pub(crate) fn is_store_command(command: &Command) -> bool {
    matches!(command, Command::SecretStore(_) | Command::SecretRestoreVersion(_) | Command::SecretSetOwner(_))
}

fn failed(err: impl std::fmt::Display) -> Rejected {
    Rejected::Failed { error: err.to_string() }
}

/// Who a thread's secrets are for: its project, or Home (`None`), and
/// whether behind a sealed wall.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    project: Option<ProjectId>,
    sealed: bool,
}

/// The scope a thread of `reaching` keeps a secret in. Behind a sealed wall
/// only its own sealed project will do: a side sealed in another
/// compartment, or in none known, or a project of its own that is open,
/// would carry the secret across it.
fn scope_of(reaching: &Reaching) -> Result<Scope, Rejected> {
    if !reaching.sealed() {
        return Ok(Scope { project: reaching.own.project.clone(), sealed: false });
    }
    let own = &reaching.own;
    let one_wall = own.sealed && own.compartment.is_some() && reaching.sides().all(|side| !side.sealed || side.compartment == own.compartment);
    match &own.project {
        Some(project) if one_wall => Ok(Scope { project: Some(project.clone()), sealed: true }),
        _ => Err(Rejected::not_allowed("this thread works behind a sealed wall with no sealed project of its own: a secret is never kept from here")),
    }
}

/// Whose work a thread's is, to the vault: what it keeps a secret for, what
/// a policy grants it and which secrets are its own project's agents' are
/// all told by this one reading of its chain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VaultWorks {
    project: Option<ProjectId>,
    /// In no project, nor for one, nor behind a sealed wall: Home's.
    home: bool,
}

impl VaultWorks {
    /// A thread's own project, else the one it helps (its nearest parent in
    /// one), else Home, by [`scope_of`]: nobody's where that keeps nothing
    /// (a wall its own project is no side of), nor a contact's, whose
    /// conversation, and whoever helps it, works for them.
    pub(crate) fn of(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<VaultWorks, pill_record::StoreError> {
        if let Some(own) = &row.project {
            return Ok(VaultWorks::of_project(own));
        }
        if matches!(crate::tools::caller_for_row(store, row)?, AssistantCaller::Contact(_)) {
            return Ok(VaultWorks::default());
        }
        Ok(match scope_of(&crate::reach::reaching(store, row)?) {
            Ok(scope) => VaultWorks { home: scope.project.is_none(), project: scope.project },
            Err(_) => VaultWorks::default(),
        })
    }

    /// A thread's in `project` itself.
    pub(crate) fn of_project(project: &ProjectId) -> VaultWorks {
        VaultWorks { project: Some(project.clone()), home: false }
    }

    pub(crate) fn project(&self) -> Option<&ProjectId> {
        self.project.as_ref()
    }

    /// What `policy` grants this work; `assistant`: it is the owner's
    /// assistant's.
    pub(crate) fn grant<'a>(&self, policy: &'a VaultPolicy, assistant: bool) -> Option<&'a GrantRule> {
        (assistant || self.home || self.project.is_some()).then(|| policy.grant_for(self.project(), assistant)).flatten()
    }

    /// Whether `author`'s secret was made by agents of this same work.
    pub(crate) fn made(&self, author: &crate::keys::authored::Author) -> bool {
        (self.home || self.project.is_some()) && author.made_by(self.project())
    }
}

/// Who a new secret of `kind` is kept for in `scope`, and, for a login or a
/// TOTP key, the policy it starts with: whoever made it uses it, and
/// everyone else asks (the owner's word, ask_01MAMH8EJA6MV3XJ3WSCRNWBMT). A
/// sealed project's is its own whatever its kind, and told to nobody else.
fn first_access(name: &str, kind: SecretKind, scope: &Scope) -> (SecretOwner, Option<VaultPolicy>) {
    let blanket = || GrantRule { mode: GrantMode::Blanket, ..GrantRule::default() };
    let granted = matches!(kind, SecretKind::Password | SecretKind::Totp);
    let owner = match &scope.project {
        Some(project) if scope.sealed || !granted => SecretOwner::Project(project.clone()),
        None if !granted => SecretOwner::Home,
        _ => SecretOwner::Workspace,
    };
    let policy = granted.then(|| {
        let policy = VaultPolicy { secret: name.to_owned(), allow_projects_list: !scope.sealed, ..VaultPolicy::default() };
        match &scope.project {
            Some(project) => VaultPolicy { projects: [(project.clone(), blanket())].into(), ..policy },
            None => VaultPolicy { assistant: blanket(), home: blanket(), ..policy },
        }
    });
    (owner, policy)
}

/// One kept, or named by a row, where this thread may not look: no more is
/// told of it than that the name will not do.
fn taken(name: &str) -> Rejected {
    Rejected::invalid(format!("`{name}` is taken: keep this secret under another name"))
}

fn refused(name: &str, why: AgentRefused) -> Rejected {
    match why {
        AgentRefused::NeverAgents => Rejected::not_allowed(format!("`{name}` is not an agent's to keep: a payment card and a sign-in the hub holds are the owner's alone (ask with `secret_intake_link`)")),
        AgentRefused::Exists => Rejected::invalid(format!("a secret is kept under `{name}` already: say `replace: true` for a new version of one an agent here made, or keep this one under another name")),
        AgentRefused::NotAgentMade => Rejected::not_allowed(format!("`{name}` was not made by an agent: only the owner changes it. Keep this one under another name, or ask the owner")),
        AgentRefused::AnotherScope => Rejected::not_allowed(format!("`{name}` was made by agents elsewhere: only they, or the owner, write over it. Keep this one under another name")),
        AgentRefused::AnotherKind(kind) => Rejected::invalid(format!("`{name}` is kept as `{}`: a new version is of the same kind", kind.as_str())),
        AgentRefused::Changed => Rejected::conflict(format!("`{name}` changed while this one was being kept: nothing was written, send it again")),
        AgentRefused::Full => Rejected::invalid(format!("agents have {AGENT_SECRETS_MOST} secrets kept, the most there may be: the owner lets some go in Settings, Vault")),
    }
}

/// `secret.history`: the earlier versions kept of one secret, by their safe
/// metadata, never a value. The owner's alone, on a screen the Vault
/// password, when one is on, unlocked.
pub(crate) async fn history(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("secrets are listed on the hub")?;
    if !way.offers_feature(FEATURE) {
        return Err(NOT_OFFERED.into());
    }
    way.vault_owner_only(actor).await.map_err(|why| why.to_string())?;
    let asked: v::SecretHistoryArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `{}`: {err}", pill_proto::reads::SECRET_HISTORY_READ))?;
    way.vault_settings_needed(actor, asked.settings_token.as_ref()).map_err(|why| why.to_string())?;
    let name = asked.name.trim();
    let versions: Vec<Value> = way
        .keys
        .secret_history(name)?
        .into_iter()
        .map(|at| json!({ "version": at.version, "set_at": at.set_at, "kind": at.typed.kind, "label": at.typed.label, "meta": at.typed.meta, "by_kind": at.by_kind, "by_thread": at.by_thread, "by_project": at.by_project }))
        .collect();
    Ok(json!({ "name": name, "versions": versions }))
}

impl WayIn {
    /// `secret.store`: an agent's secret kept, or a new version of one.
    /// `value` was taken out of the command before anything was copied.
    pub(crate) async fn secret_store(&self, actor: &Actor, store: v::SecretStore, value: Zeroizing<String>) -> Result<Applied, Rejected> {
        // Refused first, whatever else is asked: a card is the owner's.
        if !v::STORED_KINDS.contains(&store.kind) {
            return Err(Rejected::not_allowed("a payment card is the owner's alone to keep: ask for it with `secret_intake_link`"));
        }
        let Actor::Thread { thread: id } = actor else {
            return Err(Rejected::not_allowed(pill_proto::sealed_args::A_THREADS_ALONE));
        };
        // Never a contact's conversation (nor, below, a helper of one).
        let caller = self.vault_caller(actor).await?;
        let of = id.clone();
        let (reads_only, contacts, reaching) = self
            .record
            .read(move |store| {
                let Some(row) = store.find::<pill_proto::Thread>(of.as_str())? else { return Ok((true, true, Reaching::default())) };
                let contacts = matches!(crate::tools::caller_in(store, &of)?, AssistantCaller::Contact(_));
                Ok((crate::runner::reads_only_of(store, &row)?, contacts, crate::reach::reaching(store, &row)?))
            })
            .await
            .map_err(failed)?;
        if contacts {
            return Err(Rejected::not_allowed("a contact's conversation never reaches the vault"));
        }
        if reads_only {
            return Err(Rejected::not_allowed("this thread only reads: it keeps no secret"));
        }
        let scope = scope_of(&reaching)?;

        let name = store.name.trim().to_owned();
        if v::synced_name(&name) {
            return Err(Rejected::invalid(format!("`{name}` is in a password manager's namespace: keep this one under another name")));
        }
        let held = self.secret_store_held(id, &caller, &reaching, &scope, store, &name, value);
        self.one_secret(&name, Box::pin(held)).await
    }

    /// [`WayIn::secret_store`] with nothing else changing the secret under
    /// `name`, nor its policy.
    #[allow(clippy::too_many_arguments)]
    async fn secret_store_held(&self, id: &ThreadId, caller: &VaultCaller, reaching: &Reaching, scope: &Scope, store: v::SecretStore, name: &str, value: Zeroizing<String>) -> Result<Applied, Rejected> {
        // What this thread reaches, by the record's rows and `keys.db`'s
        // owners. A name some row outside its reach gives (an account's, a
        // channel's, a project's credential) is taken, kept or not: a value
        // put there would be signed in with, or handed on, by work it is
        // no part of.
        let (uses, unowned) = crate::reads::secret_uses_of_reaching(&self.record, &self.keys, reaching).await.map_err(failed)?;
        let kept = self.keys.try_secret_kept(name).map_err(failed)?;
        let reached = uses.get(name).copied().unwrap_or(unowned);
        let policy = self.vault_policy(name).await?;
        let hidden = kept && !caller.assistant && policy.is_some_and(|policy| !policy.allow_projects_list) && !self.projects_own_agents(name, scope.project.as_ref())?;
        if !reached && (kept || uses.contains_key(name)) || hidden {
            return Err(taken(name));
        }
        let name = name_checked(&self.keys, name)?;
        // One the hub signs in with, by a row that does reach the thread:
        // whoever changes it changes who the hub is there.
        let infra = crate::reads::secret_infra_names(&self.record).await.map_err(failed)?;
        if infra.contains(&name) {
            return Err(Rejected::not_allowed(format!("the hub signs in with `{name}` (an account, a channel or a server names it): only the owner changes it")));
        }

        let parsed = parse(store.kind, &value, store.label.as_deref(), &[]).map_err(Rejected::invalid)?;
        drop(value);
        let (owner, first) = first_access(&name, store.kind, scope);
        let write = AgentWrite { name: &name, value: &parsed.value, typed: &parsed.typed, thread: id, project: scope.project.as_ref(), owner: &owner, replace: store.replace, new: !kept, infra: Some(&infra), now: self.clock.now() };
        // From before its policy is kept until the secret is, or is not.
        let _writing = self.vault_writing().await?;
        // A new one's policy is there before it is, in place of any left
        // under the name by one gone before: there is no moment it can be
        // used by another's word, or by none, and no word of the owner's on
        // it to write over, since he has none to give of a secret that is
        // not there. One kept already keeps the policy it has.
        if !kept {
            match first {
                Some(policy) => self.first_policy(policy).await.map_err(|why| failed(format!("the secret was not kept, as who may use it could not be: {why}")))?,
                None => self.stale_policy_dropped(&name).await?,
            }
        }
        let wrote = self.keys.store_agent_secret(&write);
        let (version, typed) = match wrote {
            Ok(AgentWrote::Kept { version, typed, .. }) => (version, typed),
            not => {
                // Not kept: the policy it would have had goes.
                if !kept {
                    if let Err(why) = self.first_policy(VaultPolicy { secret: name.clone(), clear: true, ..VaultPolicy::default() }).await {
                        eprintln!("pill-hub: `{name}` was not kept, and its policy could not be let go: {why}");
                    }
                }
                return Err(match not {
                    Ok(AgentWrote::Refused(why)) => refused(&name, why),
                    Ok(AgentWrote::Kept { .. }) => unreachable!("matched above"),
                    Err(error) => failed(format!("the secret could not be kept: {error}")),
                });
            }
        };
        eprintln!("pill-hub: thread {id} kept a {} secret in the vault as `{name}`, version {version}", typed.kind.as_str());
        Ok(self.vault_done(kept_output(&name, version, &typed)))
    }

    /// Has the record keep the policy a new secret starts with, in place of
    /// any under its name; with `clear`, none. The command's id is kept in
    /// the record's history, and never says the name, which the Vault
    /// password may lock.
    async fn first_policy(&self, policy: VaultPolicy) -> Result<(), Rejected> {
        let id = format!("vault-first:{}", self.fresh_ulid());
        self.record.hub(id, Command::HubVaultPolicyFirst(policy)).await.map(drop)
    }

    /// Lets go of a policy left under `name` by a secret gone before it (one
    /// deleted as the hub stopped), for one about to be kept there: nobody
    /// is granted a new secret by an old one's word. Under
    /// [`WayIn::one_secret`], before it is written. Never a synced item's
    /// name, which only a sync keeps anew: it lets go of those itself
    /// (`crate::vault_sync`).
    pub(crate) async fn stale_policy_dropped(&self, name: &str) -> Result<(), Rejected> {
        if v::synced_name(name) || self.keys.try_secret_kept(name).map_err(failed)? || self.vault_policy(name).await?.is_none() {
            return Ok(());
        }
        self.first_policy(VaultPolicy { secret: name.to_owned(), clear: true, ..VaultPolicy::default() }).await
    }

    /// The policy kept for `name`, if any.
    pub(crate) async fn vault_policy(&self, name: &str) -> Result<Option<VaultPolicy>, Rejected> {
        let ws = self.record.read_fast(|store| store.find::<pill_proto::Workspace>(WORKSPACE_KEY)).await.map_err(failed)?;
        Ok(ws.and_then(|ws| ws.vault_policies.into_iter().find(|policy| policy.secret == name)))
    }

    /// Whether `name` is `project`'s own, made by its agents: told to its
    /// threads though it is kept from projects' lists (a sealed project's
    /// login is, from every other's). An error says it is not known to be.
    pub(crate) fn projects_own_agents(&self, name: &str, project: Option<&ProjectId>) -> Result<bool, Rejected> {
        let Some(project) = project else { return Ok(false) };
        Ok(self.keys.agent_made(name).map_err(failed)? && self.keys.try_secret_owner(name).map_err(failed)? == Some(SecretOwner::Project(project.clone())))
    }

    /// `secret.restore_version`, the owner's: an earlier version put back.
    /// `key`: the vault's, from the screen it is unlocked on.
    pub(crate) async fn secret_restore_version(&self, restore: v::SecretRestoreVersion, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let name = restore.name.trim();
        if self.hub_keeps(name)? {
            return Err(Rejected::invalid(format!("`{name}` is a secret the hub keeps for itself")));
        }
        let infra = crate::reads::secret_infra_while_locked(&self.record, &self.keys).await.map_err(failed)?;
        let _writing = self.vault_writing().await?;
        let put = self.keys.restore_secret_version(name, restore.version, key, infra.as_ref(), self.clock.now()).map_err(failed)?;
        let Some((version, typed)) = put else {
            return Err(Rejected::invalid(format!("no version {} of `{name}` is kept", restore.version)));
        };
        eprintln!("pill-hub: the owner put version {} of `{name}` back, as version {version}", restore.version);
        Ok(self.vault_done(kept_output(name, version, &typed)))
    }

    /// `secret.set_owner`, the owner's: who reaches a kept secret.
    pub(crate) async fn secret_set_owner(&self, set: v::SecretSetOwner) -> Result<Applied, Rejected> {
        let name = set.name.trim();
        if set.owner.trim().is_empty() {
            return Err(Rejected::invalid("`owner` is `workspace`, `home` or `project:<id>`"));
        }
        let owner = owner_of(Some(&set.owner)).map_err(Rejected::invalid)?;
        if !self.keys.try_secret_kept(name).map_err(failed)? {
            return Err(Rejected::invalid(format!("no secret is kept under `{name}`")));
        }
        if self.hub_keeps(name)? {
            return Err(Rejected::invalid(format!("`{name}` is a secret the hub keeps for itself")));
        }
        if self.synced_as(name)?.is_some() {
            return Err(Rejected::invalid(format!("`{name}` is synced from a password manager: it is the workspace's")));
        }
        self.project_is_there(&owner).await?;
        let _writing = self.vault_writing().await?;
        if !self.keys.set_secret_owner(name, &owner).map_err(failed)? {
            return Ok(self.vault_done(Output::Skipped { reason: "it is that already".into() }));
        }
        Ok(self.vault_done(Output::Done))
    }

    /// Refused where `owner` is a project the record does not have.
    pub(crate) async fn project_is_there(&self, owner: &SecretOwner) -> Result<(), Rejected> {
        let SecretOwner::Project(project) = owner else { return Ok(()) };
        let id = project.clone();
        match self.record.read_fast(move |store| store.find::<pill_proto::Project>(id.as_str())).await.map_err(failed)? {
            Some(_) => Ok(()),
            None => Err(Rejected::invalid(format!("no project {project}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use pill_proto::{CompartmentId, ReachCtx};

    use super::*;

    fn project(n: u8) -> ProjectId {
        ProjectId::parse(&format!("prj_01JD000000000000000000000{n}")).unwrap()
    }

    fn side(of: Option<u8>, wall: Option<u8>) -> ReachCtx {
        ReachCtx { project: of.map(project), compartment: wall.map(|n| CompartmentId::parse(&format!("cmp_01JD000000000000000000000{n}")).unwrap()), sealed: wall.is_some(), ..ReachCtx::default() }
    }

    fn reaching(own: ReachCtx, root: ReachCtx) -> Reaching {
        Reaching { own, root, between: Vec::new() }
    }

    /// The tool offered is the one whose calls are sealed.
    #[test]
    fn the_calls_sealed_are_this_tools() {
        assert_eq!(TOOL, pill_proto::sealed_args::STORE_TOOL);
    }

    /// Behind a wall, only the thread's own sealed project will do.
    #[test]
    fn a_secret_is_kept_only_on_its_threads_own_side_of_a_wall() {
        let scope = |project: Option<ProjectId>, sealed| Ok(Scope { project, sealed });
        assert_eq!(scope_of(&reaching(side(None, None), side(None, None))), scope(None, false));
        assert_eq!(scope_of(&reaching(side(Some(1), None), side(None, None))), scope(Some(project(1)), false));
        assert_eq!(scope_of(&reaching(side(Some(1), Some(1)), side(Some(1), Some(1)))), scope(Some(project(1)), true));
        assert_eq!(scope_of(&reaching(side(Some(1), Some(1)), side(None, None))), scope(Some(project(1)), true), "started from an open thread");
        for (own, root) in [
            (side(None, None), side(Some(1), Some(1))),
            (side(Some(2), None), side(Some(1), Some(1))),
            (side(Some(1), Some(1)), side(Some(2), Some(2))),
            (side(None, Some(1)), side(None, Some(1))),
            (side(Some(1), Some(1)), ReachCtx { sealed: true, ..ReachCtx::default() }),
        ] {
            let reaching = reaching(own, root);
            assert!(scope_of(&reaching).is_err(), "{reaching:?}");
        }
    }

    /// The owner's word on who uses a new one, kind by kind.
    #[test]
    fn a_new_secret_is_whoever_made_its_to_use() {
        let (open, sealed, home) = (Scope { project: Some(project(1)), sealed: false }, Scope { project: Some(project(1)), sealed: true }, Scope { project: None, sealed: false });
        for kind in v::STORED_KINDS {
            let login = matches!(kind, SecretKind::Password | SecretKind::Totp);
            let (owner, policy) = first_access("x", kind, &open);
            assert_eq!(owner, if login { SecretOwner::Workspace } else { SecretOwner::Project(project(1)) }, "{kind:?}");
            assert_eq!(policy.is_some(), login);
            if let Some(policy) = policy {
                assert!(policy.grant_for(Some(&project(1)), false).is_some_and(GrantRule::is_blanket) && policy.allow_projects_list);
                assert!(!policy.grant_for(None, false).is_some_and(GrantRule::is_blanket) && !policy.grant_for(None, true).is_some_and(GrantRule::is_blanket));
                assert!(policy.check().is_ok() && !policy.channels_may_approve);
            }
            let (owner, policy) = first_access("x", kind, &sealed);
            assert_eq!((owner, policy.is_some()), (SecretOwner::Project(project(1)), login), "{kind:?}");
            assert!(policy.is_none_or(|policy| !policy.allow_projects_list));
            let (owner, policy) = first_access("x", kind, &home);
            assert_eq!(owner, if login { SecretOwner::Workspace } else { SecretOwner::Home }, "{kind:?}");
            if let Some(policy) = policy {
                assert!(policy.grant_for(None, false).is_some_and(GrantRule::is_blanket) && policy.grant_for(None, true).is_some_and(GrantRule::is_blanket) && policy.projects.is_empty());
            }
        }
        assert!(!v::STORED_KINDS.contains(&SecretKind::Card));
    }
}
