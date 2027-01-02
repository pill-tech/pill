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
//!   forge's, off the one it left as it moves: [`super::wipe_targets`], and as
//!   a Git account tied to it or removed moves it:
//!   [`super::spawn_git_account_wipes`]);
//! - what a machine away kept of a removed profile is still known to be there
//!   after the hub starts again ([`crate::files::Files::settle_used`]), and it
//!   is asked for it as it is back ([`super::wipes_node_back`]).
//!
//! A place is owed a wipe once its `by` is gone, has another slug or, a
//! forge's, is on another machine ([`owed`]); nothing is ever wiped for want of
//! an entry. Once this hub knows
//! that it is, the list says so too ([`UsedPlaces::owe`]), until its machine
//! says it is done.
//!
//! A place only looks went to ([`Noting::Look`]) is listed and wiped as any
//! other, and said to be one: no sign-in is known to be there, so nobody is told
//! where a Git account's cannot be wiped
//! ([`super::custom_plugins::leaving_with_git_account`]).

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
    /// Only looks went there. One kept from before that was told apart does not
    /// say so, and may hold a sign-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    only_looked: bool,
}

/// What is known of a place used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Standing {
    /// It is owed a wipe.
    owed: bool,
    /// Nothing that could leave a sign-in went there ([`Noting::Look`]).
    only_looked: bool,
}

/// Each place used, and what is known of it.
type Known = HashMap<Used, Standing>;

/// Why a place is noted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Noting {
    /// What goes there may leave a sign-in, whatever went there before.
    Use,
    /// What goes there only looks (a health check, or a trigger's poll of its
    /// program): it leaves no sign-in, and says nothing against one left before.
    /// `tested`: the profile was tested before this. With that, and no place of
    /// it listed, a hub from before this list may have signed it in there.
    Look { tested: bool },
    /// It is to be wiped: one listed stays as it is known, and any other may hold
    /// a sign-in.
    Wipe,
}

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
                Some(Ok(all)) => all.into_iter().map(|kept| (kept.used, Standing { owed: kept.owed, only_looked: kept.only_looked })).collect(),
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
                let mut sorted: Vec<Kept> = all.iter().map(|(used, standing)| Kept { used: used.clone(), owed: standing.owed, only_looked: standing.only_looked }).collect();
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
    pub fn note(&self, keys: &Keys, now: Millis, places: Vec<Used>, noting: Noting) -> Result<(), String> {
        let known = |all: &Known, used: &Used| all.get(used).is_some_and(|standing| noting != Noting::Use || !standing.only_looked);
        if self.with(keys, |all| places.iter().all(|used| known(all, used)))? {
            return Ok(());
        }
        self.change(keys, now, |all| {
            for used in places {
                let only_looked = match noting {
                    Noting::Look { tested } => !(tested && unlisted(all, &used.by)),
                    Noting::Use | Noting::Wipe => false,
                };
                let standing = all.entry(used).or_insert(Standing { owed: false, only_looked });
                if noting == Noting::Use {
                    standing.only_looked = false;
                }
            }
        })
    }

    /// What is at `at` is known to be owed a wipe, whoever has its slug by the
    /// time a hub starts again ([`settled`]).
    pub fn owe(&self, keys: &Keys, now: Millis, at: &ProfileOnNode) -> Result<(), String> {
        self.change(keys, now, |all| all.iter_mut().filter(|(used, _)| used.is_at(at)).for_each(|(_, standing)| standing.owed = true))
    }

    /// The places known to be owed one.
    pub fn owing(&self, keys: &Keys) -> Result<HashSet<ProfileOnNode>, String> {
        self.with(keys, |all| all.iter().filter(|(_, standing)| standing.owed).map(|(used, _)| used.place()).collect())
    }

    /// What is at the place of `by` is that one's own, whoever used it before.
    pub fn taken_over(&self, keys: &Keys, now: Millis, by: &Used) -> Result<(), String> {
        self.change(keys, now, |all| {
            all.retain(|used, _| !used.is_at(&by.place()));
            all.insert(by.clone(), Standing::default());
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

    /// Whether `used` may have left a sign-in at its place: not where only looks
    /// went, nor where nothing of it is listed.
    pub fn may_keep(&self, keys: &Keys, used: &Used) -> Result<bool, String> {
        self.with(keys, |all| all.get(used).is_some_and(|standing| !standing.only_looked))
    }

    /// Whether no place at all is listed of `by`.
    pub fn lists_none_of(&self, keys: &Keys, by: &str) -> Result<bool, String> {
        self.with(keys, |all| unlisted(all, by))
    }

    /// Who else than `by` used `at`.
    pub fn others(&self, keys: &Keys, at: &ProfileOnNode, by: Option<&str>) -> Result<Vec<Used>, String> {
        self.with(keys, |all| all.keys().filter(|used| used.is_at(at) && Some(used.by.as_str()) != by).cloned().collect())
    }
}

fn unlisted(all: &Known, by: &str) -> bool {
    !all.keys().any(|used| used.by == by)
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
    use serde_json::json;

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
        used.note(&keys, 1, vec![Used::of(&at(A, "work"), "p1"), Used::of(&at(B, "work"), "p1"), Used::of(&at(A, "work"), "p2")], Noting::Use).unwrap();
        used.note(&keys, 2, vec![Used::of(&at(A, "work"), "p1")], Noting::Use).unwrap();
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
        used.note(&keys, 1, vec![Used::of(&work, "p1"), Used::of(&home, "p1")], Noting::Use).unwrap();
        assert!(!keys.try_secret(LEDGER).unwrap().unwrap().0.contains("owed"), "said only where it is");
        used.owe(&keys, 2, &work).unwrap();
        used.note(&keys, 3, vec![Used::of(&work, "p1"), Used::of(&work, "p2")], Noting::Use).unwrap();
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

    /// Only looks went there until anything else does, across a restart too, and
    /// no look says otherwise after. One kept from before that was told apart may
    /// hold a sign-in.
    #[test]
    fn a_place_only_looked_at_keeps_no_sign_in_until_it_is_used() {
        const LOOK: Noting = Noting::Look { tested: false };
        let keys = keys();
        let used = UsedPlaces::default();
        let (work, home) = (Used::of(&at(A, "work"), "p1"), Used::of(&at(A, "home"), "p2"));
        assert!(!used.may_keep(&keys, &work).unwrap(), "not listed");
        used.note(&keys, 1, vec![work.clone()], LOOK).unwrap();
        used.note(&keys, 2, vec![work.clone()], Noting::Wipe).unwrap();
        used.owe(&keys, 3, &work.place()).unwrap();
        let again = UsedPlaces::default();
        assert!(again.has(&keys, &work).unwrap() && !again.may_keep(&keys, &work).unwrap());
        assert_eq!(again.owing(&keys).unwrap(), HashSet::from([work.place()]), "wiped as any other");
        again.note(&keys, 4, vec![work.clone()], Noting::Use).unwrap();
        again.note(&keys, 5, vec![work.clone()], LOOK).unwrap();
        let again = UsedPlaces::default();
        assert!(again.may_keep(&keys, &work).unwrap());
        assert_eq!(again.owing(&keys).unwrap(), HashSet::from([work.place()]), "owed one still");
        again.note(&keys, 6, vec![home.clone()], Noting::Wipe).unwrap();
        assert!(again.may_keep(&keys, &home).unwrap());

        let before = json!([{ "node": A, "integration": "github", "slug": "work", "by": "p1" }]);
        keys.put_hub_secret(LEDGER, &before.to_string(), 7).unwrap();
        let before = UsedPlaces::default();
        before.note(&keys, 8, vec![work.clone()], LOOK).unwrap();
        assert!(before.may_keep(&keys, &work).unwrap());
    }

    /// Tested, with no place of it listed, a profile may have been signed in by a
    /// hub from before the list: the first look at it does not hide that. Listed
    /// anywhere, it was this hub's from the start.
    #[test]
    fn a_look_at_a_profile_tested_before_the_list_was_says_nothing_against_its_sign_in() {
        let keys = keys();
        let used = UsedPlaces::default();
        let (old, new) = (Used::of(&at(A, "work"), "p1"), Used::of(&at(A, "home"), "p2"));
        used.note(&keys, 1, vec![old.clone()], Noting::Look { tested: true }).unwrap();
        used.note(&keys, 2, vec![new.clone()], Noting::Look { tested: false }).unwrap();
        let moved = Used::of(&at(B, "home"), "p2");
        used.note(&keys, 3, vec![new.clone(), moved.clone()], Noting::Look { tested: true }).unwrap();
        assert_eq!([&old, &new, &moved].map(|used_| used.may_keep(&keys, used_).unwrap()), [true, false, false]);
        assert!(used.lists_none_of(&keys, "p3").unwrap() && !used.lists_none_of(&keys, "p2").unwrap());
    }

    /// One that does not read never keeps a place from being wiped, or noted.
    #[test]
    fn a_list_that_does_not_read_is_begun_again() {
        let keys = keys();
        keys.put_hub_secret(LEDGER, "{\"v\":2}", 1).unwrap();
        let used = UsedPlaces::default();
        assert_eq!(used.all(&keys).unwrap(), []);
        used.note(&keys, 2, vec![Used::of(&at(A, "work"), "p1")], Noting::Use).unwrap();
        assert_eq!(UsedPlaces::default().all(&keys).unwrap().len(), 1);
    }
}
