//! One synced login that cannot be read, taken again from its manager
//! (`vault.item_retake`): what is noted of where it came from is broken, so no
//! sync touches it ([`Unplaced`]) and nothing else lets go of it alone.
//!
//! Its manager is asked first, and Pill's copy is written over only once the
//! login was found there: a manager that is away changes nothing. It keeps its
//! name, and with it the access the owner gave it.

use super::*;

/// How a login of a pull was told to be the one that cannot be read, the
/// surest last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ToldBy {
    /// It would be kept under that name, and no other there would.
    Label,
    /// Only it would be kept under that name: its id's digest is in it.
    OwnName,
    /// It is as the one kept was at its last sync.
    Content,
    /// Its manager's id for it.
    Id,
}

/// The login found in its manager, as it is kept from then on.
pub(super) struct Found {
    source: VaultSource,
    told: ToldBy,
    sealed: Zeroizing<String>,
    typed: Typed,
    prov: Provenance,
}

/// What a source's manager, asked and answering, says of the login.
pub(super) enum Answer {
    Found(Box<Found>),
    /// It does not have it.
    Gone,
    /// It is not found, nor known to be gone, and why. No reason to let go of
    /// Pill's copy, whatever the owner agreed to; nor is it in the way of
    /// another source's that has it by its id.
    Unsure(NotRun),
}

/// The one of `there` that `is`, where no other is.
fn only<T>(there: &[T], is: impl Fn(&T) -> bool) -> Option<&T> {
    let mut found = there.iter().filter(|one| is(one));
    found.next().filter(|_| found.next().is_none())
}

/// Whether `there` may be the login noted as `here`: of its kind, and of its
/// username where both have one. What is not read of it says nothing.
fn may_be_same(here: Option<&Typed>, there: &Typed) -> bool {
    let Some(here) = here else { return true };
    let username = |typed: &Typed| typed.meta.as_ref().and_then(|meta| meta.get("username")).and_then(serde_json::Value::as_str).filter(|name| !name.is_empty()).map(str::to_owned);
    here.kind == there.kind && username(here).zip(username(there)).is_none_or(|(here, there)| here == there)
}

/// Whether the vault `lost`, which is not in `pulled`, was kept from may be one
/// `source`'s credential opens no more, so nothing is known of it: by the vault
/// its id names, where the pull tells which are open, or else by any vault of
/// the source's that is lost. One open and left out by the scope is not.
fn vault_may_be_lost(source: &VaultSource, kept: &SyncedItems, lost: &UnreadItem, pulled: &Pulled) -> bool {
    let open = pulled.vaults_open.as_ref().or(pulled.vaults_listed.as_ref());
    let vault = lost.external_id.as_deref().and_then(|id| id.split_once(':')).map(|(vault, _)| vault.trim()).filter(|vault| !vault.is_empty());
    match open.zip(vault) {
        Some((open, vault)) => !open.contains(vault),
        None => tells_lost(&source.status) || open.is_some_and(BTreeSet::is_empty) || kept.items.iter().any(|(_, prov)| in_lost_vault(source, prov, open)),
    }
}

/// The login of `pulled` that `name`, kept of `source` and not read, is. Never
/// one kept under another name, nor, where its manager's id for it is known,
/// one of another id, however like it: that is another login, which would be
/// given this one's access. Nor is it gone while the pull has it and it is
/// only not kept, or does not read the vault it was in.
pub(super) fn found_in(keys: &Keys, source: &VaultSource, salt: &[u8], pulled: &Pulled, name: &str, now: Millis) -> Result<Answer, String> {
    let kept = kept_of(keys, source)?;
    let Some(lost) = kept.unread.iter().find(|item| item.name == name) else { return Ok(Answer::Gone) };
    let others = kept.unread.iter().filter(|item| item.name != name).filter_map(|item| item.external_id.as_deref());
    let taken: HashSet<&str> = kept.items.iter().map(|(_, prov)| prov.external_id.as_str()).chain(others).collect();
    let free = |item: &ExternalItem| !item.external_id.trim().is_empty() && !taken.contains(item.external_id.as_str());
    let there: Vec<(&ExternalItem, Normal)> = pulled
        .items
        .iter()
        .filter(|item| free(item) && vs::scope_takes(&source.scope, item))
        .filter_map(|item| normalize_for(item, source.mode).ok().map(|normal| (item, normal)))
        .collect();
    let id = lost.external_id.as_deref().filter(|id| !id.trim().is_empty());
    // Under another id, it is told only from all there is, and while none has
    // its own.
    let left_out = pulled.not_kept.as_deref().unwrap_or_default();
    let may_have_moved = gives_new_ids(source) && pulled.complete && id.is_some_and(|id| pulled.items.iter().map(|item| &item.external_id).chain(left_out).all(|there| there != id));
    let by_id = || {
        let id = id?;
        let moved = || may_have_moved.then(|| only(&there, |(item, _)| item_id(&item.external_id) == item_id(id))).flatten();
        only(&there, |(item, _)| item.external_id == id).or_else(moved)
    };
    // By anything but its id, only where that is not known, and of all there
    // is: what it held, or its label, may be another's too.
    let by_others = id.is_none() && pulled.complete;
    let by_content = || {
        let hash = lost.synced_hash.as_ref()?.as_deref()?;
        only(&there, |(_, normal)| vs::item_hash(salt, &normal.item) == hash)
    };
    let typed = keys.try_secret_typed(name).ok().flatten();
    let own_name = |item: &ExternalItem, label: &str| vs::keys::vault_key_disambiguated(source.provider, item.vault.as_deref(), label, &source.id, &item.external_id) == name;
    let by_name = |item: &ExternalItem, label: &str| vs::vault_key(source.provider, item.vault.as_deref(), label) == name;
    let label = |normal: &Normal| normal.typed.label.clone().unwrap_or_default();
    let by_own_name = || only(&there, |(item, normal)| own_name(item, &label(normal)));
    let by_label = || only(&there, |(item, normal)| by_name(item, &label(normal)) && may_be_same(typed.as_ref(), &normal.typed));
    let found = by_id()
        .map(|one| (ToldBy::Id, one))
        .or_else(|| by_others.then(by_content).flatten().map(|one| (ToldBy::Content, one)))
        .or_else(|| by_others.then(by_own_name).flatten().map(|one| (ToldBy::OwnName, one)))
        .or_else(|| by_others.then(by_label).flatten().map(|one| (ToldBy::Label, one)));
    if let Some((told, (item, normal))) = found {
        let read_only = source.direction == SyncDirection::PullOnly || !pulled.writeback;
        return Ok(Answer::Found(Box::new(Found {
            told,
            sealed: sealed_for_mode(source, normal),
            typed: normal.typed.clone(),
            prov: synced_from(source, item, &vs::item_hash(salt, &normal.item), &field_hashes(salt, &normal.item), read_only, SyncState::Synced, now),
            source: source.clone(),
        })));
    }
    // There all the same, by its id or, that not known, by its name: left out
    // by the source's scope, nothing Pill can keep, or its id is another's too.
    let is_it = |there: &str| id.is_some_and(|id| there == id || may_have_moved && !taken.contains(there) && item_id(there) == item_id(id));
    let not_kept = pulled.items.iter().find_map(|item| {
        let why = if !vs::scope_takes(&source.scope, item) {
            Some("invalid")
        } else if normalize_for(item, source.mode).is_err() {
            Some("not_yet_implemented")
        } else {
            None
        };
        match id {
            Some(_) => is_it(&item.external_id).then(|| why.unwrap_or(AMBIGUOUS_ID)),
            None => why.filter(|_| free(item) && (own_name(item, &label_of(item)) || by_name(item, &label_of(item)))),
        }
    });
    // Or the pull left it out (a passkey alone has no password to keep), and
    // says so by its id.
    let not_kept = not_kept.or_else(|| left_out.iter().any(|there| is_it(there)).then_some("not_yet_implemented"));
    Ok(match not_kept {
        Some(why) => Answer::Unsure(NotRun::new(why)),
        None if vault_may_be_lost(source, &kept, lost, pulled) => Answer::Unsure(NotRun::new(SHARE_NOT_FOUND)),
        // An older machine's pull does not say what it left out.
        None if id.is_some() && pulled.not_kept.is_none() => Answer::Unsure(NotRun::new(PULL_INCOMPLETE)),
        None => Answer::Gone,
    })
}

impl WayIn {
    /// Takes one synced login that cannot be read again from its manager, or
    /// answers what the owner is to agree to first. Done for one whose source
    /// is not known too: then every source it may be of is asked.
    pub(super) async fn vault_item_retake(&self, retake: v::VaultItemRetake) -> Result<Applied, Rejected> {
        let name = retake.name.trim().to_owned();
        let answer = |outcome: v::RetakeOutcome, error: Option<String>| Ok(self.vault_sync_done(Output::VaultItemRetaken { name: name.clone(), outcome, error }));
        // Agreed that Pill's copy goes, any change to it goes too.
        let may_lose = |keys: &Keys| match retake.agreed {
            Some(_) => Ok(false),
            None => keys.may_hold_a_change(&name).map_err(|error| Rejected::Failed { error }),
        };
        let sources = self.retake_sources(&name).await?;
        if may_lose(&self.keys)? {
            return answer(v::RetakeOutcome::ChangeMayBeLost, None);
        }
        // Each source's run, held to the end: no sync of it in between. Always
        // in the order of their ids, as the record has them.
        let mut runs = Vec::with_capacity(sources.len());
        let mut asked = Vec::with_capacity(sources.len());
        let mut best: Option<Found> = None;
        let mut tied = false;
        // Why one could not be asked, and why one asked does not know.
        let (mut failed, mut unsure): (Option<NotRun>, Option<NotRun>) = (None, None);
        for source in sources {
            runs.push(Running::wait(&source.id).await?);
            // As it is by then; disconnected meanwhile, it is asked nothing.
            let source = match self.vault_source(&source.id).await {
                Ok(source) => source,
                Err(refused @ Rejected::Failed { .. }) => return Err(refused),
                Err(_) => continue,
            };
            match self.retake_found(&source, &name).await {
                Ok(Answer::Found(found)) => match best.as_ref().map(|best| found.told.cmp(&best.told)) {
                    None | Some(std::cmp::Ordering::Greater) => (best, tied) = (Some(*found), false),
                    Some(std::cmp::Ordering::Equal) => tied = true,
                    Some(std::cmp::Ordering::Less) => {}
                },
                Ok(Answer::Gone) => {}
                Ok(Answer::Unsure(why)) => unsure = unsure.or(Some(why)),
                Err(why) => failed = failed.or(Some(why)),
            }
            asked.push(source);
        }
        if asked.is_empty() {
            return Err(Rejected::invalid(NOWHERE_TO_ASK));
        }
        // One that did not answer may have it, by its id too. One that did, and
        // does not know, only where no other has it by its id.
        let by_id = best.as_ref().is_some_and(|best| best.told == ToldBy::Id);
        let unsure = if by_id { tied.then(|| NotRun::new(AMBIGUOUS_ID)) } else { unsure };
        if let Some(why) = failed.or(unsure) {
            return answer(v::RetakeOutcome::Failed, Some(why.status_code()));
        }
        let found = best.filter(|_| !tied);
        if found.is_none() && retake.agreed != Some(v::RetakeAgreed::NotFound) {
            return answer(v::RetakeOutcome::NotFound, None);
        }
        // Until the policy of one let go is gone too.
        let names = names_held(&self.keys, asked.iter().map(|source| source.provider).collect()).await;
        let writing = self.vault_writing().await?;
        // Let go of or read again as its manager was asked.
        self.unread_source_of(&name)?;
        if may_lose(&self.keys)? {
            return answer(v::RetakeOutcome::ChangeMayBeLost, None);
        }
        // What a write-back of it was last refused with, let go with it, and
        // what all of each source's were: no run follows to tell them anew.
        let before: Vec<(Option<String>, BTreeSet<String>)> =
            asked.iter().map(|source| (self.keys.try_writeback_of(&source.id, &name).ok().flatten().and_then(|queued| queued.last_error), told_by_writebacks(&self.keys, &source.id))).collect();
        let outcome = if let Some(found) = found {
            let held_value = found.source.mode == SyncMode::JitMetadata && may_hold_value(&self.keys, &name, None);
            self.keys.retake_synced_secret(&name, &found.sealed, self.clock.now(), &found.typed, &found.prov).map_err(|error| Rejected::Failed { error })?;
            if held_value {
                scrubbed(&self.keys, &found.source);
            }
            drop(writing);
            eprintln!("pill-hub: the owner took `{name}`, which could not be read, again from source `{}`", found.source.id);
            v::RetakeOutcome::Taken
        } else {
            self.keys.drop_secret(&name).map_err(|error| Rejected::Failed { error })?;
            drop(writing);
            self.let_go_swept(true).await;
            self.clear_policies_as_owner(std::slice::from_ref(&name)).await;
            eprintln!("pill-hub: the owner let `{name}`, which could not be read and its manager does not have, go");
            v::RetakeOutcome::Removed
        };
        drop(names);
        for (source, (let_go, told)) in asked.iter().zip(before) {
            self.note_read_again(source, let_go, &told).await;
        }
        answer(outcome, None)
    }

    /// Which source synced `name`, whose provenance cannot be read: refused
    /// where it can, or where no source synced it.
    fn unread_source_of(&self, name: &str) -> Result<ItemSource, Rejected> {
        let failed = |error| Rejected::Failed { error };
        match self.keys.try_source_of(name).map_err(failed)? {
            ItemSource::Own => Err(Rejected::invalid("no password manager synced this login: there is nowhere to take it from")),
            of => match self.keys.try_provenances().map_err(failed)?.unread.contains_key(name) {
                true => Ok(of),
                false => Err(Rejected::invalid("this login can be read: there is nothing to take again")),
            },
        }
    }

    /// The sources `name`, which cannot be read, may be of: its own, or, that
    /// not known, each of the manager it is named after.
    async fn retake_sources(&self, name: &str) -> Result<Vec<VaultSource>, Rejected> {
        let of = self.unread_source_of(name)?;
        let mut sources = self.vault_sources().await?;
        sources.retain(|source| match &of {
            ItemSource::Of(id) => source.id == *id,
            _ => v::VaultProvider::of_name(name).is_none_or(|provider| provider == source.provider),
        });
        sources.sort_by(|a, b| a.id.cmp(&b.id));
        if sources.is_empty() {
            return Err(Rejected::invalid(NOWHERE_TO_ASK));
        }
        Ok(sources)
    }

    /// `name` in what `source`'s manager has now, or why that is not known.
    /// Under the source's run, which the caller holds.
    async fn retake_found(&self, source: &VaultSource, name: &str) -> Result<Answer, NotRun> {
        if self.withheld(source.provider) {
            return Err(NotRun::new("provider_unavailable"));
        }
        if misplaced(source.provider, source.locality) {
            return Err(NotRun::new(LOCALITY_MISMATCH));
        }
        let opened = open_source(&self.keys, &source.id).map_err(|_| NotRun::new("source_key_missing"))?;
        let pulled = self.pull_items(source, &opened).await?;
        let found = found_in(&self.keys, source, &opened.salt, &pulled, name, self.clock.now()).map_err(|why| {
            eprintln!("pill-hub: what is kept of source `{}` could not be read, and `{name}` is not taken again: {why}", source.id);
            NotRun::new(STORE_FAILED)
        })?;
        // Not read whole, it may be in what was left out.
        if !pulled.complete && matches!(found, Answer::Gone) {
            return Err(NotRun::new(PULL_INCOMPLETE));
        }
        Ok(found)
    }

    /// `source`'s status once one of its items that could not be read can, or
    /// is gone: no run follows to tell its error anew. Left as it is where the
    /// error is of something else.
    async fn note_read_again(&self, source: &VaultSource, let_go: Option<String>, told: &BTreeSet<String>) {
        let unwritten = failed_writeback_code(&self.keys, &source.id);
        let unread = keeps_unread(&self.keys, source);
        let of = unread_of(unread, items_unread(&self.keys, source));
        let none_owed = self.keys.writebacks_owed(&source.id).is_ok_and(|owed| owed.items.is_empty() && owed.unread.is_empty());
        self.note_status(source, |status| {
            let was_unread = !status.halted && !unread && status.last_error_code.as_deref() == Some(STORE_FAILED);
            let over = none_owed || let_go.is_some() && status.last_error_code == let_go;
            if was_unread || over && is_push_error(status, told, unread) {
                let told_store_failed = status.last_error_code.as_deref() == Some(STORE_FAILED);
                told_or_cleared(status, told_beside(unwritten, of), self.clock.now());
                // What failed in a row was that: nothing is tried again for it.
                if told_store_failed && status.last_error_code.as_deref() != Some(STORE_FAILED) {
                    status.consecutive_failures = 0;
                }
            }
        })
        .await;
    }
}

/// No source is left to take a login again from.
const NOWHERE_TO_ASK: &str = "the password manager this login came from is not connected: delete the login instead";

/// Its manager answered, but not with every login it has.
const PULL_INCOMPLETE: &str = "pull_incomplete";

/// More than one login has the id, as a manager says of its own too.
const AMBIGUOUS_ID: &str = "ambiguous_item_id";
