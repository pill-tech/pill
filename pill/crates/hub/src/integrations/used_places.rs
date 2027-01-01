//! Where each profile, and each connection's own use, has been signed in: a
//! machine keeps a profile's folder and secrets by its slug alone, so what one
//! left there would be the next one's of that name.
//!
//! One list ([`LEDGER`]), kept in the hub's key store as the list of handed
//! sign-ins is ([`super::oauth_pkce`]): each [`Used`] place is noted before the
//! first order that may leave anything there is sent, and goes only once its
//! machine says that what it kept is gone. It holds no secret. So:
//!
//! - a profile moved to another machine and then removed is wiped off both (a
//!   forge's, off the one it left as it moves: [`super::wipe_targets`]);
//! - what a machine away kept of a removed profile is still known to be there
//!   after the hub starts again ([`crate::files::Files::settle_used`]), and it
//!   is asked for it as it is back ([`super::wipes_node_back`]).
//!
//! A place is owed a wipe once its `by` is gone, has another slug or, a
//! forge's, is on another machine ([`owed`]); nothing is ever wiped for want of
//! an entry. Once this hub knows
//! that it is, the list says so too ([`UsedPlaces::owe`]), until its machine
//! says it is done.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use pill_proto::{IntegrationConnectionRow, IntegrationProfileRow, Millis, NodeId};
use pill_record::{SqliteStore, StoreError};
use serde::{Deserialize, Serialize};

use super::pair_node;
use crate::files::ProfileOnNode;
use crate::keys::Keys;

/// The name the list is kept under: the hub's own
/// ([`crate::remote_mcp::reserved`]), and never a sign-in's key.
const LEDGER: &str = "remote_mcp:@used";

/// A slug on a machine, and one that used it there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Used {
    pub node: NodeId,
    pub integration: String,
    pub slug: String,
    /// The profile's id, or the connection's for its own use.
    pub by: String,
}

impl Used {
    pub fn of((node, integration, slug): &ProfileOnNode, by: &str) -> Used {
        Used { node: node.clone(), integration: integration.clone(), slug: slug.clone(), by: by.to_owned() }
    }

    pub fn is_at(&self, (node, integration, slug): &ProfileOnNode) -> bool {
        self.node == *node && self.integration == *integration && self.slug == *slug
    }

    pub fn place(&self) -> ProfileOnNode {
        (self.node.clone(), self.integration.clone(), self.slug.clone())
    }
}

/// One of the list, as it is kept.
#[derive(Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    used: Used,
    /// This hub knew it was to be wiped ([`UsedPlaces::owe`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owed: bool,
}

/// Each place used, and whether it is known to be owed a wipe.
type Known = HashMap<Used, bool>;

/// The list as it is kept, and as it was last read or written here: the hub
/// alone writes it.
#[derive(Default)]
pub(crate) struct UsedPlaces {
    known: Mutex<Option<Known>>,
}

impl UsedPlaces {
    /// `look` at the list, read once. An error where the key store does not
    /// answer. One that does not parse is taken as empty, said once: it is
    /// written over by the next change.
    fn with<T>(&self, keys: &Keys, look: impl FnOnce(&mut Known) -> T) -> Result<T, String> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.is_none() {
            let kept = keys.try_secret(LEDGER)?.map(|(text, _)| serde_json::from_str::<Vec<Kept>>(&text));
            *known = Some(match kept {
                Some(Ok(all)) => all.into_iter().map(|kept| (kept.used, kept.owed)).collect(),
                Some(Err(err)) => {
                    eprintln!("pill-hub: the list of machines profiles were used on does not read, and is begun again: {err}");
                    Known::new()
                }
                None => Known::new(),
            });
        }
        Ok(look(known.get_or_insert_default()))
    }

    /// Changes the list: known as changed only once it is kept so.
    fn change(&self, keys: &Keys, now: Millis, change: impl FnOnce(&mut Known)) -> Result<(), String> {
        self.with(keys, |known| {
            let mut all = known.clone();
            change(&mut all);
            if all == *known {
                return Ok(());
            }
            if all.is_empty() {
                keys.drop_secret(LEDGER)?;
            } else {
                // In one order, so the same list is the same text.
                let mut sorted: Vec<Kept> = all.iter().map(|(used, owed)| Kept { used: used.clone(), owed: *owed }).collect();
                sorted.sort_by(|a, b| {
                    let of = |kept: &Kept| (kept.used.node.to_string(), kept.used.integration.clone(), kept.used.slug.clone(), kept.used.by.clone());
                    of(a).cmp(&of(b))
                });
                keys.put_hub_secret(LEDGER, &serde_json::to_string(&sorted).map_err(|err| err.to_string())?, now)?;
            }
            *known = all;
            Ok(())
        })?
    }

    /// Noted already, as nearly every order's is, nothing is written.
    pub fn note(&self, keys: &Keys, now: Millis, places: Vec<Used>) -> Result<(), String> {
        if self.with(keys, |all| places.iter().all(|used| all.contains_key(used)))? {
            return Ok(());
        }
        self.change(keys, now, |all| {
            for used in places {
                all.entry(used).or_insert(false);
            }
        })
    }

    /// What is at `at` is known to be owed a wipe, whoever has its slug by the
    /// time a hub starts again ([`settled`]).
    pub fn owe(&self, keys: &Keys, now: Millis, at: &ProfileOnNode) -> Result<(), String> {
        self.change(keys, now, |all| all.iter_mut().filter(|(used, _)| used.is_at(at)).for_each(|(_, owed)| *owed = true))
    }

    /// The places known to be owed one.
    pub fn owing(&self, keys: &Keys) -> Result<HashSet<ProfileOnNode>, String> {
        self.with(keys, |all| all.iter().filter(|(_, owed)| **owed).map(|(used, _)| used.place()).collect())
    }

    /// What is at the place of `by` is that one's own, whoever used it before.
    pub fn taken_over(&self, keys: &Keys, now: Millis, by: &Used) -> Result<(), String> {
        self.change(keys, now, |all| {
            all.retain(|used, _| !used.is_at(&by.place()));
            all.insert(by.clone(), false);
        })
    }

    /// `at` was wiped: whoever used it left nothing there.
    pub fn wiped(&self, keys: &Keys, now: Millis, at: &ProfileOnNode) -> Result<(), String> {
        self.change(keys, now, |all| all.retain(|used, _| !used.is_at(at)))
    }

    pub fn all(&self, keys: &Keys) -> Result<Vec<Used>, String> {
        self.with(keys, |all| all.keys().cloned().collect())
    }

    pub fn has(&self, keys: &Keys, used: &Used) -> Result<bool, String> {
        self.with(keys, |all| all.contains_key(used))
    }

    /// Who else than `by` used `at`.
    pub fn others(&self, keys: &Keys, at: &ProfileOnNode, by: Option<&str>) -> Result<Vec<Used>, String> {
        self.with(keys, |all| all.keys().filter(|used| used.is_at(at) && Some(used.by.as_str()) != by).cloned().collect())
    }
}

/// Whether what `used` left at its place is nobody's any more: its profile is
/// gone or goes by another slug now, or its connection is gone. One only moved
/// to another machine is there still, and may yet be moved back.
///
/// But for a forge's, which is wiped off each machine it is moved off
/// ([`super::wipe_targets`]). That is told from where it is now, and not by
/// [`UsedPlaces::owe`] alone: a hub that stopped between the move and that would
/// leave the sign-in there, known to nobody. With no machine named it is used on
/// any, and has left none.
///
/// A forge's connection's own use is wiped as it moves too, but is not told from
/// where that is now: its owner may have set it up on another machine before
/// moving it there. Were the hub to stop right between the two, what it left
/// stays listed, and is wiped as it is next moved to a third machine or
/// disconnected. Not as it is moved straight back: it is in use there again.
pub(crate) fn owed(store: &SqliteStore, used: &Used) -> Result<bool, StoreError> {
    if let Some(row) = store.find::<IntegrationProfileRow>(&used.by)? {
        if row.slug != used.slug {
            return Ok(true);
        }
        if !super::git_token_kept(&row.integration_id) {
            return Ok(false);
        }
        let connection = store.integration_connection_of(&row.integration_id)?;
        return Ok(pair_node(connection.as_ref(), Some(&row)).is_some_and(|on| on != used.node));
    }
    Ok(store.find::<IntegrationConnectionRow>(&used.by)?.is_none())
}

/// What a hub that starts finds of its list ([`settled`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    /// Still to be wiped before another uses it.
    pub owed: Vec<ProfileOnNode>,
    /// Another's own by now, so never wiped for the one before: whose, there.
    pub anothers: Vec<Used>,
}

/// What of `all` is still owed a wipe as the hub starts: each of `owing`,
/// which this hub knew of ([`UsedPlaces::owing`]), and what was found to be
/// since.
///
/// But of the latter, not where a profile there now was found signed in though
/// this hub never noted it anywhere: a hub from before this list ran meanwhile
/// (gone back to, then updated again), and removed the one before, and it is
/// that one's sign-in by now. That alone says nothing of one of `owing`: a
/// profile given its slug since looks the same. `hosted`: whether an
/// integration's server is hosted, whose check asks no machine and so proves
/// nothing of one.
pub(crate) fn settled(store: &SqliteStore, all: &[Used], owing: &HashSet<ProfileOnNode>, hosted: impl Fn(&str) -> bool) -> Result<Settled, StoreError> {
    let mut found = Settled { owed: owing.iter().cloned().collect(), anothers: Vec::new() };
    let (mut profiles, mut connections) = (None, None);
    for used in all {
        let at = used.place();
        if found.owed.contains(&at) || found.anothers.iter().any(|by| by.is_at(&at)) || !owed(store, used)? {
            continue;
        }
        if profiles.is_none() {
            (profiles, connections) = (Some(store.all::<IntegrationProfileRow>()?), Some(store.all::<IntegrationConnectionRow>()?));
        }
        let connection = connections.iter().flatten().find(|c| c.integration_id == used.integration);
        let there = profiles.iter().flatten().find(|row| row.integration_id == used.integration && row.slug == used.slug && pair_node(connection, Some(row)).as_ref() == Some(&used.node));
        let unnoted = there.filter(|row| row.health_last_ok_at.is_some() && !all.iter().any(|used| used.by == row.id.as_str()));
        match unnoted.filter(|_| !hosted(&used.integration)) {
            Some(row) => found.anothers.push(Used::of(&at, row.id.as_str())),
            None => found.owed.push(at),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "nod_01ARZ3NDEKTSV4RRFFQ69G5F02";
    const B: &str = "nod_01ARZ3NDEKTSV4RRFFQ69G5F04";

    fn keys() -> Keys {
        let dir = std::env::temp_dir().join(format!("pill-used-places-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()
    }

    fn at(node: &str, slug: &str) -> ProfileOnNode {
        (node.parse().unwrap(), "github".into(), slug.into())
    }

    /// Kept across a restart, each place once for each that used it, and gone
    /// for all of them as it is wiped.
    #[test]
    fn a_place_is_known_until_it_is_wiped_whoever_starts_again_meanwhile() {
        let keys = keys();
        let used = UsedPlaces::default();
        used.note(&keys, 1, vec![Used::of(&at(A, "work"), "p1"), Used::of(&at(B, "work"), "p1"), Used::of(&at(A, "work"), "p2")]).unwrap();
        used.note(&keys, 2, vec![Used::of(&at(A, "work"), "p1")]).unwrap();
        let again = UsedPlaces::default();
        assert_eq!(again.all(&keys).unwrap().len(), 3);
        assert_eq!(again.others(&keys, &at(A, "work"), Some("p2")).unwrap(), [Used::of(&at(A, "work"), "p1")]);
        assert_eq!(again.others(&keys, &at(A, "home"), None).unwrap(), []);
        again.wiped(&keys, 3, &at(A, "work")).unwrap();
        assert_eq!(UsedPlaces::default().all(&keys).unwrap(), [Used::of(&at(B, "work"), "p1")]);
        again.wiped(&keys, 4, &at(B, "work")).unwrap();
        assert_eq!(keys.try_secret(LEDGER).unwrap(), None, "nothing is kept of an empty list");
    }

    /// Known to be owed a wipe, it is so across a restart, whoever notes it
    /// since, until it is wiped or found to be another's own.
    #[test]
    fn a_place_known_to_be_owed_a_wipe_is_so_until_it_is_wiped() {
        let keys = keys();
        let used = UsedPlaces::default();
        let (work, home) = (at(A, "work"), at(A, "home"));
        used.note(&keys, 1, vec![Used::of(&work, "p1"), Used::of(&home, "p1")]).unwrap();
        assert!(!keys.try_secret(LEDGER).unwrap().unwrap().0.contains("owed"), "said only where it is");
        used.owe(&keys, 2, &work).unwrap();
        used.note(&keys, 3, vec![Used::of(&work, "p1"), Used::of(&work, "p2")]).unwrap();
        let again = UsedPlaces::default();
        assert_eq!(again.owing(&keys).unwrap(), HashSet::from([work.clone()]));
        assert_eq!(again.all(&keys).unwrap().len(), 3);
        again.taken_over(&keys, 4, &Used::of(&work, "p2")).unwrap();
        assert_eq!(again.others(&keys, &work, Some("p2")).unwrap(), []);
        assert!(again.has(&keys, &Used::of(&work, "p2")).unwrap() && again.owing(&keys).unwrap().is_empty());
        again.owe(&keys, 5, &home).unwrap();
        again.wiped(&keys, 6, &home).unwrap();
        assert!(UsedPlaces::default().owing(&keys).unwrap().is_empty());
        again.owe(&keys, 7, &at(B, "work")).unwrap();
        assert_eq!(again.all(&keys).unwrap(), [Used::of(&work, "p2")], "nothing is noted by it");
    }

    /// One that does not read never keeps a place from being wiped, or noted.
    #[test]
    fn a_list_that_does_not_read_is_begun_again() {
        let keys = keys();
        keys.put_hub_secret(LEDGER, "{\"v\":2}", 1).unwrap();
        let used = UsedPlaces::default();
        assert_eq!(used.all(&keys).unwrap(), []);
        used.note(&keys, 2, vec![Used::of(&at(A, "work"), "p1")]).unwrap();
        assert_eq!(UsedPlaces::default().all(&keys).unwrap().len(), 1);
    }
}
