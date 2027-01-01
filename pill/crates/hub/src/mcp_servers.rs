//! The hub's side of the MCP servers it keeps (`mcp_server.*`;
//! `architecture/centralized-skills-and-mcp`).
//!
//! A secret's value is pasted by the member alone (a thread's call
//! carrying one is refused, `way_in::carries_pasted`), taken out of the
//! command before the record sees it and kept in the hub's key store under
//! `mcp/<id>/<name>` (the hub picks the id of a new server first, so its
//! secrets are named for it), never in the record, an event, a log or a
//! read. The record keeps each secret's name and where it is kept, and
//! takes only names under the server's own `mcp/<id>/`
//! (`pill_proto::mcp_secrets_check`).
//!
//! Every secret a command names without a value pasted with it is settled
//! here ([`WayIn::settle_mcp_secrets`]): a change's left without a name of
//! where it is kept is given the one the server keeps for it; each named
//! must be kept. A secret a server no longer names, or one removed with its
//! server, is dropped once the record took the change
//! (`way_in::drops_secrets`, `way_in::secret_refs_in`).
//!
//! `mcp_server.test` is tried here on the server's host node (Slice 3,
//! `pill_proto::wire::HUB_MCP_PROXY_FEATURE`, [`crate::mcp_proxy`]), and
//! what it found applied for the record to keep: the owner's alone, never
//! with a finding of the caller's own.

use pill_proto::{Actor, Applied, Command, McpServerId, McpServerRow, McpServerStatus, McpServerTest, McpTestOutcome, Rejected, RowKind, RowRef, SecretName};

use crate::way_in::WayIn;

/// Why another member is refused an MCP server's test.
const TEST_OWNER_ONLY: &str = "only the workspace's owner tries an MCP server";

fn failed(err: impl std::fmt::Display) -> Rejected {
    Rejected::Failed { error: err.to_string() }
}

impl WayIn {
    /// A thread's change of the skills the hub keeps is refused when the
    /// thread is held back from them (`tools::kept_from_skills`: a
    /// contact's conversation, one that only reads, or one with a sealed
    /// side; one the record does not know is too, and one it cannot read is
    /// to try again, `tools::SKILLS_UNCHECKED`), whichever way it sends it; else the record asks the member, as of
    /// any setting. An MCP server's change is no thread's at all: the way
    /// in refuses it before this (`unify_clean`; Integrations manages them).
    pub(crate) async fn skills_thread_check(&self, thread: pill_proto::ThreadId) -> Result<(), Rejected> {
        let id = thread.clone();
        let kept = self
            .record
            .read(move |store| match store.find::<pill_proto::Thread>(id.as_str())? {
                Some(row) => crate::tools::kept_from_skills(store, &row),
                None => Ok(true),
            })
            .await
            .map_err(|err| {
                eprintln!("pill-hub: whether thread {thread} may change skills could not be read: {err}");
                failed(crate::tools::SKILLS_UNCHECKED)
            })?;
        if kept {
            return Err(Rejected::invalid(crate::tools::SKILLS_REFUSED));
        }
        Ok(())
    }

    /// Settles the secrets an `mcp_server.add` or `.update` names with no
    /// value pasted (those pasted were kept and named already). Each one
    /// must be kept under the server's own `mcp/<id>/` (an add with no id
    /// yet has none): one named elsewhere is refused before the key store
    /// is asked of it, in the same words as one not kept, so a command
    /// never learns whether a secret it does not own is there. An add
    /// naming its own id is the member's alone.
    pub(crate) async fn settle_mcp_secrets(&self, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        let (server, secrets): (Option<McpServerId>, &mut Vec<SecretName>) = match command {
            Command::McpServerAdd(add) => {
                // An id only a member (or the hub) may choose, refused as
                // the record refuses it before the key store is asked:
                // another server's id never names whose secrets are kept.
                if add.id.is_some() && !matches!(actor, Actor::Member { .. } | Actor::Hub) {
                    return Err(Rejected::invalid(pill_record::CHOSEN_ID_REFUSED));
                }
                (add.id.clone(), &mut add.secrets)
            }
            Command::McpServerUpdate(update) => {
                let Some(secrets) = update.secrets.as_mut() else { return Ok(()) };
                let id = update.id.clone();
                let row = self.record.read(move |store| store.find::<McpServerRow>(id.as_str())).await.map_err(failed)?;
                let Some(row) = row else {
                    return Err(Rejected::not_found(RowRef::new(RowKind::McpServer, update.id.as_str())));
                };
                for secret in secrets.iter_mut().filter(|secret| secret.secret_ref.trim().is_empty()) {
                    if let Some(own) = row.secrets.iter().find(|own| own.name == secret.name.trim()) {
                        secret.secret_ref = own.secret_ref.clone();
                    }
                }
                (Some(update.id.clone()), secrets)
            }
            _ => return Ok(()),
        };
        let prefix = server.as_ref().map(pill_proto::mcp_secret_prefix);
        for secret in secrets.iter() {
            if secret.value.is_some() {
                return Err(Rejected::invalid("a secret's value is pasted by the member alone"));
            }
            let at = secret.secret_ref.trim();
            let own = prefix.as_deref().is_some_and(|prefix| at.starts_with(prefix) && at.len() > prefix.len());
            if !own || self.keys.secret(at).is_none() {
                return Err(Rejected::invalid(format!("`{}`: paste its value", secret.name.trim())));
            }
        }
        Ok(())
    }

    /// `mcp_server.test`: the owner's alone, of a server kept. Tried on
    /// its host node (`initialize`, then `tools/list`) through the hub's
    /// MCP servers ([`crate::mcp_proxy::McpHub::test`]), and what it found
    /// kept by the record (`result`, filled here alone: a caller that sends
    /// one is refused). A host offline, or on a pill.dev from before, is
    /// kept as offline, saying so.
    pub(crate) async fn mcp_server_test(&self, mut envelope: pill_proto::Envelope) -> Result<Applied, Rejected> {
        let Command::McpServerTest(test) = &envelope.command else {
            return Err(Rejected::invalid("not an MCP server's test"));
        };
        if test.result.is_some() {
            return Err(Rejected::invalid("what a test found is the hub's to say: send the server's id alone"));
        }
        // MCP servers are the member's, through Integrations
        // (`pill_proto::settings::HUMAN_ONLY_COMMANDS`): anyone else's test
        // is refused by the way in before it comes here, and again here.
        // No host is asked.
        if !matches!(envelope.actor, Actor::Member { .. }) {
            return Err(Rejected::MembersOnly { command: "mcp_server.test".to_owned() });
        }
        // It runs the server's command on a machine: the owner's alone.
        if crate::registry::is_other_member(&self.record, &envelope.actor).await.map_err(|error| Rejected::Failed { error })? {
            return Err(Rejected::not_allowed(TEST_OWNER_ONLY));
        }
        let id = test.id.clone();
        let at = id.clone();
        let row = self.record.read(move |store| store.find::<McpServerRow>(at.as_str())).await.map_err(failed)?;
        let Some(row) = row else {
            return Err(Rejected::not_found(RowRef::new(RowKind::McpServer, id.as_str())));
        };
        // Told again (an id the record took already: its answer was lost),
        // the record answers with its first result; nothing is tried again.
        let told = envelope.id.to_string();
        if self.record.read(move |store| store.recorded(&told)).await.map_err(failed)? {
            envelope.command = Command::McpServerTest(McpServerTest { id, result: Some(McpTestOutcome { status: McpServerStatus::Unchecked, tool_count: None, error: None }) });
            return self.apply_now(envelope).await;
        }
        let found = match self.mcp.get() {
            Some(mcp) => mcp.test(&row).await,
            None => McpTestOutcome { status: McpServerStatus::Offline, tool_count: None, error: Some("This hub does not run MCP servers on their machines.".to_owned()) },
        };
        envelope.command = Command::McpServerTest(McpServerTest { id, result: Some(found) });
        self.apply_now(envelope).await
    }
}
