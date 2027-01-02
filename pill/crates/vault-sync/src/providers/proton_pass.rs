//! Proton Pass (VS-2D): logins read and written through Proton's official
//! `pass-cli`, on the hub, 24/7, with a vault-scoped personal access token.
//!
//! How a call runs:
//! - **One session per call**: a fresh session folder (`0700`, wiped when
//!   the call ends) named by `PROTON_PASS_SESSION_DIR`, its local key a
//!   random one in the environment (`PROTON_PASS_KEY_PROVIDER=env`), so no
//!   two sources (nor the hub's own keyring) ever share one; `pass-cli
//!   login` with the token in `PROTON_PASS_PERSONAL_ACCESS_TOKEN`, and a
//!   best-effort `pass-cli logout` at the end, so no server session outlives
//!   the call.
//! - **The token never on an argument list**: in the login run's
//!   environment alone; every later run has it taken out. Values written go
//!   on standard input (`item create login --from-template -`).
//! - **Agent tokens**: `PROTON_PASS_AGENT_REASON` is set on every run, so an
//!   agent's audited commands (view, create, update, trash) run too.
//!
//! What `pass-cli` (2.8) can and cannot do shapes the write-back:
//! - A pull reads each vault's logins whole in one call (`item list
//!   --show-secrets --output json`); an agent token, which may not, views
//!   each login in turn (`item view --output json`). No revision is carried:
//!   an item's revision is its keyed fingerprint ([`item_hash`]), what a
//!   write-back checks upstream against. A login listed but then not read
//!   (gone, or misread) leaves the pull never `complete`, so nothing live is
//!   taken as deleted.
//! - `item update` takes values only as `--field name=value` arguments, and
//!   never edits a TOTP key. So a patch writes the title and added urls
//!   alone; one that would change a username, password, TOTP key or note is
//!   refused (`pass_cli_cannot_update_secret_fields`) before anything is
//!   written, never put on an argument list. A url is only ever added by the
//!   CLI: a patch removing one is refused (`pass_cli_cannot_remove_urls`).
//! - A new login is created whole from a template on standard input. The
//!   template has no note field, so a new login with a note is refused
//!   (`pass_cli_cannot_write_notes`) before anything runs, never created
//!   without it. Its fingerprint is read back from what upstream then holds;
//!   a write that applied but could not be read back is still `Applied`
//!   (with no fingerprint), never retried into a duplicate.
//!   Both are said of a change before it is kept here too
//!   ([`VaultSyncAdapter::check_writeback_edit`]).
//! - A delete moves the item to Proton Pass's trash (`item trash`),
//!   recoverable there, never `item delete` (permanent). One in the trash is
//!   gone as far as Pill is told: never pulled, fetched or written to, and
//!   its delete is done.
//!
//! External ids are `<vault_id>:<item_id>`: a vault's id is the same under
//! every token, a share's is not (each token is given its own), so a source
//! whose token is changed keeps what it synced. A command takes the share's,
//! looked up by the vault's at each call. An id from before that
//! (`<share_id>:<item_id>`), its share the token's no more, and a bare
//! `<item_id>` are looked for in every vault. A share the token cannot open is
//! never read as an item gone (`share_not_found`): not where one item is asked
//! for, nor by a pull, which is refused where a vault its scope names is none
//! of the token's, and else says which vaults it read
//! ([`PullBatch::vaults_listed`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use zeroize::{Zeroize, Zeroizing};

use super::private_home::PrivateHome;
use crate::cli::{CliOutput, CliSpec, CommandRunner, SystemCommandRunner};
use crate::*;

/// The CLI's name on the path.
pub const PASS_CLI: &str = "pass-cli";
/// Where `pass-cli login` reads a personal access token.
pub const PAT_ENV: &str = "PROTON_PASS_PERSONAL_ACCESS_TOKEN";
const SESSION_DIR_ENV: &str = "PROTON_PASS_SESSION_DIR";
const KEY_PROVIDER_ENV: &str = "PROTON_PASS_KEY_PROVIDER";
const ENCRYPTION_KEY_ENV: &str = "PROTON_PASS_ENCRYPTION_KEY";
const AGENT_REASON_ENV: &str = "PROTON_PASS_AGENT_REASON";
/// What an agent token's audit log says each run was for.
const AGENT_REASON: &str = "Pill vault sync";
/// Never inherited by a run: another session's token or extra password,
/// or what would point it elsewhere (another environment, extra headers,
/// a keyring, experimental features).
const INHERITED_ENV: [&str; 8] = [
    PAT_ENV,
    "PROTON_PASS_EXTRA_PASSWORD",
    "PROTON_PASS_EXTRA_PASSWORD_FILE",
    "PROTON_PASS_ENVIRONMENT",
    "PROTON_PASS_CLI_EXTRA_HEADERS",
    "PROTON_PASS_LINUX_KEYRING",
    "PROTON_PASS_EXPERIMENTAL_FEATURES",
    "PROTON_PASS_APP_HEADER",
];
/// Set on every run (each read by `pass-cli` as present or not).
const QUIET_ENV: [&str; 2] = ["PROTON_PASS_DISABLE_TELEMETRY", "PROTON_PASS_NO_UPDATE_CHECK"];

const LOGIN_TIMEOUT: Duration = Duration::from_secs(90);
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const LIST_TIMEOUT: Duration = Duration::from_secs(120);

/// A share whose policy hides its items' values: skipped, the pull then
/// never `complete`.
const HIDDEN_BY_POLICY: &str = "hidden_by_policy";
/// `--show-secrets` refused to an agent token: each login viewed instead.
const AGENT_SESSION: &str = "agent_session";
/// An item id found in more than one vault, with nothing to tell which.
const AMBIGUOUS_ITEM: &str = "ambiguous_item_id";
/// `item trash` of one in the trash already.
const ALREADY_TRASHED: &str = "already_trashed";
/// A new login with a note (the create template has no note field).
pub const NOTES_REFUSED: &str = "pass_cli_cannot_write_notes";
/// A patch that would put a value on an argument list.
pub const SECRET_UPDATE_REFUSED: &str = "pass_cli_cannot_update_secret_fields";
/// A patch that removes a url (the CLI only adds them).
pub const URL_REMOVAL_REFUSED: &str = "pass_cli_cannot_remove_urls";

/// Proton Pass's adapter: `pass-cli` run by its runner.
#[derive(Clone)]
pub struct ProtonPassAdapter {
    runner: Arc<dyn CommandRunner>,
}

impl Default for ProtonPassAdapter {
    /// The system's runner, as it comes: the hub's own secrets
    /// ([`crate::cli::PILL_SECRET_ENV`]) taken out of every run.
    fn default() -> ProtonPassAdapter {
        ProtonPassAdapter { runner: Arc::new(SystemCommandRunner::default()) }
    }
}

impl std::fmt::Debug for ProtonPassAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProtonPassAdapter").finish_non_exhaustive()
    }
}

impl ProtonPassAdapter {
    /// With `runner` (a test's script).
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> ProtonPassAdapter {
        ProtonPassAdapter { runner }
    }

    async fn pull_in(&self, session: &Session<'_>, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let vaults = session.vaults().await?;
        // Of all it opens, whatever the source leaves out.
        let open: Vec<OpenVault> = vaults.iter().map(|vault| OpenVault { ids: vault.ids().collect(), name: vault.name.trim().to_owned() }).collect();
        let mut chosen: Vec<&VaultEntry> = match setting(&req.settings, "vault") {
            Some(wanted) => vec![pick_vault(&vaults, wanted).ok_or_else(|| SyncError::Invalid("unknown_vault".into()))?],
            None => vaults.iter().collect(),
        };
        if !req.scope.vaults.is_empty() {
            let named = |name: &str, vault: &VaultEntry| vault.name.trim().eq_ignore_ascii_case(name);
            // One named that is not there: the token opens it no more, or it
            // was renamed. Nothing is read; what is open tells which it was.
            let named_lost: Vec<String> = req.scope.vaults.iter().map(|name| name.trim()).filter(|name| !name.is_empty() && !chosen.iter().any(|vault| named(name, vault))).map(str::to_owned).collect();
            if !named_lost.is_empty() {
                return Err(SyncError::VaultsLost { named: named_lost, open });
            }
            chosen.retain(|vault| req.scope.vaults.iter().any(|name| named(name.trim(), vault)));
        }
        let mut items = Vec::new();
        let mut complete = true;
        let mut listed = BTreeSet::new();
        let mut read_whole = |vault: &VaultEntry| listed.extend(vault.ids());
        // An agent token may not list values: once refused, every vault is
        // read item by item.
        let mut agent = false;
        let take = |view: ViewItem, items: &mut Vec<ExternalItem>| {
            // Trashed since it was listed: gone, as one deleted is.
            if is_trashed(&view) {
                return;
            }
            if let Some(item) = to_external(view, &vaults, &req.secrets.salt) {
                if scope_takes(&req.scope, &item) {
                    items.push(item);
                }
            }
        };
        for vault in chosen {
            // One whose id is not one is never put on a command line: left
            // out, and nothing of it taken as deleted.
            if cli_id(&vault.share_id).is_err() {
                complete = false;
                continue;
            }
            if !agent {
                match session.list_logins_whole(&vault.share_id).await {
                    Ok(views) => {
                        for view in views {
                            take(view, &mut items);
                        }
                        read_whole(vault);
                        continue;
                    }
                    Err(SyncError::Provider(code)) if code == AGENT_SESSION => agent = true,
                    Err(SyncError::Provider(code)) if code == HIDDEN_BY_POLICY => {
                        complete = false;
                        continue;
                    }
                    Err(err) => return Err(err),
                }
            }
            let mut whole = true;
            for summary in session.list_logins(&vault.share_id).await? {
                let share_id = if summary.share_id.trim().is_empty() { vault.share_id.as_str() } else { summary.share_id.trim() };
                match session.view(share_id, summary.id.trim()).await {
                    Ok(view) => take(view, &mut items),
                    // Listed but not read (gone since, misread, or of an id
                    // that is not one): left out, and never taken as deleted.
                    Err(SyncError::NotFound) => whole = false,
                    Err(SyncError::Invalid(code)) if code == BAD_ID => whole = false,
                    Err(SyncError::Provider(code)) if code == HIDDEN_BY_POLICY => {
                        whole = false;
                        break;
                    }
                    Err(err) => return Err(err),
                }
            }
            if whole {
                read_whole(vault);
            }
            complete &= whole;
        }
        Ok(PullBatch { items, complete, truncated: false, supports_writeback: None, vaults_listed: Some(listed), vaults_open: Some(open.into_iter().flat_map(|vault| vault.ids).collect()), not_kept: Vec::new() })
    }

    /// The item an external id names: its share now, its id and what
    /// upstream holds. Its vault is the one of that id (or, from before ids
    /// were a vault's, of that share); one the token has no such vault of, and
    /// a bare item id, is looked for in every vault, first in `vault` (as its
    /// last pull named it), and refused where several hold it.
    async fn locate(&self, session: &Session<'_>, vaults: &[VaultEntry], external_id: &str, vault: Option<&str>) -> Result<(String, String, ViewItem), SyncError> {
        let external_id = external_id.trim();
        if external_id.is_empty() {
            return Err(SyncError::Invalid("empty_external_id".into()));
        }
        let (prefix, item_id) = match external_id.split_once(':') {
            Some((prefix, item_id)) => (Some(prefix.trim()), item_id.trim()),
            None => (None, external_id),
        };
        if prefix.is_some_and(str::is_empty) || item_id.is_empty() {
            return Err(SyncError::Invalid(BAD_ID.into()));
        }
        // Refused before a run, as an id an ask or a row gave.
        prefix.map_or(Ok(""), cli_id).and(cli_id(item_id))?;
        if let Some(named) = prefix.and_then(|prefix| vault_of_prefix(vaults, prefix)) {
            let view = session.view(&named.share_id, item_id).await?;
            return Ok((named.share_id.clone(), item_id.to_owned(), view));
        }
        let usable = || vaults.iter().filter(|vault| cli_id(&vault.share_id).is_ok());
        let hinted = vault.map(str::trim).filter(|wanted| !wanted.is_empty()).and_then(|wanted| {
            // Two vaults of one name tell nothing.
            let mut named = usable().filter(|vault| vault.share_id == wanted || vault.vault_id == wanted || vault.name.trim().eq_ignore_ascii_case(wanted));
            named.next().filter(|_| named.next().is_none())
        });
        let mut found: Option<(String, String, ViewItem)> = None;
        if let Some(first) = hinted {
            match session.view(&first.share_id, item_id).await {
                Ok(view) => return Ok((first.share_id.clone(), item_id.to_owned(), view)),
                Err(SyncError::NotFound) => {}
                Err(err) => return Err(err),
            }
        }
        for vault in usable().filter(|vault| hinted.is_none_or(|first| first.share_id != vault.share_id)) {
            match session.view(&vault.share_id, item_id).await {
                Ok(_) if found.is_some() => return Err(SyncError::Provider(AMBIGUOUS_ITEM.into())),
                Ok(view) => found = Some((vault.share_id.clone(), item_id.to_owned(), view)),
                Err(SyncError::NotFound) => {}
                Err(err) => return Err(err),
            }
        }
        found.ok_or(SyncError::NotFound)
    }

    /// [`Self::locate`], an item in none of the token's vaults told apart from
    /// one gone: where its own vault is not one of them it may well be there
    /// still (`share_not_found`).
    async fn locate_or_share_gone(&self, session: &Session<'_>, vaults: &[VaultEntry], external_id: &str, vault: Option<&str>) -> Result<(String, String, ViewItem), SyncError> {
        self.locate(session, vaults, external_id, vault).await.map_err(|err| match external_id.trim().split_once(':') {
            Some((prefix, _)) if err == SyncError::NotFound && vault_of_prefix(vaults, prefix.trim()).is_none() => SyncError::Provider(SHARE_NOT_FOUND.into()),
            _ => err,
        })
    }

    async fn jit_in(&self, session: &Session<'_>, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let vaults = session.vaults().await?;
        let (_, _, view) = self.locate_or_share_gone(session, &vaults, &req.external_id, req.vault.as_deref()).await?;
        if is_trashed(&view) {
            return Err(SyncError::NotFound);
        }
        let item = to_external(view, &vaults, &req.secrets.salt).ok_or(SyncError::NotFound)?;
        Ok(Zeroizing::new(item))
    }

    async fn push_in(&self, session: &Session<'_>, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let vaults = session.vaults().await?;
        match req.op {
            WritebackOp::Delete => self.delete_in(session, &vaults, req).await,
            WritebackOp::Upsert if req.item.external_id.trim().is_empty() => self.create_in(session, &vaults, req).await,
            WritebackOp::Upsert => self.update_in(session, &vaults, req).await,
        }
    }

    async fn create_in(&self, session: &Session<'_>, vaults: &[VaultEntry], req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let item = &req.item;
        let title = item.label.trim();
        if title.is_empty() {
            return Err(SyncError::Invalid("empty_label".into()));
        }
        let share_id = target_share(vaults, req)?;
        let totp = item.totp_uri.as_deref().and_then(|uri| normalize_totp(uri, title)).map(Zeroizing::new);
        let urls = dedup_urls(&item.urls);
        let template = LoginTemplate {
            title,
            username: non_empty(item.username.trim()),
            email: None,
            password: non_empty(&item.password),
            totp_uri: totp.as_deref().map(String::as_str),
            urls: urls.iter().map(String::as_str).collect(),
            extra_fields: Vec::new(),
        };
        let input = Zeroizing::new(serde_json::to_vec(&template).map_err(|_| SyncError::Invalid("unwritable_item".into()))?);
        drop(template);
        let out = session.run(session.spec(["item", "create", "login", &share_flag(&share_id)?, "--from-template", "-"], CALL_TIMEOUT).stdin(input), Stage::Write).await?;
        let item_id = created_id(&out)?;
        Ok(self.applied(session, vaults, &share_id, &item_id, &req.secrets.salt).await)
    }

    async fn update_in(&self, session: &Session<'_>, vaults: &[VaultEntry], req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let (share_id, item_id, view) = self.locate_or_share_gone(session, vaults, &req.item.external_id, req.item.vault.as_deref()).await?;
        if is_trashed(&view) {
            return Err(SyncError::NotFound);
        }
        let upstream = to_external(view, vaults, &req.secrets.salt).ok_or(SyncError::NotFound)?;
        if req.base_revision.as_deref() != Some(upstream.external_hash.as_str()) {
            return Ok(PushOutcome::Conflict { upstream });
        }
        let fields = patch_fields(&upstream, &req.item, &req.changed)?;
        if fields.is_empty() {
            return Ok(PushOutcome::Applied { external_id: upstream.external_id.clone(), new_hash: upstream.external_hash.clone(), updated_at: upstream.external_updated_at });
        }
        let mut args = vec!["item".to_owned(), "update".into(), share_flag(&share_id)?, item_flag(&item_id)?];
        for field in fields {
            args.push("--field".into());
            args.push(field);
        }
        session.run(session.spec(args, CALL_TIMEOUT), Stage::Write).await?;
        Ok(self.applied(session, vaults, &share_id, &item_id, &req.secrets.salt).await)
    }

    async fn delete_in(&self, session: &Session<'_>, vaults: &[VaultEntry], req: &PushRequest) -> Result<PushOutcome, SyncError> {
        if req.item.external_id.trim().is_empty() {
            return Err(SyncError::Invalid("empty_external_id".into()));
        }
        let deleted = |external_id: String| Ok(PushOutcome::Applied { external_id, new_hash: String::new(), updated_at: None });
        let asked = req.item.external_id.trim();
        let (share_id, item_id, view) = match self.locate_or_share_gone(session, vaults, asked, req.item.vault.as_deref()).await {
            Ok(found) => found,
            // Already gone upstream: nothing left to delete. (Never one whose
            // vault the token cannot open.)
            Err(SyncError::NotFound) => return deleted(asked.to_owned()),
            Err(err) => return Err(err),
        };
        // In the trash already, whatever it was when last synced.
        if is_trashed(&view) {
            return deleted(external_id_of(vaults, &view.vault_id, &share_id, &item_id));
        }
        let upstream = to_external(view, vaults, &req.secrets.salt).ok_or(SyncError::NotFound)?;
        if req.base_revision.as_deref() != Some(upstream.external_hash.as_str()) {
            return Ok(PushOutcome::Conflict { upstream });
        }
        match session.run(session.spec(["item", "trash", &share_flag(&share_id)?, &item_flag(&item_id)?], CALL_TIMEOUT), Stage::ItemTrash).await {
            Ok(_) => {}
            // Trashed there since it was read.
            Err(SyncError::Provider(code)) if code == ALREADY_TRASHED => {}
            // Said to be gone since it was read: done only if it is, never
            // where the server refused the request for something else.
            Err(SyncError::NotFound) => match session.view(&share_id, &item_id).await {
                Err(SyncError::NotFound) => {}
                Ok(view) if is_trashed(&view) => {}
                Ok(_) => return Err(SyncError::Provider(CLI_FAILED.into())),
                Err(err) => return Err(err),
            },
            Err(err) => return Err(err),
        }
        deleted(upstream.external_id.clone())
    }

    /// A write applied: what upstream now holds, read back. One that cannot
    /// be read back (a timeout, a rate limit) is applied all the same, with
    /// no fingerprint: an error would have it retried (a second login
    /// created, a patch taken for a conflict).
    async fn applied(&self, session: &Session<'_>, vaults: &[VaultEntry], share_id: &str, item_id: &str, salt: &[u8]) -> PushOutcome {
        let unread = || PushOutcome::Applied { external_id: external_id_of(vaults, "", share_id, item_id), new_hash: String::new(), updated_at: None };
        let Ok(view) = session.view(share_id, item_id).await else { return unread() };
        match to_external(view, vaults, salt) {
            Some(written) => PushOutcome::Applied { external_id: written.external_id.clone(), new_hash: written.external_hash.clone(), updated_at: written.external_updated_at },
            None => unread(),
        }
    }
}

#[async_trait]
impl VaultSyncAdapter for ProtonPassAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::ProtonPass
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { supports_writeback: true, supports_jit: true, supports_hub_cloud: true, supports_machine_local: false, default_locality: SyncLocality::Hub }
    }

    /// What its patch would refuse of the change ([`patch_fields`]), before
    /// anything is kept: a name and urls added are all it writes.
    fn check_writeback_edit(&self, settings: &BTreeMap<String, String>, existing: &ExternalItem, wanted: &ExternalItem, changed: &BTreeSet<pill_proto::vault::ItemField>) -> Result<(), SyncError> {
        use pill_proto::vault::ItemField;
        self.edits_existing(settings)?;
        patch_fields(existing, wanted, changed)?;
        // `existing` may hold a change of these never written (from before
        // it was refused): not as last synced, it is not upstream's.
        if [ItemField::Username, ItemField::Password, ItemField::TotpUri, ItemField::Notes].iter().any(|field| changed.contains(field)) {
            return Err(SyncError::Invalid(SECRET_UPDATE_REFUSED.into()));
        }
        Ok(())
    }

    fn check_writeback_create(&self, settings: &BTreeMap<String, String>, wanted: &ExternalItem) -> Result<(), SyncError> {
        if !self.writes_back(settings) {
            return Err(SyncError::ReadOnly);
        }
        creatable(wanted)
    }

    async fn probe(&self, ctx: &ProbeContext) -> ProbeResult {
        let caps = self.capabilities();
        let probe = |state: ProbeState, detail: Option<&str>| ProviderProbe { provider: VaultProvider::ProtonPass, state, detail: detail.map(str::to_owned), supports_writeback: caps.supports_writeback, node: None };
        // A hub-only manager: on a machine (or in its sandbox) it never runs.
        if !ctx.on_hub {
            return probe(ProbeState::Unavailable, None);
        }
        match self.runner.which(PASS_CLI) {
            Some(_) => probe(ProbeState::Ready, None),
            None => probe(ProbeState::Missing, Some("pass_cli_missing")),
        }
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let token = personal_access_token(&req.secrets)?;
        let session = Session::open(self.runner.as_ref(), &token).await?;
        drop(token);
        let result = self.pull_in(&session, req).await;
        session.close().await;
        result
    }

    async fn push(&self, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        refuse_unwritable(req)?;
        let token = personal_access_token(&req.secrets)?;
        let session = Session::open(self.runner.as_ref(), &token).await?;
        drop(token);
        let result = self.push_in(&session, req).await;
        session.close().await;
        result
    }

    async fn jit_fetch(&self, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let token = personal_access_token(&req.secrets)?;
        let session = Session::open(self.runner.as_ref(), &token).await?;
        drop(token);
        let result = self.jit_in(&session, req).await;
        session.close().await;
        result
    }
}

/// What no `pass-cli` run could write, refused before any runs: a new
/// login with a note (the create template has none) or without a title.
fn refuse_unwritable(req: &PushRequest) -> Result<(), SyncError> {
    let creating = req.op == WritebackOp::Upsert && req.item.external_id.trim().is_empty();
    if creating { creatable(&req.item) } else { Ok(()) }
}

/// Whether `item` can be made upstream: one with no note, and a title.
fn creatable(item: &ExternalItem) -> Result<(), SyncError> {
    if item.notes.as_deref().is_some_and(|notes| !notes.trim().is_empty()) {
        return Err(SyncError::Invalid(NOTES_REFUSED.into()));
    }
    if item.label.trim().is_empty() {
        return Err(SyncError::Invalid("empty_label".into()));
    }
    Ok(())
}

/// The source's personal access token: the credential as it is, or a JSON
/// object's `pat`, `token`, `access_token` or `personal_access_token`; a
/// `PROTON_PASS_PERSONAL_ACCESS_TOKEN=` prefix (as `pass-cli agent create`
/// prints it) taken off. None, or one that cannot be a token: refused.
pub(crate) fn personal_access_token(secrets: &SourceSecrets) -> Result<Zeroizing<String>, SyncError> {
    let raw = secrets.credential.as_ref().ok_or(SyncError::BadCredential)?;
    let raw = raw.trim();
    let token: Zeroizing<String> = if raw.starts_with('{') {
        let mut json: CredentialJson = serde_json::from_str(raw).map_err(|_| SyncError::BadCredential)?;
        let found = [&mut json.pat, &mut json.token, &mut json.access_token, &mut json.personal_access_token].into_iter().find_map(|value| value.take().filter(|v| !v.trim().is_empty()));
        Zeroizing::new(found.ok_or(SyncError::BadCredential)?)
    } else {
        Zeroizing::new(raw.to_owned())
    };
    let bare = token.trim();
    let bare = bare.strip_prefix(PAT_ENV).and_then(|rest| rest.strip_prefix('=')).unwrap_or(bare).trim();
    if bare.is_empty() || bare.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(SyncError::BadCredential);
    }
    Ok(Zeroizing::new(bare.to_owned()))
}

#[derive(serde::Deserialize, Default)]
struct CredentialJson {
    #[serde(default)]
    pat: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    personal_access_token: Option<String>,
}

impl Drop for CredentialJson {
    fn drop(&mut self) {
        for value in [&mut self.pat, &mut self.token, &mut self.access_token, &mut self.personal_access_token].into_iter().flatten() {
            value.zeroize();
        }
    }
}

/// Where a failed run was: what its error is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Login,
    Read,
    Write,
    /// `item view` of one item, in a vault the token lists.
    ItemView,
    /// `item trash` of one item, in a vault the token lists.
    ItemTrash,
}

/// A failure read as no other.
const CLI_FAILED: &str = "pass_cli_failed";

/// A failed run's fixed error, read from what it printed (never carried).
fn classify(out: &CliOutput, stage: Stage) -> SyncError {
    let mut text = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&out.stdout).to_ascii_lowercase());
    // Phrases anywhere; short codes only as whole words, so an id in the
    // message (base64, `ab401Xy`) is never read as one.
    let has = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    let word = |words: &[&str]| words.iter().any(|w| has_word(&text, w));
    // What Proton's server answers of one item it does not have: 422 once
    // it was deleted for good, 400 for an id it never gave. The status alone
    // says nothing of an item, nor does what `view` and `trash` begin every
    // failure with.
    let item_refused = || word(&["422", "400"]) && has(&["error fetching item"]);
    let err = if word(&["429"]) || has(&["too many requests", "rate limit", "rate-limit"]) {
        SyncError::Provider("rate_limited".into())
    } else if has(&["not allowed with an agent session"]) {
        SyncError::Provider(AGENT_SESSION.into())
    } else if has(&["not included in your current plan", "not allowed to use the cli"]) {
        SyncError::Unavailable("this Proton plan has no CLI access".into())
    } else if has(&["not allowed by policy"]) {
        SyncError::Provider(HIDDEN_BY_POLICY.into())
    } else if has(&["timed out", "timeout"]) {
        SyncError::TimedOut
    } else if word(&["2fa"]) || has(&["session has been invalidated", "there is no session", "not logged in", "session lock", "extra password", "two-factor"]) {
        SyncError::Locked
    } else if word(&["401", "403"]) || has(&["personal access token", "access token", "unauthorized", "unauthorised", "expired", "revoked", "invalid token", "invalid credentials"]) {
        SyncError::BadCredential
    } else if word(&["dns"]) || has(&["network", "connection refused", "connection reset", "unreachable"]) {
        SyncError::Provider("network_error".into())
    } else if stage == Stage::Login {
        SyncError::BadCredential
    } else if has(&["share with id", "reason: notexists"]) {
        // The vault, not the item: read before what names an item, so a
        // token's share gone is never a login deleted. Only what says it is
        // not there: `error retrieving share` begins every failure to look
        // one up, a server's passing one too.
        SyncError::Provider(SHARE_NOT_FOUND.into())
    } else if stage == Stage::ItemTrash && has(&["must be in active state to be trashed", "current state: trashed"]) {
        SyncError::Provider(ALREADY_TRASHED.into())
    } else if has(&["item not found", "item does not exist", "no item found"]) || (matches!(stage, Stage::ItemView | Stage::ItemTrash) && item_refused()) {
        // Only what names an item as missing: a delete takes it as done.
        SyncError::NotFound
    } else {
        SyncError::Provider(CLI_FAILED.into())
    };
    text.zeroize();
    err
}

/// Whether `word` is in `text` with no letter or digit either side.
fn has_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    text.match_indices(word).any(|(at, _)| {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(at + word.len()).copied();
        !before.is_some_and(|b| b.is_ascii_alphanumeric()) && !after.is_some_and(|b| b.is_ascii_alphanumeric())
    })
}

/// A call's own session folder.
fn session_dir() -> Result<PrivateHome, SyncError> {
    PrivateHome::new(&std::env::temp_dir(), "pill-proton-pass").map_err(|_| SyncError::Provider("session_dir_failed".into()))
}

/// Why an id is not put on a command line.
const BAD_ID: &str = "bad_external_id";

/// A share's or an item's id as `pass-cli` may be given it: Proton's are
/// base64url, so one in 64 begins with `-`, which is taken: an id is only
/// ever put on a command line in one argument with its option's name
/// ([`share_flag`], [`item_flag`]). Whatever else came from upstream, a row or
/// an ask is refused before it is on one.
fn cli_id(id: &str) -> Result<&str, SyncError> {
    let fits = (1..=256).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='));
    if fits { Ok(id) } else { Err(SyncError::Invalid(BAD_ID.into())) }
}

/// One argument, name and value together: the value is never read as an
/// option of its own.
fn share_flag(share_id: &str) -> Result<String, SyncError> {
    cli_id(share_id).map(|id| format!("--share-id={id}"))
}

fn item_flag(item_id: &str) -> Result<String, SyncError> {
    cli_id(item_id).map(|id| format!("--item-id={id}"))
}

/// 32 random bytes as hex: the session's local key, from the system's
/// CSPRNG alone. Without it there is no session.
fn random_key() -> Result<Zeroizing<String>, SyncError> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut bytes[..]).map_err(|_| SyncError::Provider("no_randomness".into()))?;
    let mut hex = Zeroizing::new(String::with_capacity(64));
    for byte in bytes.iter() {
        for digit in [byte >> 4, byte & 15] {
            hex.push(char::from_digit(digit.into(), 16).unwrap_or_default());
        }
    }
    Ok(hex)
}

/// One logged-in `pass-cli` session, for one call.
struct Session<'r> {
    runner: &'r dyn CommandRunner,
    dir: PrivateHome,
    key: Zeroizing<String>,
}

impl<'r> Session<'r> {
    /// Logs in with `token` (in the login run's environment alone).
    async fn open(runner: &'r dyn CommandRunner, token: &Zeroizing<String>) -> Result<Session<'r>, SyncError> {
        let session = Session { runner, dir: session_dir()?, key: random_key()? };
        let mut login = session.spec(["login"], LOGIN_TIMEOUT);
        login.env_remove.retain(|key| key != PAT_ENV);
        let login = login.env(PAT_ENV, token.clone());
        session.run(login, Stage::Login).await?;
        Ok(session)
    }

    /// `pass-cli` with `args`, in this session.
    fn spec<I, S>(&self, args: I, timeout: Duration) -> CliSpec
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut spec = CliSpec::new(PASS_CLI, args)
            .env(SESSION_DIR_ENV, Zeroizing::new(self.dir.path.to_string_lossy().into_owned()))
            .env(KEY_PROVIDER_ENV, Zeroizing::new("env".into()))
            .env(ENCRYPTION_KEY_ENV, self.key.clone())
            .env(AGENT_REASON_ENV, Zeroizing::new(AGENT_REASON.into()))
            .timeout(timeout);
        for key in QUIET_ENV {
            spec = spec.env(key, Zeroizing::new("1".into()));
        }
        for key in INHERITED_ENV {
            spec = spec.env_remove(key);
        }
        spec
    }

    async fn run(&self, spec: CliSpec, stage: Stage) -> Result<CliOutput, SyncError> {
        let out = self.runner.run(&spec).await.map_err(SyncError::from)?;
        if !out.success() {
            return Err(classify(&out, stage));
        }
        Ok(out)
    }

    async fn json<T: DeserializeOwned>(&self, spec: CliSpec) -> Result<T, SyncError> {
        self.json_at(spec, Stage::Read).await
    }

    async fn json_at<T: DeserializeOwned>(&self, spec: CliSpec, stage: Stage) -> Result<T, SyncError> {
        self.run(spec, stage).await?.stdout_json()
    }

    async fn vaults(&self) -> Result<Vec<VaultEntry>, SyncError> {
        let list: VaultList = self.json(self.spec(["vault", "list", "--output", "json"], LIST_TIMEOUT)).await?;
        Ok(list.vaults.into_iter().filter(|vault| !vault.share_id.trim().is_empty()).collect())
    }

    /// A vault's active logins, values and all, in one run.
    async fn list_logins_whole(&self, share_id: &str) -> Result<Vec<ViewItem>, SyncError> {
        let list: WholeList = self.json(self.spec(["item", "list", &share_flag(share_id)?, "--filter-type", "login", "--filter-state", "active", "--output", "json", "--show-secrets"], LIST_TIMEOUT)).await?;
        Ok(list.items)
    }

    async fn list_logins(&self, share_id: &str) -> Result<Vec<ItemSummary>, SyncError> {
        let list: ItemList = self.json(self.spec(["item", "list", &share_flag(share_id)?, "--filter-type", "login", "--filter-state", "active", "--output", "json"], LIST_TIMEOUT)).await?;
        Ok(list.items.into_iter().filter(|item| !item.id.trim().is_empty() && item.item_type.as_deref().is_none_or(|kind| kind.eq_ignore_ascii_case("login"))).collect())
    }

    async fn view(&self, share_id: &str, item_id: &str) -> Result<ViewItem, SyncError> {
        let view: ViewOutput = self.json_at(self.spec(["item", "view", &share_flag(share_id)?, &item_flag(item_id)?, "--output", "json"], CALL_TIMEOUT), Stage::ItemView).await?;
        Ok(view.item)
    }

    /// Ends the server's session (best effort); the folder goes with it.
    async fn close(self) {
        let _ = self.runner.run(&self.spec(["logout"], CALL_TIMEOUT)).await;
    }
}

#[derive(serde::Deserialize, Default)]
struct VaultList {
    #[serde(default)]
    vaults: Vec<VaultEntry>,
}

#[derive(serde::Deserialize, Default, Clone, Debug)]
struct VaultEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    share_id: String,
    #[serde(default)]
    vault_id: String,
}

impl VaultEntry {
    /// What an item of it may be kept under: its own id, and its share's
    /// (what an id from before begins with).
    fn ids(&self) -> impl Iterator<Item = String> {
        [&self.vault_id, &self.share_id].map(|id| id.trim().to_owned()).into_iter().filter(|id| !id.is_empty())
    }
}

#[derive(serde::Deserialize, Default)]
struct ItemList {
    #[serde(default)]
    items: Vec<ItemSummary>,
}

#[derive(serde::Deserialize, Default)]
struct ItemSummary {
    #[serde(default)]
    id: String,
    #[serde(default)]
    share_id: String,
    #[serde(default)]
    item_type: Option<String>,
}

/// `item list --show-secrets --output json`: every item whole.
#[derive(serde::Deserialize)]
struct WholeList {
    #[serde(default)]
    items: Vec<ViewItem>,
}

/// `item view --output json`: `{"item": {...}, "attachments": [...]}`.
#[derive(serde::Deserialize)]
struct ViewOutput {
    item: ViewItem,
}

#[derive(serde::Deserialize)]
struct ViewItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    share_id: String,
    #[serde(default)]
    vault_id: String,
    content: ItemData,
    #[serde(default)]
    modify_time: Option<String>,
    /// `Active` or `Trashed`.
    #[serde(default)]
    state: Option<String>,
}

/// Whether an item is in Proton Pass's trash.
fn is_trashed(view: &ViewItem) -> bool {
    view.state.as_deref().is_some_and(|state| state.trim().eq_ignore_ascii_case("trashed"))
}

/// An item's content; its note wiped when it goes.
#[derive(serde::Deserialize, Default)]
struct ItemData {
    #[serde(default)]
    title: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    content: TypedContent,
}

impl Drop for ItemData {
    fn drop(&mut self) {
        self.note.zeroize();
    }
}

/// The type-tagged content (`{"Login": {...}}`): only a login is read.
#[derive(serde::Deserialize, Default)]
struct TypedContent {
    #[serde(default, rename = "Login", alias = "login")]
    login: Option<LoginContent>,
}

/// A login's fields; every value wiped when it goes. Passkeys and the
/// rest are never read.
#[derive(serde::Deserialize, Default)]
struct LoginContent {
    #[serde(default)]
    email: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    urls: Vec<String>,
    #[serde(default)]
    totp_uri: String,
    #[serde(default)]
    autofill_urls: Vec<AutofillUrl>,
}

impl Drop for LoginContent {
    fn drop(&mut self) {
        self.email.zeroize();
        self.username.zeroize();
        self.password.zeroize();
        self.totp_uri.zeroize();
    }
}

#[derive(serde::Deserialize, Default)]
struct AutofillUrl {
    #[serde(default)]
    url: String,
}

/// A login template for `item create login --from-template -`.
#[derive(serde::Serialize)]
struct LoginTemplate<'a> {
    title: &'a str,
    username: Option<&'a str>,
    email: Option<&'a str>,
    password: Option<&'a str>,
    totp_uri: Option<&'a str>,
    urls: Vec<&'a str>,
    extra_fields: Vec<serde_json::Value>,
}

fn non_empty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

fn setting<'a>(settings: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    settings.get(key).map(|value| value.trim()).filter(|value| !value.is_empty())
}

/// A vault by its share's id or its own, else by its name (case aside).
fn pick_vault<'v>(vaults: &'v [VaultEntry], wanted: &str) -> Option<&'v VaultEntry> {
    let wanted = wanted.trim();
    vaults.iter().find(|vault| vault.share_id == wanted || vault.vault_id == wanted).or_else(|| vaults.iter().find(|vault| vault.name.trim().eq_ignore_ascii_case(wanted)))
}

/// The vault an external id's first part names, of those a command can be
/// given: by the vault's id, else (an id from before) by its share's.
fn vault_of_prefix<'v>(vaults: &'v [VaultEntry], prefix: &str) -> Option<&'v VaultEntry> {
    let usable = || vaults.iter().filter(|vault| cli_id(&vault.share_id).is_ok());
    usable().find(|vault| vault.vault_id.trim() == prefix).or_else(|| usable().find(|vault| vault.share_id == prefix))
}

/// An item's external id: `<vault_id>:<item_id>`, its vault's id as the item
/// says it, else as the list of vaults does; its share's only where neither
/// does (or it is no id).
fn external_id_of(vaults: &[VaultEntry], vault_id: &str, share_id: &str, item_id: &str) -> String {
    let id = |id: &str| cli_id(id.trim()).ok().map(str::to_owned);
    let listed = || vaults.iter().find(|vault| !share_id.is_empty() && vault.share_id == share_id).and_then(|vault| id(&vault.vault_id));
    match id(vault_id).or_else(listed) {
        Some(vault_id) => format!("{vault_id}:{item_id}"),
        None if share_id.is_empty() => item_id.to_owned(),
        None => format!("{share_id}:{item_id}"),
    }
}

/// Where a new login goes: the item's vault, else the source's `vault`
/// setting, else the token's one vault. One named and not found: refused.
fn target_share(vaults: &[VaultEntry], req: &PushRequest) -> Result<String, SyncError> {
    let unknown = || SyncError::Invalid("unknown_vault".into());
    if let Some(wanted) = req.item.vault.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        return pick_vault(vaults, wanted).map(|vault| vault.share_id.clone()).ok_or_else(unknown);
    }
    if let Some(wanted) = setting(&req.settings, "vault") {
        return pick_vault(vaults, wanted).map(|vault| vault.share_id.clone()).ok_or_else(unknown);
    }
    match vaults {
        [only] => Ok(only.share_id.clone()),
        _ => Err(SyncError::Invalid("no_target_vault".into())),
    }
}

/// The id `item create` printed: its first line.
fn created_id(out: &CliOutput) -> Result<String, SyncError> {
    let id = out.stdout_str().and_then(|text| text.lines().map(str::trim).find(|line| !line.is_empty())).unwrap_or_default();
    if id.is_empty() || id.len() > 256 || id.chars().any(|c| c.is_whitespace() || c == ':') {
        return Err(SyncError::Provider("unreadable_output".into()));
    }
    Ok(id.to_owned())
}

/// Urls trimmed, empty ones left out, each once (as normalized).
fn dedup_urls(urls: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    urls.iter().map(|url| url.trim()).filter(|url| !url.is_empty() && seen.insert(url_key(url))).map(str::to_owned).collect()
}

fn url_key(url: &str) -> String {
    normalize_url(url).unwrap_or_else(|| url.trim().to_owned())
}

/// A TOTP key as an `otpauth://` URI: one already is, trimmed; a bare
/// base32 secret (spaces and dashes aside) becomes one under `label`.
pub(crate) fn normalize_totp(raw: &str, label: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.len() >= 10 && raw.is_char_boundary(10) && raw[..10].eq_ignore_ascii_case("otpauth://") {
        return Some(raw.to_owned());
    }
    let mut secret: String = raw.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect();
    if secret.is_empty() || !secret.chars().all(|c| matches!(c, 'A'..='Z' | '2'..='7' | '=')) {
        secret.zeroize();
        return Some(raw.to_owned());
    }
    let label = if label.trim().is_empty() { "Proton Pass" } else { label.trim() };
    let uri = format!("otpauth://totp/{}?secret={}", percent_encode(label), secret.trim_end_matches('='));
    secret.zeroize();
    Some(uri)
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A civil `modify_time` (`2026-03-04T05:06:07[.fff]`), read as UTC, in
/// milliseconds since the epoch.
pub(crate) fn civil_millis(text: &str) -> Option<pill_proto::Millis> {
    let text = text.trim().trim_end_matches('Z');
    let (date, time) = text.split_once(['T', ' '])?;
    let mut date = date.splitn(3, '-');
    let (year, month, day): (i64, i64, i64) = (date.next()?.parse().ok()?, date.next()?.parse().ok()?, date.next()?.parse().ok()?);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut clock = clock.splitn(3, ':');
    let (hour, minute, second): (i64, i64, i64) = (clock.next()?.parse().ok()?, clock.next()?.parse().ok()?, clock.next().unwrap_or("0").parse().ok()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let millis: i64 = if fraction.is_empty() {
        0
    } else {
        if !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        format!("{:0<3}", &fraction[..fraction.len().min(3)]).parse().ok()?
    };
    // Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let total = ((days * 24 + hour) * 60 + minute) * 60 + second;
    total.checked_mul(1000)?.checked_add(millis)
}

/// A viewed login as Pill keeps it: its id ([`external_id_of`]), its vault's
/// name, its urls (both lists, each once), its TOTP key as a URI and its
/// keyed fingerprint. Not a login: none.
fn to_external(mut view: ViewItem, vaults: &[VaultEntry], salt: &[u8]) -> Option<ExternalItem> {
    let item_id = view.id.trim().to_owned();
    if item_id.is_empty() {
        return None;
    }
    let share_id = view.share_id.trim().to_owned();
    let vault = vaults.iter().find(|vault| !share_id.is_empty() && vault.share_id == share_id).or_else(|| vaults.iter().find(|vault| !view.vault_id.is_empty() && vault.vault_id == view.vault_id)).map(|vault| vault.name.clone());
    let title = view.content.title.trim().to_owned();
    let note = std::mem::take(&mut view.content.note);
    let modify_time = view.modify_time.take();
    let login = view.content.content.login.as_mut()?;
    let external_id = external_id_of(vaults, &view.vault_id, &share_id, &item_id);
    let mut item = ExternalItem::new(external_id, title);
    item.vault = vault;
    // Copied trimmed: the originals are wiped with the login.
    item.username = if login.username.trim().is_empty() { login.email.trim().to_owned() } else { login.username.trim().to_owned() };
    item.password = std::mem::take(&mut login.password);
    let mut urls: Vec<String> = std::mem::take(&mut login.urls);
    urls.extend(login.autofill_urls.drain(..).map(|autofill| autofill.url));
    item.urls = dedup_urls(&urls);
    item.totp_uri = normalize_totp(&login.totp_uri, &item.label);
    item.notes = (!note.is_empty()).then_some(note);
    item.kind = if item.password.is_empty() && item.totp_uri.is_some() { pill_proto::vault::SecretKind::Totp } else { pill_proto::vault::SecretKind::Password };
    item.external_updated_at = modify_time.as_deref().and_then(civil_millis);
    item.external_hash = item_hash(salt, &item);
    Some(item)
}

/// The `--field` arguments a patch writes: the title and urls added, each
/// only where it differs from upstream. A value that differs where the CLI
/// would need it on an argument list (username, password, TOTP key, note),
/// or a url removed, refuses the whole patch before anything is written.
fn patch_fields(upstream: &ExternalItem, want: &ExternalItem, changed: &BTreeSet<pill_proto::vault::ItemField>) -> Result<Vec<String>, SyncError> {
    use pill_proto::vault::ItemField;
    let mut fields = Vec::new();
    let mut secret_changed = false;
    for field in changed {
        match field {
            ItemField::Label => {
                let label = want.label.trim();
                if label.is_empty() {
                    return Err(SyncError::Invalid("empty_label".into()));
                }
                if label != upstream.label.trim() {
                    fields.push(format!("title={label}"));
                }
            }
            ItemField::Urls => {
                let have: BTreeSet<String> = upstream.urls.iter().map(|url| url_key(url)).collect();
                // One Pill never keeps (an app link, one too long) is missing
                // here with nothing removed.
                let kept: BTreeSet<String> = urls_kept(&upstream.urls).collect();
                let wanted = dedup_urls(&want.urls);
                let wanted_keys: BTreeSet<String> = wanted.iter().map(|url| url_key(url)).collect();
                if !kept.is_subset(&wanted_keys) {
                    return Err(SyncError::Invalid(URL_REMOVAL_REFUSED.into()));
                }
                let added: Vec<&String> = wanted.iter().filter(|url| !have.contains(&url_key(url))).collect();
                if added.iter().any(|url| url.contains(',')) {
                    return Err(SyncError::Invalid("url_with_comma".into()));
                }
                if !added.is_empty() {
                    fields.push(format!("urls={}", added.iter().map(|url| url.as_str()).collect::<Vec<_>>().join(", ")));
                }
            }
            ItemField::Username => secret_changed |= want.username.trim() != upstream.username.trim(),
            ItemField::Password => secret_changed |= want.password != upstream.password,
            ItemField::TotpUri => {
                let wanted = want.totp_uri.as_deref().and_then(|uri| normalize_totp(uri, &upstream.label)).map(Zeroizing::new);
                secret_changed |= wanted.as_deref().map(String::as_str) != upstream.totp_uri.as_deref();
            }
            ItemField::Notes => secret_changed |= want.notes.as_deref().unwrap_or_default() != upstream.notes.as_deref().unwrap_or_default(),
            _ => {}
        }
    }
    if secret_changed {
        return Err(SyncError::Invalid(SECRET_UPDATE_REFUSED.into()));
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{CliError, MockCommandRunner};
    use pill_proto::vault::ItemField;
    use serde_json::json;

    const PAT: &str = "pst_abcDEF123::TOKENKEYsecret";
    const PASSWORD: &str = "correct-horse-battery";
    const SALT: &[u8] = b"source-salt";
    const WORK: &str = "shareWork==";
    const PERSONAL: &str = "sharePersonal==";
    /// The same two vaults as another token is given them.
    const WORK_ROTATED: &str = "shareWork2==";
    const PERSONAL_ROTATED: &str = "sharePersonal2==";

    fn secrets() -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(SALT.to_vec()), credential: Some(Zeroizing::new(PAT.into())) }
    }

    fn adapter(mock: &Arc<MockCommandRunner>) -> ProtonPassAdapter {
        ProtonPassAdapter::with_runner(mock.clone())
    }

    fn failed(stderr: &str) -> Result<CliOutput, CliError> {
        Ok(CliOutput { status: 1, stdout: Zeroizing::new(Vec::new()), stderr: Zeroizing::new(stderr.as_bytes().to_vec()), truncated: false })
    }

    fn vaults_json() -> String {
        json!({"vaults": [
            {"name": "Work", "vault_id": "vWork", "share_id": WORK},
            {"name": "Personal", "vault_id": "vPersonal", "share_id": PERSONAL},
        ]})
        .to_string()
    }

    fn list_json(share: &str, ids: &[&str]) -> String {
        let items: Vec<serde_json::Value> = ids.iter().map(|id| json!({"id": id, "share_id": share, "vault_id": "v", "state": "Active", "flags": [], "create_time": "2026-01-01T00:00:00", "modify_time": "2026-01-01T00:00:00", "title": "t", "item_type": "login"})).collect();
        json!({"items": items, "folders": []}).to_string()
    }

    struct Login<'a> {
        share: &'a str,
        id: &'a str,
        title: &'a str,
        username: &'a str,
        email: &'a str,
        password: &'a str,
        urls: &'a [&'a str],
        autofill: &'a [&'a str],
        totp: &'a str,
        note: &'a str,
    }

    impl Default for Login<'_> {
        fn default() -> Self {
            Login { share: WORK, id: "itemA", title: "GitHub", username: "alice", email: "", password: PASSWORD, urls: &[], autofill: &["https://github.com/login"], totp: "", note: "" }
        }
    }

    /// The vault each token's share of it stands for.
    fn vault_id(share: &str) -> &'static str {
        match share {
            WORK | WORK_ROTATED => "vWork",
            PERSONAL | PERSONAL_ROTATED => "vPersonal",
            _ => "vDash",
        }
    }

    fn item_value(login: &Login<'_>) -> serde_json::Value {
        json!({
            "id": login.id,
            "share_id": login.share,
            "vault_id": vault_id(login.share),
            "content": {
                "title": login.title,
                "note": login.note,
                "item_uuid": "u",
                "content": {"Login": {
                    "email": login.email,
                    "username": login.username,
                    "password": login.password,
                    "urls": login.urls,
                    "totp_uri": login.totp,
                    "passkeys": [{"key_id": "pk", "content": [1, 2, 3]}],
                    "autofill_urls": login.autofill.iter().map(|url| json!({"url": url, "mode": "Default"})).collect::<Vec<_>>(),
                }},
                "extra_fields": [{"name": "Recovery", "content": {"Hidden": "keep-me"}}],
                "platform_specific": null,
                "custom_icon": null,
            },
            "state": "Active",
            "flags": [],
            "create_time": "2026-01-01T00:00:00",
            "modify_time": "2026-03-04T05:06:07.250",
            "last_use_time": null,
            "pinned": false,
        })
    }

    fn view_json(login: &Login<'_>) -> String {
        json!({"item": item_value(login), "attachments": []}).to_string()
    }

    fn note_value() -> serde_json::Value {
        json!({"id": "n1", "share_id": WORK, "vault_id": "v", "content": {"title": "A note", "note": "text", "item_uuid": "u", "content": {"Note": null}, "extra_fields": []}, "state": "Active", "flags": [], "create_time": "2026-01-01T00:00:00", "modify_time": "2026-01-01T00:00:00"})
    }

    /// `item list --show-secrets --output json`.
    fn whole_json(items: Vec<serde_json::Value>) -> String {
        json!({"items": items, "folders": []}).to_string()
    }

    fn whole_args(share: &str) -> Vec<String> {
        ["item", "list", format!("--share-id={share}").as_str(), "--filter-type", "login", "--filter-state", "active", "--output", "json", "--show-secrets"].map(str::to_owned).to_vec()
    }

    const AGENT_REFUSED: &str = "Error: --show-secrets is not allowed with an agent session";

    /// Every run's guarantees: the token and password never on an
    /// argument list, the token only in the login run's environment, every
    /// run in its own session with its own key.
    fn assert_hygiene(mock: &MockCommandRunner) {
        mock.assert_never_in_args(PAT);
        mock.assert_never_in_args(PASSWORD);
        for (n, run) in mock.runs().iter().enumerate() {
            assert_eq!(run.program, PASS_CLI);
            for key in [SESSION_DIR_ENV, KEY_PROVIDER_ENV, ENCRYPTION_KEY_ENV, AGENT_REASON_ENV].into_iter().chain(QUIET_ENV) {
                assert!(run.env_keys.iter().any(|k| k == key), "run {n} lacks {key}");
            }
            let is_login = run.args == ["login"];
            assert_eq!(run.env_keys.iter().any(|k| k == PAT_ENV), is_login, "the token only in the login run's environment (run {n}: {:?})", run.args);
        }
    }

    fn pull_req(scope: VaultSourceScope, settings: &[(&str, &str)]) -> PullRequest {
        PullRequest { source_id: "vs_pp".into(), scope, secrets: secrets(), settings: settings.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), ..Default::default() }
    }

    fn push_req(op: WritebackOp, item: ExternalItem, base: Option<String>, changed: &[ItemField]) -> PushRequest {
        PushRequest { source_id: "vs_pp".into(), op, item, base_revision: base, changed: changed.iter().copied().collect(), urls_given: None, secrets: secrets(), settings: BTreeMap::new() }
    }

    fn upstream(login: &Login<'_>) -> ExternalItem {
        let view: ViewOutput = serde_json::from_str(&view_json(login)).unwrap();
        let vaults: VaultList = serde_json::from_str(&vaults_json()).unwrap();
        to_external(view.item, &vaults.vaults, SALT).unwrap()
    }

    #[test]
    fn the_default_adapter_builds_and_says_what_it_can() {
        let adapter = ProtonPassAdapter::default();
        assert_eq!(adapter.provider(), VaultProvider::ProtonPass);
        let caps = adapter.capabilities();
        assert_eq!(caps, ProviderCapabilities { supports_writeback: true, supports_jit: true, supports_hub_cloud: true, supports_machine_local: false, default_locality: SyncLocality::Hub });
        assert!(!format!("{adapter:?}").is_empty());
    }

    #[tokio::test]
    async fn a_probe_finds_the_cli_on_the_hub_and_never_runs_elsewhere() {
        let installed = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        let probe = adapter(&installed).probe(&ProbeContext::here(true, false)).await;
        assert_eq!((probe.state, probe.detail.as_deref(), probe.supports_writeback), (ProbeState::Ready, None, true));
        let missing = Arc::new(MockCommandRunner::new());
        let probe = adapter(&missing).probe(&ProbeContext::here(true, false)).await;
        assert_eq!((probe.state, probe.detail.as_deref()), (ProbeState::Missing, Some("pass_cli_missing")));
        for (on_hub, in_sandbox) in [(false, true), (false, false)] {
            let probe = adapter(&installed).probe(&ProbeContext::here(on_hub, in_sandbox)).await;
            assert_eq!(probe.state, ProbeState::Unavailable, "on a machine or in a sandbox");
        }
        assert!(installed.runs().is_empty(), "a probe runs nothing");
    }

    /// M-8: an id is one argument with its option's name, and none that is
    /// not an id is put on a command line at all.
    #[tokio::test]
    async fn an_id_that_is_not_one_never_reaches_a_command_line() {
        for good in ["itemA", "l8vWAXHBQmv0u7OVtPbcqMa4iwQaBqow-INS_jPrxAr==", "-l8vWAXHBQmv0u7OVtPbcqMa4iwQaBqow-INS_jPrxA==", "--output", &"a".repeat(256)] {
            assert_eq!((item_flag(good).unwrap(), share_flag(good).unwrap()), (format!("--item-id={good}"), format!("--share-id={good}")), "one argument each");
        }
        let long = "a".repeat(257);
        let bad = ["", "a b", "-h x", "a\nb", "a\0b", "a;b", "a:b", "../x", "$(x)", "é", long.as_str()];
        for id in bad {
            assert_eq!(share_flag(id), Err(SyncError::Invalid(BAD_ID.into())), "{id:?}");
        }
        // One an ask or a row names is refused with nothing run for it.
        for id in ["a b", &format!("{WORK}:--output x"), &format!("--con fig:{PERSONAL}")] {
            let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
            mock.push_ok("ok");
            mock.push_ok(vaults_json());
            mock.push_ok("bye");
            let current = upstream(&Login::default());
            let item = current.clone().with(|item| item.external_id = id.to_owned());
            let err = adapter(&mock).push(&push_req(WritebackOp::Delete, item, Some(current.external_hash.clone()), &[])).await.unwrap_err();
            assert_eq!(err, SyncError::Invalid(BAD_ID.into()), "{id}");
            assert_eq!(mock.runs().len(), 3, "a login, the vaults and a logout: {id}");
        }
        // One upstream lists is left out of the pull, which is then never
        // whole: nothing is taken as deleted for it.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(json!({"vaults": [{"name": "Odd", "vault_id": "vOdd", "share_id": "--show secrets"}, {"name": "Work", "vault_id": "vWork", "share_id": WORK}]}).to_string());
        mock.push(failed(AGENT_REFUSED));
        mock.push_ok(list_json(WORK, &["--output json", "itemA"]));
        mock.push_ok(view_json(&Login::default()));
        mock.push_ok("bye");
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert_eq!(batch.items.iter().map(|item| item.external_id.clone()).collect::<Vec<_>>(), vec!["vWork:itemA"]);
        assert!(!batch.complete);
    }

    /// Review 1 P2-2: base64url ids begin with `-` now and then. A vault and
    /// a login with such ids are read, changed and let go like any other,
    /// and the pull is whole.
    #[tokio::test]
    async fn ids_that_begin_with_a_dash_are_ids_like_any_other() {
        const SHARE: &str = "-dashShare_x==";
        const ITEM: &str = "--dashItem==";
        let login = Login { share: SHARE, id: ITEM, ..Default::default() };
        let vaults = json!({"vaults": [{"name": "Dash", "vault_id": "vDash", "share_id": SHARE}]}).to_string();
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults.clone());
        mock.push(failed(AGENT_REFUSED));
        mock.push_ok(list_json(SHARE, &[ITEM]));
        mock.push_ok(view_json(&login));
        mock.push_ok("bye");
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert!(batch.complete, "nothing left out");
        assert_eq!(batch.items.iter().map(|item| item.external_id.clone()).collect::<Vec<_>>(), vec![format!("vDash:{ITEM}")]);
        let flags = [format!("--share-id={SHARE}"), format!("--item-id={ITEM}")];
        assert_eq!(mock.runs()[4].args, ["item", "view", &flags[0], &flags[1], "--output", "json"]);

        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults);
        mock.push_ok(view_json(&login));
        mock.push_ok("Item successfully moved to trash");
        mock.push_ok("bye");
        let current = batch.items[0].clone();
        adapter(&mock).push(&push_req(WritebackOp::Delete, current.clone(), Some(current.external_hash.clone()), &[])).await.unwrap();
        assert_eq!(mock.runs()[3].args, ["item", "trash", &flags[0], &flags[1]]);
        // Never an argument of its own, where it could be read as an option.
        assert!(mock.runs().iter().all(|run| run.args.iter().all(|arg| arg != SHARE && arg != ITEM)));
    }

    #[tokio::test]
    async fn a_live_fetch_pull_carries_no_value() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        let one = Login { totp: "jbsw y3dp ehpk 3pxp", note: "recovery: none", ..Default::default() };
        // Read whole in one run, and by an agent token, login by login.
        for agent in [false, true] {
            let answers = || {
                mock.push_ok("Successfully logged in");
                mock.push_ok(json!({"vaults": [{"name": "Work", "vault_id": "vWork", "share_id": WORK}]}).to_string());
                if agent {
                    mock.push(failed(AGENT_REFUSED));
                    mock.push_ok(list_json(WORK, &["itemA"]));
                    mock.push_ok(view_json(&one));
                } else {
                    mock.push_ok(whole_json(vec![item_value(&one)]));
                }
                mock.push_ok("Successfully logged out");
            };
            let req = pull_req(VaultSourceScope::default(), &[]);
            answers();
            let mirrored = adapter(&mock).pull(&req).await.unwrap();
            answers();
            assert_live_pull_carries_no_value(adapter(&mock), req, &mirrored, &[PASSWORD, "JBSWY3DPEHPK3PXP", "recovery: none"]).await;
        }
        assert_hygiene(&mock);
    }

    #[tokio::test]
    async fn a_pull_reads_each_vaults_logins_whole_in_one_run() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("Successfully logged in");
        mock.push_ok(vaults_json());
        mock.push_ok(whole_json(vec![
            item_value(&Login { urls: &["https://github.com/login"], autofill: &["https://github.com/login", "https://gist.github.com"], totp: "jbsw y3dp ehpk 3pxp", note: "recovery: none", ..Default::default() }),
            item_value(&Login { id: "itemB", title: "Mail", username: "", email: "alice@example.com", password: "pw-b", autofill: &[], totp: "otpauth://totp/Mail?secret=ABC", ..Default::default() }),
        ]));
        mock.push_ok(whole_json(vec![note_value()]));
        mock.push_ok("Successfully logged out");
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert!(batch.complete && !batch.truncated);
        assert_eq!(batch.items.len(), 2, "a note is no login");
        let a = &batch.items[0];
        assert_eq!(a.external_id, "vWork:itemA");
        assert_eq!((a.label.as_str(), a.vault.as_deref(), a.username.as_str(), a.password.as_str()), ("GitHub", Some("Work"), "alice", PASSWORD));
        assert_eq!(a.urls, vec!["https://github.com/login".to_owned(), "https://gist.github.com".to_owned()], "both url lists, each once");
        assert_eq!(a.totp_uri.as_deref(), Some("otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(a.notes.as_deref(), Some("recovery: none"));
        assert_eq!(a.external_updated_at, civil_millis("2026-03-04T05:06:07.250"));
        assert!(a.external_hash.starts_with(crate::hash::HASH_PREFIX));
        assert_eq!(a.external_hash, item_hash(SALT, a), "its revision is its keyed fingerprint");
        assert_eq!(*a, upstream(&Login { urls: &["https://github.com/login"], autofill: &["https://github.com/login", "https://gist.github.com"], totp: "jbsw y3dp ehpk 3pxp", note: "recovery: none", ..Default::default() }), "read whole as a view reads it");
        let b = &batch.items[1];
        assert_eq!((b.username.as_str(), b.totp_uri.as_deref()), ("alice@example.com", Some("otpauth://totp/Mail?secret=ABC")), "an email stands in for a missing username");
        let runs = mock.runs();
        assert_eq!(runs.len(), 5, "one run per vault, no view");
        assert_eq!(runs[0].args, ["login"]);
        assert_eq!(runs[1].args, ["vault", "list", "--output", "json"]);
        assert_eq!(runs[2].args, whole_args(WORK));
        assert_eq!(runs[3].args, whole_args(PERSONAL));
        assert_eq!(runs.last().unwrap().args, ["logout"]);
        assert_hygiene(&mock);
        assert!(!format!("{runs:?}").contains(PASSWORD));
    }

    #[tokio::test]
    async fn an_agent_token_reads_item_by_item_and_a_misread_is_never_a_delete() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed(AGENT_REFUSED));
        mock.push_ok(list_json(WORK, &["itemA", "gone"]));
        mock.push_ok(view_json(&Login::default()));
        mock.push(failed("Error: Error retrieving item: Item not found"));
        // Refused once: the next vault goes straight to item by item.
        mock.push_ok(list_json(PERSONAL, &["p1"]));
        mock.push_ok(view_json(&Login { share: PERSONAL, id: "p1", ..Default::default() }));
        mock.push_ok("bye");
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.external_id.clone()).collect::<Vec<_>>(), vec!["vWork:itemA", "vPersonal:p1"]);
        assert!(!batch.complete, "a listed item not read leaves the pull incomplete: nothing taken as deleted");
        let runs = mock.runs();
        assert_eq!(runs.iter().filter(|run| run.args.iter().any(|arg| arg == "--show-secrets")).count(), 1, "asked once");
        assert_eq!(runs[3].args, ["item", "list", format!("--share-id={WORK}").as_str(), "--filter-type", "login", "--filter-state", "active", "--output", "json"]);
        assert_eq!(runs[4].args, ["item", "view", format!("--share-id={WORK}").as_str(), "--item-id=itemA", "--output", "json"]);
        assert_hygiene(&mock);

        // Every login read: complete.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed(AGENT_REFUSED));
        mock.push_ok(list_json(WORK, &["itemA"]));
        mock.push_ok(view_json(&Login::default()));
        mock.push_ok(list_json(PERSONAL, &[]));
        mock.push_ok("bye");
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert!(batch.complete && batch.items.len() == 1);

        // A failure that names no item (an id in it that looks like a
        // code) is no `NotFound`: the pull fails, nothing is dropped.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed(AGENT_REFUSED));
        mock.push_ok(list_json(WORK, &["itemA"]));
        mock.push(failed("Error: share sh404Ab401x: resource not found"));
        mock.push_ok("bye");
        assert_eq!(adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap_err(), SyncError::Provider("pass_cli_failed".into()));
    }

    #[tokio::test]
    async fn a_pull_keeps_to_its_scope_and_vault_setting() {
        // Scoped to one vault: the other is never listed; a domain scope
        // drops what it does not allow.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok(whole_json(vec![
            item_value(&Login { share: PERSONAL, id: "p1", autofill: &["https://github.com"], ..Default::default() }),
            item_value(&Login { share: PERSONAL, id: "p2", autofill: &["https://gitlab.com"], ..Default::default() }),
        ]));
        mock.push_ok("bye");
        let scope = VaultSourceScope { vaults: vec!["personal".into()], allow_domains: vec!["github.com".into()], ..Default::default() };
        let batch = adapter(&mock).pull(&pull_req(scope, &[])).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.external_id.as_str()).collect::<Vec<_>>(), vec!["vPersonal:p1"]);
        assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg == WORK)), "the Work vault is never listed");
        assert_hygiene(&mock);

        // The `vault` setting, by share id or by name.
        for wanted in [WORK, "work"] {
            let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
            mock.push_ok("ok");
            mock.push_ok(vaults_json());
            mock.push_ok(whole_json(vec![]));
            mock.push_ok("bye");
            let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[("vault", wanted)])).await.unwrap();
            assert!(batch.items.is_empty() && batch.complete);
            assert_eq!(mock.runs()[2].args, whole_args(WORK));
            assert_eq!(mock.runs().iter().filter(|run| run.args.first().map(String::as_str) == Some("item")).count(), 1);
        }
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok("bye");
        let err = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[("vault", "Nope")])).await.unwrap_err();
        assert_eq!(err, SyncError::Invalid("unknown_vault".into()));
        assert_eq!(mock.runs().last().unwrap().args, ["logout"], "logged out on an error too");
    }

    #[tokio::test]
    async fn a_pull_maps_failures_to_fixed_codes() {
        let cases: Vec<(Result<CliOutput, CliError>, SyncError)> = vec![
            (failed("Error: Error in personal access token login flow\n\nCaused by: invalid"), SyncError::BadCredential),
            (failed("Error: something odd"), SyncError::BadCredential),
            (failed("Error: Your session has been invalidated"), SyncError::Locked),
            (failed("Error: Enter Pass extra password"), SyncError::Locked),
            (failed("Error: API error 429 Too Many Requests"), SyncError::Provider("rate_limited".into())),
            (failed("CLI access is not included in your current plan"), SyncError::Unavailable("this Proton plan has no CLI access".into())),
            (Err(CliError::TimedOut), SyncError::TimedOut),
            (Err(CliError::NotFound(PASS_CLI.into())), SyncError::Unavailable("pass-cli is not installed".into())),
        ];
        for (login, want) in cases {
            let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
            mock.push(login);
            let err = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap_err();
            assert_eq!(err, want);
            assert!(!err.to_string().contains(PAT));
            assert_eq!(mock.runs().len(), 1, "nothing runs past a failed login");
            assert_hygiene(&mock);
        }
        // A failure past the login: its code, and a logout.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push(failed("Error: request timed out"));
        mock.push_ok("bye");
        assert_eq!(adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap_err(), SyncError::TimedOut);
        assert_eq!(mock.runs().last().unwrap().args, ["logout"]);
        // No credential: refused before anything runs.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        let req = PullRequest { secrets: SourceSecrets::default(), ..pull_req(VaultSourceScope::default(), &[]) };
        assert_eq!(adapter(&mock).pull(&req).await.unwrap_err(), SyncError::BadCredential);
        assert!(mock.runs().is_empty());
    }

    #[tokio::test]
    async fn a_vault_hidden_by_policy_is_skipped_and_the_pull_is_never_complete() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed("Error: Viewing the contents of this item is not allowed by policy"));
        mock.push_ok(whole_json(vec![item_value(&Login { share: PERSONAL, id: "p1", ..Default::default() })]));
        mock.push_ok("bye");
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert_eq!(batch.items.len(), 1);
        assert!(!batch.complete, "a hidden vault's items are unknown, never deleted");

        // Item by item (an agent token): the rest of a hidden vault is
        // never viewed.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed(AGENT_REFUSED));
        mock.push_ok(list_json(WORK, &["w1", "w2"]));
        mock.push(failed("Error: Viewing the contents of this item is not allowed by policy"));
        mock.push_ok(list_json(PERSONAL, &["p1"]));
        mock.push_ok(view_json(&Login { share: PERSONAL, id: "p1", ..Default::default() }));
        mock.push_ok("bye");
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert!(batch.items.len() == 1 && !batch.complete);
        assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg == "w2")));
    }

    #[test]
    fn a_credential_is_read_in_every_form_the_ui_sends() {
        let read = |credential: &str| personal_access_token(&SourceSecrets { credential: Some(Zeroizing::new(credential.into())), ..Default::default() }).map(|token| token.as_str().to_owned());
        assert_eq!(read(PAT).unwrap(), PAT);
        assert_eq!(read(&format!("  {PAT}\n")).unwrap(), PAT);
        for key in ["pat", "token", "access_token", "personal_access_token"] {
            assert_eq!(read(&format!("{{\"{key}\": \"{PAT}\"}}")).unwrap(), PAT, "{key}");
        }
        assert_eq!(read(&format!("{PAT_ENV}={PAT}")).unwrap(), PAT, "as `pass-cli agent create` prints it");
        for bad in ["", "   ", "{}", "{\"token\": \"\"}", "{not json", "two words"] {
            assert_eq!(read(bad).unwrap_err(), SyncError::BadCredential, "{bad:?}");
        }
    }

    #[tokio::test]
    async fn a_jit_fetch_reads_one_item() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok(view_json(&Login::default()));
        mock.push_ok("bye");
        let req = JitFetchRequest { source_id: "vs_pp".into(), external_id: format!("{WORK}:itemA"), vault: None, secrets: secrets(), settings: BTreeMap::new() };
        let item = adapter(&mock).jit_fetch(&req).await.unwrap();
        assert_eq!((item.password.as_str(), item.vault.as_deref()), (PASSWORD, Some("Work")));
        assert_eq!(mock.runs()[2].args, ["item", "view", format!("--share-id={WORK}").as_str(), "--item-id=itemA", "--output", "json"]);
        assert_hygiene(&mock);

        // A bare item id: looked for in each vault in turn.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed("Error: Error retrieving item: Item not found"));
        mock.push_ok(view_json(&Login { share: PERSONAL, ..Default::default() }));
        mock.push_ok("bye");
        let item = adapter(&mock).jit_fetch(&JitFetchRequest { external_id: "itemA".into(), ..req.clone() }).await.unwrap();
        assert_eq!(item.external_id, "vPersonal:itemA");

        // Not found anywhere, and a refused token.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed("Error: Item not found"));
        mock.push_ok("bye");
        assert_eq!(adapter(&mock).jit_fetch(&req).await.unwrap_err(), SyncError::NotFound);
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push(failed("Error: Error creating personal access token session: 401 Unauthorized"));
        assert_eq!(adapter(&mock).jit_fetch(&req).await.unwrap_err(), SyncError::BadCredential);
        assert_hygiene(&mock);
    }

    #[tokio::test]
    async fn a_new_login_is_created_from_standard_input() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok("newItem42\n");
        mock.push_ok(view_json(&Login { share: PERSONAL, id: "newItem42", title: "Bank", autofill: &["https://bank.example"], totp: "otpauth://totp/Bank?secret=JBSWY3DPEHPK3PXP", ..Default::default() }));
        mock.push_ok("bye");
        let item = ExternalItem::new("", "Bank").with(|i| {
            i.vault = Some("Personal".into());
            i.username = "alice".into();
            i.password = PASSWORD.into();
            i.urls = vec!["https://bank.example".into(), "https://bank.example/".into()];
            i.totp_uri = Some("JBSWY3DPEHPK3PXP".into());
        });
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, None, &ItemField::ALL)).await.unwrap();
        let written = upstream(&Login { share: PERSONAL, id: "newItem42", title: "Bank", autofill: &["https://bank.example"], totp: "otpauth://totp/Bank?secret=JBSWY3DPEHPK3PXP", ..Default::default() });
        assert_eq!(outcome, PushOutcome::Applied { external_id: "vPersonal:newItem42".into(), new_hash: written.external_hash.clone(), updated_at: written.external_updated_at });
        let runs = mock.runs();
        assert_eq!(runs[2].args, ["item", "create", "login", format!("--share-id={PERSONAL}").as_str(), "--from-template", "-"]);
        assert!(runs[2].stdin_bytes.is_some());
        assert!(mock.any_input_contains(PASSWORD.as_bytes()) && mock.any_input_contains(b"\"title\":\"Bank\""));
        assert!(mock.any_input_contains(b"otpauth://totp/Bank?secret=JBSWY3DPEHPK3PXP"), "a bare TOTP secret goes as a URI");
        assert!(mock.any_input_contains(b"\"urls\":[\"https://bank.example\"]"), "urls each once");
        assert!(!mock.any_input_contains(PAT.as_bytes()));
        assert_hygiene(&mock);

        // No vault named and several to choose from: refused.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok("bye");
        let item = ExternalItem::new("", "X").with(|i| i.password = PASSWORD.into());
        assert_eq!(adapter(&mock).push(&push_req(WritebackOp::Upsert, item, None, &ItemField::ALL)).await.unwrap_err(), SyncError::Invalid("no_target_vault".into()));
        assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg == "create")));
    }

    #[tokio::test]
    async fn a_patch_writes_only_the_title_and_added_urls() {
        let before = Login { autofill: &["https://github.com/login"], ..Default::default() };
        let after = Login { title: "GitHub (work)", autofill: &["https://github.com/login", "https://github.com/enterprise"], ..Default::default() };
        let base = upstream(&before);
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok(view_json(&before));
        mock.push_ok("Updated field: title");
        mock.push_ok(view_json(&after));
        mock.push_ok("bye");
        // The password named as changed but the same as upstream: no write.
        let mut item = base.clone().with(|i| {
            i.label = "GitHub (work)".into();
            i.urls.push("https://github.com/enterprise".into());
        });
        item.external_hash = String::new();
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, Some(base.external_hash.clone()), &[ItemField::Label, ItemField::Urls, ItemField::Password])).await.unwrap();
        let written = upstream(&after);
        assert_eq!(outcome, PushOutcome::Applied { external_id: "vWork:itemA".into(), new_hash: written.external_hash.clone(), updated_at: written.external_updated_at });
        assert_ne!(written.external_hash, base.external_hash);
        let update = &mock.runs()[3];
        assert_eq!(update.args, ["item", "update", format!("--share-id={WORK}").as_str(), "--item-id=itemA", "--field", "title=GitHub (work)", "--field", "urls=https://github.com/enterprise"]);
        assert_eq!(update.stdin_bytes, None);
        assert_hygiene(&mock);
    }

    #[tokio::test]
    async fn a_patch_never_writes_over_a_newer_upstream() {
        let login = Login::default();
        let current = upstream(&login);
        for base in [Some("h1:stale".to_owned()), None] {
            let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
            mock.push_ok("ok");
            mock.push_ok(vaults_json());
            mock.push_ok(view_json(&login));
            mock.push_ok("bye");
            let item = current.clone().with(|i| i.label = "Renamed".into());
            let outcome = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, base, &[ItemField::Label])).await.unwrap();
            assert_eq!(outcome, PushOutcome::Conflict { upstream: current.clone() });
            assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg == "update")), "nothing written");
            assert_hygiene(&mock);
        }
    }

    #[tokio::test]
    async fn a_patch_that_needs_a_value_on_the_argument_list_is_refused() {
        let login = Login::default();
        let current = upstream(&login);
        let cases: Vec<(ItemField, ExternalItem, &str)> = vec![
            (ItemField::Password, current.clone().with(|i| i.password = "new-password-value".into()), SECRET_UPDATE_REFUSED),
            (ItemField::Username, current.clone().with(|i| i.username = "bob".into()), SECRET_UPDATE_REFUSED),
            (ItemField::Notes, current.clone().with(|i| i.notes = Some("a new note".into())), SECRET_UPDATE_REFUSED),
            (ItemField::TotpUri, current.clone().with(|i| i.totp_uri = Some("JBSWY3DPEHPK3PXP".into())), SECRET_UPDATE_REFUSED),
            (ItemField::Urls, current.clone().with(|i| i.urls.clear()), URL_REMOVAL_REFUSED),
        ];
        for (field, item, code) in cases {
            let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
            mock.push_ok("ok");
            mock.push_ok(vaults_json());
            mock.push_ok(view_json(&login));
            mock.push_ok("bye");
            let err = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, Some(current.external_hash.clone()), &[ItemField::Label, field])).await.unwrap_err();
            assert_eq!(err, SyncError::Invalid(code.into()), "{field:?}");
            assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg == "update")), "{field:?}: nothing written, not even the rest");
            mock.assert_never_in_args("new-password-value");
            assert_hygiene(&mock);
        }
    }

    #[tokio::test]
    async fn a_delete_moves_to_trash_only_while_upstream_is_unchanged() {
        let login = Login::default();
        let current = upstream(&login);
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok(view_json(&login));
        mock.push_ok("Item successfully moved to trash");
        mock.push_ok("bye");
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Delete, current.clone(), Some(current.external_hash.clone()), &[])).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: "vWork:itemA".into(), new_hash: String::new(), updated_at: None });
        assert_eq!(mock.runs()[3].args, ["item", "trash", format!("--share-id={WORK}").as_str(), "--item-id=itemA"]);
        assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg == "delete")), "never a permanent delete");
        assert_hygiene(&mock);

        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok(view_json(&login));
        mock.push_ok("bye");
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Delete, current.clone(), Some("h1:older".into()), &[])).await.unwrap();
        assert_eq!(outcome, PushOutcome::Conflict { upstream: current.clone() });
        assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg == "trash")));

        // Already gone: nothing left to do.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed("Error: Item does not exist"));
        mock.push_ok("bye");
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Delete, current.clone(), Some(current.external_hash.clone()), &[])).await.unwrap();
        assert!(matches!(outcome, PushOutcome::Applied { ref new_hash, .. } if new_hash.is_empty()));
    }

    #[test]
    fn a_session_folder_is_private_and_wiped() {
        let dir = session_dir().unwrap();
        let path = dir.path.clone();
        assert!(path.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
        }
        std::fs::write(path.join("session.db"), b"x").unwrap();
        let other = session_dir().unwrap();
        assert_ne!(other.path, path, "each call its own");
        drop(dir);
        assert!(!path.exists());
        let (a, b) = (random_key().unwrap(), random_key().unwrap());
        assert!(a.len() == 64 && a.chars().all(|c| c.is_ascii_hexdigit()) && a != b);
    }

    #[test]
    fn times_and_totp_keys_are_read_as_pill_keeps_them() {
        assert_eq!(civil_millis("1970-01-01T00:00:00"), Some(0));
        assert_eq!(civil_millis("2026-03-04T05:06:07.250"), Some(1_772_600_767_250));
        assert_eq!(civil_millis("2000-02-29T23:59:59.999999999"), Some(951_868_799_999));
        assert_eq!(civil_millis("not a time"), None);
        assert_eq!(civil_millis("2026-13-01T00:00:00"), None);
        assert_eq!(normalize_totp("  ", "x"), None);
        assert_eq!(normalize_totp(" otpauth://totp/A?secret=X ", "x").as_deref(), Some("otpauth://totp/A?secret=X"));
        assert_eq!(normalize_totp("jbsw-y3dp ehpk3pxp==", "My Site").as_deref(), Some("otpauth://totp/My%20Site?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(normalize_totp("not*base32", "x").as_deref(), Some("not*base32"), "kept as it is when it cannot be a secret");
    }

    #[tokio::test]
    async fn a_new_login_with_a_note_is_refused_before_anything_runs() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        let item = ExternalItem::new("", "Bank").with(|i| {
            i.password = PASSWORD.into();
            i.notes = Some("security answers".into());
        });
        let err = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, None, &ItemField::ALL)).await.unwrap_err();
        assert_eq!(err, SyncError::Invalid(NOTES_REFUSED.into()));
        let untitled = ExternalItem::new("", "  ").with(|i| i.password = PASSWORD.into());
        assert_eq!(adapter(&mock).push(&push_req(WritebackOp::Upsert, untitled, None, &ItemField::ALL)).await.unwrap_err(), SyncError::Invalid("empty_label".into()));
        assert!(mock.runs().is_empty(), "never logged in, never created without its note");
        // A blank note is no note.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(json!({"vaults": [{"name": "Work", "vault_id": "vWork", "share_id": WORK}]}).to_string());
        mock.push_ok("new1");
        mock.push_ok(view_json(&Login { id: "new1", ..Default::default() }));
        mock.push_ok("bye");
        let item = ExternalItem::new("", "GitHub").with(|i| {
            i.password = PASSWORD.into();
            i.notes = Some("  ".into());
        });
        assert!(matches!(adapter(&mock).push(&push_req(WritebackOp::Upsert, item, None, &ItemField::ALL)).await.unwrap(), PushOutcome::Applied { .. }));
    }

    #[tokio::test]
    async fn a_write_that_applied_but_cannot_be_read_back_is_still_applied() {
        // Created, then the read back times out: applied, no fingerprint,
        // never an error the hub would retry into a second login.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok("newItem42\n");
        mock.push(Err(CliError::TimedOut));
        mock.push_ok("bye");
        let item = ExternalItem::new("", "Bank").with(|i| {
            i.vault = Some("Work".into());
            i.password = PASSWORD.into();
        });
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, None, &ItemField::ALL)).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: "vWork:newItem42".into(), new_hash: String::new(), updated_at: None });
        assert_hygiene(&mock);

        // Patched, then the read back is rate limited: the same.
        let login = Login::default();
        let current = upstream(&login);
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push_ok(view_json(&login));
        mock.push_ok("Updated field: title");
        mock.push(failed("Error: API error 429 Too Many Requests"));
        mock.push_ok("bye");
        let item = current.clone().with(|i| i.label = "Renamed".into());
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, Some(current.external_hash.clone()), &[ItemField::Label])).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: "vWork:itemA".into(), new_hash: String::new(), updated_at: None });

        // The write itself failing is still an error.
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults_json());
        mock.push(failed("Error: API error 429 Too Many Requests"));
        mock.push_ok("bye");
        let item = ExternalItem::new("", "Bank").with(|i| {
            i.vault = Some("Work".into());
            i.password = PASSWORD.into();
        });
        assert_eq!(adapter(&mock).push(&push_req(WritebackOp::Upsert, item, None, &ItemField::ALL)).await.unwrap_err(), SyncError::Provider("rate_limited".into()));
    }

    #[test]
    fn short_codes_count_only_as_whole_words() {
        let read = |text: &str, stage| classify(&failed(text).unwrap(), stage);
        assert_eq!(read("Error: share Ab401cD== refused", Stage::Read), SyncError::Provider("pass_cli_failed".into()), "an id holding 401 is no 401");
        assert_eq!(read("Error: share x429y", Stage::Read), SyncError::Provider("pass_cli_failed".into()));
        assert_eq!(read("Error: item k2faQ", Stage::Read), SyncError::Provider("pass_cli_failed".into()));
        assert_eq!(read("Error: http 401: bad", Stage::Read), SyncError::BadCredential);
        assert_eq!(read("Error: (429)", Stage::Read), SyncError::Provider("rate_limited".into()));
        assert_eq!(read("Error: dns lookup failed", Stage::Read), SyncError::Provider("network_error".into()));
        assert_eq!(read(AGENT_REFUSED, Stage::Read), SyncError::Provider(AGENT_SESSION.into()));
        // A missing item only where an item is named as missing, and never
        // over a refused token.
        assert_eq!(read("Error: Item not found", Stage::Read), SyncError::NotFound);
        assert_eq!(read("Error: 404 not found", Stage::Read), SyncError::Provider("pass_cli_failed".into()));
        assert_eq!(read("Error: access token expired; item not found", Stage::Read), SyncError::BadCredential);
        assert!(has_word("a 2fa b", "2fa") && has_word("2fa", "2fa") && !has_word("x2fa", "2fa") && !has_word("2fax", "2fa"));
    }

    #[test]
    fn a_failure_is_read_without_carrying_its_text() {
        let out = CliOutput { status: 1, stdout: Zeroizing::new(Vec::new()), stderr: Zeroizing::new(format!("Error: password {PASSWORD} rejected").into_bytes()), truncated: false };
        let err = classify(&out, Stage::Write);
        assert_eq!(err, SyncError::Provider("pass_cli_failed".into()));
        assert!(!err.to_string().contains(PASSWORD));
        assert_eq!(classify(&out, Stage::Login), SyncError::BadCredential);
    }

    // ------------------------------------------------------------ VS-4R3

    /// The two vaults as the token they were rotated to lists them.
    fn rotated_json() -> String {
        json!({"vaults": [
            {"name": "Work", "vault_id": "vWork", "share_id": WORK_ROTATED},
            {"name": "Personal", "vault_id": "vPersonal", "share_id": PERSONAL_ROTATED},
        ]})
        .to_string()
    }

    /// A mock logged in, its vaults listed, then `answers`, then logged out.
    fn session(vaults: String, answers: Vec<Result<CliOutput, CliError>>) -> Arc<MockCommandRunner> {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        mock.push_ok("ok");
        mock.push_ok(vaults);
        for answer in answers {
            mock.push(answer);
        }
        mock.push_ok("bye");
        mock
    }

    fn ok(stdout: impl Into<Vec<u8>>) -> Result<CliOutput, CliError> {
        Ok(CliOutput::new(0, stdout))
    }

    fn trashed_json(login: &Login<'_>) -> String {
        let mut item = item_value(login);
        item["state"] = json!("Trashed");
        json!({"item": item, "attachments": []}).to_string()
    }

    fn jit_req(external_id: &str, vault: Option<&str>) -> JitFetchRequest {
        JitFetchRequest { source_id: "vs_pp".into(), external_id: external_id.into(), vault: vault.map(str::to_owned), secrets: secrets(), settings: BTreeMap::new() }
    }

    /// The runs between the vaults' listing and the logout.
    fn item_runs(mock: &MockCommandRunner) -> Vec<Vec<String>> {
        let runs = mock.runs();
        assert_eq!(runs.last().unwrap().args, ["logout"], "every answer was taken");
        runs[2..runs.len() - 1].iter().map(|run| run.args.clone()).collect()
    }

    fn view_args(share: &str, item: &str) -> Vec<String> {
        ["item", "view", &format!("--share-id={share}"), &format!("--item-id={item}"), "--output", "json"].map(str::to_owned).to_vec()
    }

    // As `pass-cli` 2.8.2 says each.
    const SHARE_GONE: &str = "Error: Error retrieving share\n\nCaused by:\n    Share with id shareWork== not found";
    const LIST_SHARE_GONE: &str = "Error: Error listing items\n\nCaused by:\n    Could not perform operation. Reason: NotExists";
    const VIEW_GONE: &str = "Error: Error retrieving item\n\nCaused by:\n    0: Error fetching item\n    1: Invalid status code: 422 Unprocessable Entity";
    const TRASH_GONE: &str = "Error: Error creating trash item request\n\nCaused by:\n    0: Error fetching item\n    1: Invalid status code: 422 Unprocessable Entity";
    const VIEW_NEVER: &str = "Error: Error retrieving item\n\nCaused by:\n    0: Error fetching item\n    1: Invalid status code: 400 Bad Request";
    const TRASH_NEVER: &str = "Error: Error trashing item\n\nCaused by:\n    0: Error creating trash item request\n    1: Error fetching item\n    2: Invalid status code: 400 Bad Request";
    const TRASHED_ALREADY: &str = "Error: Item must be in Active state to be trashed. Current state: Trashed";

    /// A login keeps its id when the token changes, whichever way it is read,
    /// and is reached through the new token's own share.
    #[tokio::test]
    async fn an_id_is_the_vaults_and_outlives_the_token() {
        let mut ids = Vec::new();
        for (vaults, share) in [(vaults_json(), WORK), (rotated_json(), WORK_ROTATED)] {
            let login = Login { share, ..Default::default() };
            let mock = session(vaults.clone(), vec![ok(whole_json(vec![item_value(&login)])), ok(whole_json(vec![]))]);
            let whole = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
            let mock = session(vaults, vec![failed(AGENT_REFUSED), ok(list_json(share, &["itemA"])), ok(view_json(&login)), ok(list_json(PERSONAL, &[]))]);
            let viewed = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
            assert_eq!(whole.items, viewed.items);
            ids.push((whole.items[0].external_id.clone(), whole.items[0].external_hash.clone()));
        }
        assert_eq!(ids[0].0, "vWork:itemA");
        assert_eq!(ids[0], ids[1]);

        let login = Login { share: WORK_ROTATED, ..Default::default() };
        let mock = session(rotated_json(), vec![ok(view_json(&login))]);
        assert_eq!(adapter(&mock).jit_fetch(&jit_req("vWork:itemA", None)).await.unwrap().external_id, "vWork:itemA");
        assert_eq!(item_runs(&mock), [view_args(WORK_ROTATED, "itemA")]);
        // The `vault` setting takes the vault's own id too.
        let mock = session(rotated_json(), vec![ok(whole_json(vec![]))]);
        adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[("vault", "vWork")])).await.unwrap();
        assert_eq!(item_runs(&mock), [whole_args(WORK_ROTATED)]);

        // An item that says no vault is given its share's; its share's own
        // id only where the list says none either.
        let of = |vaults: &str, item: serde_json::Value| {
            let list: VaultList = serde_json::from_str(vaults).unwrap();
            to_external(serde_json::from_value(item).unwrap(), &list.vaults, SALT).unwrap().external_id.clone()
        };
        let mut bare = item_value(&Login::default());
        bare["vault_id"] = json!("");
        assert_eq!(of(&vaults_json(), bare.clone()), "vWork:itemA");
        assert_eq!(of(&json!({"vaults": [{"name": "Work", "share_id": WORK}]}).to_string(), bare.clone()), format!("{WORK}:itemA"));
        bare["share_id"] = json!("");
        assert_eq!(of(&vaults_json(), bare), "itemA");
    }

    /// An id from before ids were a vault's, its token changed since: looked
    /// for in every vault, the old share never put on a command line.
    #[tokio::test]
    async fn an_old_tokens_id_is_looked_for_in_every_vault() {
        let old = format!("{PERSONAL}:itemA");
        let login = Login { share: PERSONAL_ROTATED, ..Default::default() };
        let current = upstream(&login);
        let never_old = |mock: &MockCommandRunner| assert!(!mock.runs().iter().any(|run| run.args.iter().any(|arg| arg.contains(PERSONAL))), "the old share");

        let mock = session(rotated_json(), vec![failed(VIEW_NEVER), ok(view_json(&login))]);
        assert_eq!(adapter(&mock).jit_fetch(&jit_req(&old, None)).await.unwrap().external_id, "vPersonal:itemA");
        assert_eq!(item_runs(&mock), [view_args(WORK_ROTATED, "itemA"), view_args(PERSONAL_ROTATED, "itemA")]);
        never_old(&mock);
        // Its vault named: there first, and nowhere else.
        let mock = session(rotated_json(), vec![ok(view_json(&login))]);
        adapter(&mock).jit_fetch(&jit_req(&old, Some(" personal "))).await.unwrap();
        assert_eq!(item_runs(&mock), [view_args(PERSONAL_ROTATED, "itemA")]);

        // A patch and a delete, each on the new share; its id the vault's after.
        let renamed = Login { title: "Renamed", ..Login { share: PERSONAL_ROTATED, ..Default::default() } };
        let item = current.clone().with(|i| {
            i.external_id.clone_from(&old);
            i.label = "Renamed".into();
        });
        let mock = session(rotated_json(), vec![ok(view_json(&login)), ok("Updated field: title"), ok(view_json(&renamed))]);
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Upsert, item.clone(), Some(current.external_hash.clone()), &[ItemField::Label])).await.unwrap();
        assert!(matches!(&outcome, PushOutcome::Applied { external_id, .. } if external_id == "vPersonal:itemA"), "{outcome:?}");
        assert_eq!(item_runs(&mock)[1][2], format!("--share-id={PERSONAL_ROTATED}"));
        never_old(&mock);
        let mock = session(rotated_json(), vec![ok(view_json(&login)), ok("moved to trash")]);
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Delete, item.clone(), Some(current.external_hash.clone()), &[])).await.unwrap();
        assert!(matches!(&outcome, PushOutcome::Applied { external_id, .. } if external_id == "vPersonal:itemA"), "{outcome:?}");
        assert_eq!(item_runs(&mock)[1], ["item", "trash", &format!("--share-id={PERSONAL_ROTATED}"), "--item-id=itemA"]);
        never_old(&mock);

        // In both, and nothing to tell which: never guessed. A name both
        // vaults have tells nothing.
        let work = Login { share: WORK_ROTATED, ..Default::default() };
        let twins = json!({"vaults": [{"name": "Same", "vault_id": "vWork", "share_id": WORK_ROTATED}, {"name": "same", "vault_id": "vPersonal", "share_id": PERSONAL_ROTATED}]}).to_string();
        for (vaults, hint) in [(rotated_json(), None), (rotated_json(), Some("Elsewhere")), (twins, Some("Same"))] {
            let mock = session(vaults, vec![ok(view_json(&work)), ok(view_json(&login))]);
            assert_eq!(adapter(&mock).jit_fetch(&jit_req(&old, hint)).await.unwrap_err(), SyncError::Provider(AMBIGUOUS_ITEM.into()), "{hint:?}");
        }

        // In none, its own vault being none of the token's: never said to be
        // gone, whatever is asked of it, nor its delete taken as done.
        let lost = SyncError::Provider(SHARE_NOT_FOUND.into());
        for id in [old.as_str(), "vElsewhere:itemA"] {
            let mock = session(rotated_json(), vec![failed(VIEW_NEVER), failed(VIEW_GONE)]);
            assert_eq!(adapter(&mock).jit_fetch(&jit_req(id, None)).await.unwrap_err(), lost, "{id}");
            assert_eq!(item_runs(&mock).len(), 2);
            for op in [WritebackOp::Delete, WritebackOp::Upsert] {
                let mock = session(rotated_json(), vec![failed(VIEW_NEVER), failed(VIEW_NEVER)]);
                let item = current.clone().with(|i| {
                    i.external_id = id.into();
                    i.vault = None;
                });
                let err = adapter(&mock).push(&push_req(op, item, Some(current.external_hash.clone()), &[ItemField::Label])).await.unwrap_err();
                assert_eq!(err, lost, "{id} {op:?}");
                assert_eq!(item_runs(&mock).len(), 2, "nothing written");
            }
        }
        // Gone from a vault the token has, or with no vault to its id: gone.
        for (id, answers) in [("vPersonal:itemA", vec![failed(VIEW_GONE)]), ("itemA", vec![failed(VIEW_NEVER), failed(VIEW_GONE)])] {
            let mock = session(rotated_json(), answers.clone());
            assert_eq!(adapter(&mock).jit_fetch(&jit_req(id, None)).await.unwrap_err(), SyncError::NotFound, "{id}");
            let mock = session(rotated_json(), answers);
            let item = current.clone().with(|i| i.external_id = id.into()).with(|i| i.vault = None);
            assert_eq!(adapter(&mock).push(&push_req(WritebackOp::Upsert, item, Some(current.external_hash.clone()), &[ItemField::Label])).await.unwrap_err(), SyncError::NotFound, "{id}");
        }
    }

    /// A vault the token cannot open is never a login gone.
    #[tokio::test]
    async fn a_share_not_found_is_never_an_item_deleted() {
        let current = upstream(&Login::default());
        let gone = SyncError::Provider(SHARE_NOT_FOUND.into());
        for op in [WritebackOp::Delete, WritebackOp::Upsert] {
            let mock = session(vaults_json(), vec![failed(SHARE_GONE)]);
            assert_eq!(adapter(&mock).push(&push_req(op, current.clone(), Some(current.external_hash.clone()), &[ItemField::Label])).await.unwrap_err(), gone, "{op:?}");
        }
        let mock = session(vaults_json(), vec![ok(view_json(&Login::default())), failed(SHARE_GONE)]);
        assert_eq!(adapter(&mock).push(&push_req(WritebackOp::Delete, current.clone(), Some(current.external_hash.clone()), &[])).await.unwrap_err(), gone, "as it is trashed");
        let mock = session(vaults_json(), vec![failed(SHARE_GONE)]);
        assert_eq!(adapter(&mock).jit_fetch(&jit_req("vWork:itemA", None)).await.unwrap_err(), gone);
        let mock = session(vaults_json(), vec![failed(LIST_SHARE_GONE)]);
        assert_eq!(adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap_err(), gone, "the pull fails: nothing is taken as deleted");
        for text in [SHARE_GONE, LIST_SHARE_GONE, "Error: Share with id x not found: item not found"] {
            for stage in [Stage::Read, Stage::Write, Stage::ItemView, Stage::ItemTrash] {
                assert_eq!(classify(&failed(text).unwrap(), stage), gone, "{text} at {stage:?}");
            }
            assert_eq!(classify(&failed(text).unwrap(), Stage::Login), SyncError::BadCredential);
        }
    }

    /// VS-4R4 Review 1, P2-1: a server that fails to answer for a share says
    /// nothing of the vault nor of the item: tried again, never a halt.
    #[tokio::test]
    async fn a_share_the_server_fails_to_look_up_is_no_vault_lost() {
        let failing = SyncError::Provider(CLI_FAILED.into());
        assert!(!pill_proto::vault::error_halts(&failing.status_code()) && !failing.permanent());
        for status in ["500 Internal Server Error", "502 Bad Gateway", "503 Service Unavailable", "422 Unprocessable Entity"] {
            let list = format!("Error: Error listing items\n\nCaused by:\n    0: Error opening items\n    1: Error getting share\n    2: Error fetching shares: Invalid status code: {status}");
            let view = format!("Error: Error retrieving share\n\nCaused by:\n    Invalid status code: {status}");
            for text in [&list, &view] {
                for stage in [Stage::Read, Stage::Write, Stage::ItemView, Stage::ItemTrash] {
                    assert_eq!(classify(&failed(text).unwrap(), stage), failing, "{text} at {stage:?}");
                }
            }
            let mock = session(vaults_json(), vec![failed(&list)]);
            assert_eq!(adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap_err(), failing, "{status}");
            let mock = session(vaults_json(), vec![failed(&view)]);
            assert_eq!(adapter(&mock).jit_fetch(&jit_req("vWork:itemA", None)).await.unwrap_err(), failing, "{status}");
            let current = upstream(&Login::default());
            let mock = session(vaults_json(), vec![failed(&view)]);
            assert_eq!(adapter(&mock).push(&push_req(WritebackOp::Delete, current.clone(), Some(current.external_hash.clone()), &[])).await.unwrap_err(), failing, "{status}: no delete taken as done");
        }
    }

    /// VS-4R4: a vault the pull's scope names and the token does not list
    /// refuses the pull before an item is read.
    #[tokio::test]
    async fn a_scoped_vault_the_token_lost_refuses_the_pull() {
        let scoped = |names: &[&str]| VaultSourceScope { vaults: names.iter().map(|name| (*name).to_owned()).collect(), ..Default::default() };
        let work_only = json!({"vaults": [{"name": "Work", "vault_id": "vWork", "share_id": WORK}]}).to_string();
        let renamed = json!({"vaults": [{"name": "Work", "vault_id": "vWork", "share_id": WORK}, {"name": "Home", "vault_id": "vPersonal", "share_id": PERSONAL}]}).to_string();
        let none = json!({"vaults": []}).to_string();
        let open = |vaults: &[(&str, &str, &str)]| -> Vec<OpenVault> { vaults.iter().map(|(name, id, share)| OpenVault { ids: [id, share].map(|id| (*id).to_owned()).into(), name: (*name).to_owned() }).collect() };
        for (vaults, names, settings, lost) in [
            (&work_only, &["Personal"][..], &[][..], &["Personal"][..]),
            (&work_only, &["Work", " personal "][..], &[][..], &["personal"][..]),
            (&renamed, &["Work", "Personal"][..], &[][..], &["Personal"][..]),
            (&none, &["Work"][..], &[][..], &["Work"][..]),
            // The setting leaves the other out: the scope's is not read.
            (&renamed, &["Work", "Home"][..], &[("vault", "Work")][..], &["Home"][..]),
        ] {
            let mock = session(vaults.clone(), vec![]);
            let err = adapter(&mock).pull(&pull_req(scoped(names), settings)).await.unwrap_err();
            // With all it does open, the setting's and the scope's or not: the
            // renamed one is told by its id.
            let still = if *vaults == renamed { open(&[("Work", "vWork", WORK), ("Home", "vPersonal", PERSONAL)]) } else if *vaults == work_only { open(&[("Work", "vWork", WORK)]) } else { vec![] };
            assert_eq!(err, SyncError::VaultsLost { named: lost.iter().map(|name| (*name).to_owned()).collect(), open: still }, "{names:?}");
            assert_eq!((err.code(), err.status_code().as_str(), err.permanent()), ("provider_error", SHARE_NOT_FOUND, false), "told as before");
            assert!(item_runs(&mock).is_empty(), "nothing read: {names:?}");
        }
        assert!(pill_proto::vault::error_halts(&SyncError::Provider(SHARE_NOT_FOUND.into()).status_code()));
        // Each there, whatever its case and spaces; a blank one names none.
        let mock = session(vaults_json(), vec![ok(whole_json(vec![item_value(&Login::default())])), ok(whole_json(vec![]))]);
        let batch = adapter(&mock).pull(&pull_req(scoped(&[" WORK ", "personal", " "]), &[])).await.unwrap();
        assert_eq!((batch.items.len(), batch.complete), (1, true));
    }

    /// VS-4R4: a pull says which vaults it read whole, by each id an item of
    /// theirs may be kept under, and none it could not.
    #[tokio::test]
    async fn a_pull_says_which_vaults_it_read() {
        const HIDDEN: &str = "Error: Viewing the contents of this item is not allowed by policy";
        let listed = |ids: &[&str]| Some(ids.iter().map(|id| (*id).to_owned()).collect::<BTreeSet<_>>());
        let both = listed(&["vWork", WORK, "vPersonal", PERSONAL]);
        let personal = listed(&["vPersonal", PERSONAL]);
        let odd = json!({"vaults": [{"name": "Odd", "vault_id": "vOdd", "share_id": "--show secrets"}, {"name": "Old", "share_id": WORK}]}).to_string();
        let view = |id: &'static str| ok(view_json(&Login { id, ..Default::default() }));
        let none = || ok(whole_json(vec![]));
        for (what, vaults, answers, settings, wanted, complete) in [
            ("empty vaults are read", vaults_json(), vec![none(), none()], &[][..], both.clone(), true),
            ("no vault at all", json!({"vaults": []}).to_string(), vec![], &[][..], listed(&[]), true),
            ("the setting's alone", vaults_json(), vec![none()], &[("vault", "Personal")][..], personal.clone(), true),
            ("an agent token", vaults_json(), vec![failed(AGENT_REFUSED), ok(list_json(WORK, &["itemA"])), view("itemA"), ok(list_json(PERSONAL, &[]))], &[][..], both, true),
            ("hidden by policy", vaults_json(), vec![failed(HIDDEN), none()], &[][..], personal.clone(), false),
            ("hidden from an agent", vaults_json(), vec![failed(AGENT_REFUSED), ok(list_json(WORK, &["itemA"])), failed(HIDDEN), ok(list_json(PERSONAL, &[]))], &[][..], personal.clone(), false),
            ("one item misread", vaults_json(), vec![failed(AGENT_REFUSED), ok(list_json(WORK, &["itemA", "itemB"])), failed(VIEW_GONE), view("itemB"), ok(list_json(PERSONAL, &[]))], &[][..], personal, false),
            ("a share that is no id, and a vault with none", odd, vec![none()], &[][..], listed(&[WORK]), false),
        ] {
            let open = match what {
                "no vault at all" => listed(&[]),
                "a share that is no id, and a vault with none" => listed(&["vOdd", "--show secrets", WORK]),
                _ => listed(&["vWork", WORK, "vPersonal", PERSONAL]),
            };
            let mock = session(vaults, answers);
            let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), settings)).await.unwrap();
            assert_eq!((batch.vaults_listed.clone(), batch.complete), (wanted, complete), "{what}");
            assert_eq!(batch.vaults_open, open, "{what}: open, though not read");
            item_runs(&mock);
        }
    }

    /// What the server says of one item it does not have is the item's only
    /// where one item was asked for.
    #[test]
    fn a_422_or_a_400_is_an_item_gone_only_of_one_item() {
        for text in [VIEW_GONE, TRASH_GONE, VIEW_NEVER, TRASH_NEVER] {
            for stage in [Stage::ItemView, Stage::ItemTrash] {
                assert_eq!(classify(&failed(text).unwrap(), stage), SyncError::NotFound, "{text} at {stage:?}");
            }
            for stage in [Stage::Read, Stage::Write] {
                assert_eq!(classify(&failed(text).unwrap(), stage), SyncError::Provider(CLI_FAILED.into()), "{text} at {stage:?}");
            }
            assert_eq!(classify(&failed(text).unwrap(), Stage::Login), SyncError::BadCredential);
        }
        // Not a number inside an id, nor any other status.
        // Nor a status of something that is not said to be the item.
        // Nor what only wraps an item's error, of a request refused.
        for text in ["Error: Error retrieving item\n\nCaused by:\n    Invalid status code: 400 Bad Request", "Error: Error creating trash item request\n\nCaused by:\n    Invalid status code: 422 Unprocessable Entity", "Error: Error fetching item x422y", "Error: Error fetching item: Invalid status code: 500", "Error: 422", "Error: Invalid status code: 422 Unprocessable Entity", "Error: Error refreshing session: Invalid status code: 400 Bad Request"] {
            for stage in [Stage::ItemView, Stage::ItemTrash] {
                assert_eq!(classify(&failed(text).unwrap(), stage), SyncError::Provider(CLI_FAILED.into()), "{text} at {stage:?}");
            }
        }
        assert_eq!(classify(&failed(TRASHED_ALREADY).unwrap(), Stage::ItemTrash), SyncError::Provider(ALREADY_TRASHED.into()));
    }

    /// A login in Proton Pass's trash is gone: neither pulled, fetched nor
    /// written to, and its delete is done with nothing run for it.
    #[tokio::test]
    async fn a_trashed_login_is_gone() {
        let login = Login::default();
        let current = upstream(&login);
        let trashed: serde_json::Value = serde_json::from_str(&trashed_json(&login)).unwrap();
        let mock = session(vaults_json(), vec![ok(whole_json(vec![trashed["item"].clone(), item_value(&Login { id: "itemB", ..Default::default() })])), ok(whole_json(vec![]))]);
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert_eq!((batch.items.iter().map(|i| i.external_id.as_str()).collect::<Vec<_>>(), batch.complete), (vec!["vWork:itemB"], true));
        let mock = session(vaults_json(), vec![failed(AGENT_REFUSED), ok(list_json(WORK, &["itemA"])), ok(trashed_json(&login)), ok(list_json(PERSONAL, &[]))]);
        let batch = adapter(&mock).pull(&pull_req(VaultSourceScope::default(), &[])).await.unwrap();
        assert!(batch.items.is_empty() && batch.complete, "trashed as it was read");

        let mock = session(vaults_json(), vec![ok(trashed_json(&login))]);
        assert_eq!(adapter(&mock).jit_fetch(&jit_req("vWork:itemA", None)).await.unwrap_err(), SyncError::NotFound);
        let mock = session(vaults_json(), vec![ok(trashed_json(&login))]);
        let item = current.clone().with(|i| i.label = "Renamed".into());
        assert_eq!(adapter(&mock).push(&push_req(WritebackOp::Upsert, item, Some(current.external_hash.clone()), &[ItemField::Label])).await.unwrap_err(), SyncError::NotFound);
        assert_eq!(item_runs(&mock).len(), 1, "nothing written");

        // Its delete, on whichever revision.
        let done = PushOutcome::Applied { external_id: "vWork:itemA".into(), new_hash: String::new(), updated_at: None };
        let delete = |base: &str| push_req(WritebackOp::Delete, current.clone(), Some(base.to_owned()), &[]);
        for base in [current.external_hash.as_str(), "h1:older"] {
            let mock = session(vaults_json(), vec![ok(trashed_json(&login))]);
            assert_eq!(adapter(&mock).push(&delete(base)).await.unwrap(), done);
            assert_eq!(item_runs(&mock), [view_args(WORK, "itemA")], "no trash run");
        }
        // Trashed, or deleted for good, between the two runs.
        for answers in [vec![failed(TRASHED_ALREADY)], vec![failed(TRASH_GONE), failed(VIEW_GONE)], vec![failed(TRASH_GONE), ok(trashed_json(&login))]] {
            let mock = session(vaults_json(), [vec![ok(view_json(&login))], answers].concat());
            assert_eq!(adapter(&mock).push(&delete(&current.external_hash)).await.unwrap(), done);
            item_runs(&mock);
        }
        // Refused for something else, the login still there: not done.
        for answers in [vec![failed("Error: Error creating trash item request\n\nCaused by:\n    Invalid status code: 422 Unprocessable Entity")], vec![failed(TRASH_NEVER), ok(view_json(&login))]] {
            let mock = session(vaults_json(), [vec![ok(view_json(&login))], answers].concat());
            assert_eq!(adapter(&mock).push(&delete(&current.external_hash)).await.unwrap_err(), SyncError::Provider(CLI_FAILED.into()));
            item_runs(&mock);
        }
        // Deleted for good before: done.
        let mock = session(vaults_json(), vec![failed(VIEW_GONE)]);
        assert_eq!(adapter(&mock).push(&delete(&current.external_hash)).await.unwrap(), done);
    }

    /// What a patch would refuse is said before the change is kept, with
    /// nothing run; a name, and a website added, are taken.
    #[test]
    fn a_change_no_patch_writes_is_refused_before_it_is_kept() {
        let mock = Arc::new(MockCommandRunner::new().installed(PASS_CLI));
        let proton = adapter(&mock);
        let none = BTreeMap::new();
        let kept = upstream(&Login { note: "kept", ..Default::default() });
        let check = |wanted: &ExternalItem, changed: &[ItemField]| proton.check_writeback_edit(&none, &kept, wanted, &changed.iter().copied().collect());
        let refused = |code: &str| Err(SyncError::Invalid(code.into()));
        let renamed = kept.clone().with(|i| {
            i.label = "Renamed".into();
            i.urls.push("https://github.com/enterprise".into());
        });
        assert_eq!(check(&renamed, &[ItemField::Label, ItemField::Urls]), Ok(()));
        assert_eq!(check(&kept, &[]), Ok(()));
        for (field, wanted) in [
            (ItemField::Password, kept.clone().with(|i| i.password = "another".into())),
            (ItemField::Username, kept.clone().with(|i| i.username = "bob".into())),
            (ItemField::Notes, kept.clone().with(|i| i.notes = Some("another".into()))),
            (ItemField::TotpUri, kept.clone().with(|i| i.totp_uri = Some("JBSWY3DPEHPK3PXP".into()))),
            // Changed here before it was refused, and still not upstream's.
            (ItemField::Password, kept.clone()),
        ] {
            assert_eq!(check(&wanted, &[ItemField::Label, field]), refused(SECRET_UPDATE_REFUSED), "{field:?}");
        }
        assert_eq!(check(&kept.clone().with(|i| i.urls.clear()), &[ItemField::Urls]), refused(URL_REMOVAL_REFUSED));
        assert_eq!(check(&kept.clone().with(|i| i.urls.push("https://a.example/x,y".into())), &[ItemField::Urls]), refused("url_with_comma"));
        assert_eq!(check(&kept.clone().with(|i| i.label = "  ".into()), &[ItemField::Label]), refused("empty_label"));
        let new = kept.clone().with(|i| i.external_id.clear());
        assert_eq!(proton.check_writeback_create(&none, &new), refused(NOTES_REFUSED));
        assert_eq!(proton.check_writeback_create(&none, &new.with(|i| i.notes = None)), Ok(()));
        assert!(mock.runs().is_empty());
    }

    /// An address Pill cannot read is never kept here, so a website added is
    /// no removal of it.
    #[test]
    fn an_app_link_left_out_here_is_no_url_removed() {
        let there = upstream(&Login { autofill: &["https://github.com/login", "android://com.github"], ..Default::default() });
        let wanted = there.clone().with(|i| i.urls = vec!["https://github.com/login".into(), "https://gist.github.com".into()]);
        assert_eq!(patch_fields(&there, &wanted, &BTreeSet::from([ItemField::Urls])).unwrap(), ["urls=https://gist.github.com"]);
        // Nor is one a pull leaves out: too long, or past the most it carries.
        let long = format!("https://github.com/{}", "x".repeat(URL_BYTES_MOST));
        let many: Vec<String> = (0..=URLS_MOST).map(|n| format!("https://h{n}.example/")).collect();
        for (there, kept) in [(vec!["https://github.com/login".to_owned(), long], 1), (many, URLS_MOST)] {
            let there = ExternalItem::new("a", "GitHub").with(|i| i.urls = there);
            let wanted = there.clone().with(|i| {
                i.urls.truncate(kept);
                i.urls.push("https://gist.github.com".into());
            });
            assert_eq!(patch_fields(&there, &wanted, &BTreeSet::from([ItemField::Urls])).unwrap(), ["urls=https://gist.github.com"]);
            let fewer = wanted.with(|i| drop(i.urls.remove(0)));
            assert_eq!(patch_fields(&there, &fewer, &BTreeSet::from([ItemField::Urls])).unwrap_err(), SyncError::Invalid(URL_REMOVAL_REFUSED.into()));
        }
    }
}
