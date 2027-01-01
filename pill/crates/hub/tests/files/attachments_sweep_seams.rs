//! The hub's attachments keep and sweep seams (TEAR-W9-FU2 Part D, wiki
//! `engineering/tear-testing`), driven through the real public API of
//! `pill_hub::attachments` with no edit to it: seeded, deterministic
//! schedules of keeps (`keep_bytes`/`keep_bytes_sparing`, `keep_ask_bytes`,
//! `keep_upload`, a channel's file as `remember` + `own`), sends (`sent`),
//! carries (`carry`), forgets (`forget`, `forget_unsent`) and quota sweeps
//! (`prune`), each checked after every step against a model of what must be
//! kept, and against the uploads folder itself:
//!
//! - `prune` lets go only of a sender's oldest made files (`.made`), never
//!   one in `keep`, never an ask's, an upload's or a channel's file, never
//!   another sender's (owner and threads of work vs each contact);
//! - `forget_unsent` forgets only the owner's unsent, uncarried uploads;
//! - bytes shared by content (the same `sha256` and name, one path) stay
//!   while any id keeps them, and go with their folders when the last does;
//! - nothing is left orphaned or corrupt: every id kept recalls its own
//!   bytes, every file under the content folders belongs to an id kept,
//!   every content list (`.refs/<sha>`) names exactly the ids that keep it;
//! - `prune_pieces` (and the pruning `keep_piece` and `stage_whole` do)
//!   lets go of stale partial uploads and never of one being written, and a
//!   piece told after its upload is finished is refused.
//!
//! Run with `cargo nextest run -p pill-hub --test files attachments_sweep_seams::`.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pill_files::ingest::{ingest, IngestOptions};
use pill_hub::attachments::{self as att, Piece, Sender, Stores, CONTACT_QUOTA, PIECES_STALE, STAGING};
use pill_proto::{AttachmentId, IdGen, Millis, ProjectId};

// ------------------------------------------------------------------ the kit

/// xorshift64*: the schedules are the seed's alone.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// A trial's own folder, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(label: &str, seed: u64) -> Dir {
        let base = std::env::temp_dir().join(format!("pill-att-sweep-{label}-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // Resolved, so the paths the hub keeps are the ones compared here.
        Dir(std::fs::canonicalize(&base).unwrap())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const START: Millis = 1_790_000_000_000;
const NAMES: [&str; 2] = ["a.txt", "b.txt"];
const CONTACTS: [&str; 2] = ["ctc_one", "ctc_two"];

fn content(k: usize) -> Vec<u8> {
    format!("attachment body {k}\n").into_bytes()
}

/// Senders by number: the owner, a thread of work, two contacts.
fn sender(k: usize) -> Sender {
    match k % 4 {
        0 => Sender::Owner,
        1 => Sender::Work(None),
        n => Sender::Contact(CONTACTS[n - 2].to_owned()),
    }
}

fn project(n: usize) -> ProjectId {
    format!("prj_01JD{n:022}").parse().expect("a project id")
}

/// The thread the model's made and ask files are kept for: each noted as
/// made there (`.made_in`), the note going with the file.
fn maker() -> pill_proto::ThreadId {
    pill_proto::ThreadId::parse("thr_01JD0000000000000000000009").unwrap()
}

/// The projects the model checks, by number.
const PROJECTS: usize = 3;

/// The number of a thread of work's project ([`project`]), if it has one.
fn project_of(who: &Sender) -> Option<usize> {
    who.work_project().map(|p| (0..PROJECTS).find(|n| project(*n) == *p).expect("a project the model checks"))
}

// ----------------------------------------------------------------- the model

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// `keep_bytes`: marked made, pruned under its sender's quota.
    Made,
    /// `keep_ask_bytes`: kept with its ask, never pruned, never unsent.
    Ask,
    /// `keep_upload`: the owner's, unsent until something sends it.
    Upload,
    /// A file a channel brought: remembered and owned, nothing more.
    Channel,
}

#[derive(Clone, Debug)]
struct Entry {
    id: AttachmentId,
    kind: Kind,
    owner: String,
    bytes: Vec<u8>,
    sha: String,
    path: String,
    sent: bool,
    carried: BTreeSet<usize>,
    /// The thread it is noted as made in, if any.
    made_in: Option<String>,
    alive: bool,
}

struct Model {
    root: PathBuf,
    stores: Stores,
    entries: Vec<Entry>,
    now: Millis,
    /// The time between two keeps, so ids sort as they were made.
    tick: Millis,
    /// What happened, for a failure's message.
    log: Vec<String>,
}

impl Model {
    fn new(data: &Path) -> Model {
        let mut stores = Stores::under(data);
        std::fs::create_dir_all(&stores.uploads).unwrap();
        let root = std::fs::canonicalize(&stores.uploads).unwrap();
        stores.uploads = root.clone();
        Model { root, stores, entries: Vec::new(), now: START, tick: 1, log: Vec::new() }
    }

    fn step(&mut self) {
        self.now += self.tick;
    }

    fn push(&mut self, meta: pill_proto::AttachmentMeta, kind: Kind, owner: &str, bytes: Vec<u8>) -> usize {
        assert_eq!(meta.size as usize, bytes.len(), "{}", self.trace());
        self.entries.push(Entry { id: meta.id, kind, owner: owner.to_owned(), bytes, sha: meta.sha256, path: meta.path, sent: false, carried: BTreeSet::new(), made_in: None, alive: true });
        self.entries.len() - 1
    }

    fn trace(&self) -> String {
        let tail = self.log.len().saturating_sub(12);
        format!("after: {:?}", &self.log[tail..])
    }

    fn alive(&self) -> impl Iterator<Item = (usize, &Entry)> + '_ {
        self.entries.iter().enumerate().filter(|(_, e)| e.alive)
    }

    fn ids_alive_of(&self, kind: Kind, owner: &str) -> Vec<AttachmentId> {
        self.alive().filter(|(_, e)| e.kind == kind && e.owner == owner).map(|(_, e)| e.id.clone()).collect()
    }

    // ---- the operations, each on the real code and on the model

    fn keep_made(&mut self, who: &Sender, k: usize, name: &str, spare: &[AttachmentId]) -> usize {
        self.step();
        let bytes = content(k);
        let meta = att::keep_bytes_in(&self.stores, &bytes, Some(name), who, Some(&maker()), self.now, 1 << 20, spare).unwrap_or_else(|e| panic!("keep_bytes: {e}; {}", self.trace()));
        let id = meta.id.clone();
        self.log.push(format!("made {who:?} {k} {name} spare {}", spare.len()));
        let i = self.push(meta, Kind::Made, att::owner_tag(who), bytes);
        // Made for a thread of work in a project: carried there as kept.
        self.entries[i].carried.extend(project_of(who));
        self.entries[i].made_in = Some(maker().to_string());
        let mut keep = spare.to_vec();
        keep.push(id);
        self.expect_prune(who, &keep);
        i
    }

    fn keep_ask(&mut self, who: &Sender, k: usize, name: &str) -> usize {
        self.step();
        let bytes = content(k);
        let meta = att::keep_ask_bytes(&self.stores, &bytes, Some(name), Some("text/plain"), who, Some(&maker()), self.now, 1 << 20).unwrap_or_else(|e| panic!("keep_ask_bytes: {e}; {}", self.trace()));
        self.log.push(format!("ask {who:?} {k} {name}"));
        let i = self.push(meta, Kind::Ask, att::owner_tag(who), bytes);
        self.entries[i].carried.extend(project_of(who));
        self.entries[i].made_in = Some(maker().to_string());
        i
    }

    fn keep_upload(&mut self, k: usize, name: &str) -> usize {
        self.step();
        let bytes = content(k);
        let meta = att::keep_upload(&self.stores, &bytes, Some(name), None, self.now).unwrap_or_else(|e| panic!("keep_upload: {e}; {}", self.trace()));
        self.log.push(format!("upload {k} {name}"));
        self.push(meta, Kind::Upload, att::OWNER, bytes)
    }

    /// A file a channel brought, kept as the hub keeps one: stored by
    /// content, remembered by id, owned by whoever sent it.
    fn keep_channel(&mut self, owner: &str, k: usize, name: &str) -> usize {
        self.step();
        let bytes = content(k);
        let id: AttachmentId = IdGen::new().id(self.now);
        let options = IngestOptions { uploads: &self.root, max_bytes: 1 << 20, declared_mime: None, name: Some(name), id, runs_at: None, allow_oversized_images: false };
        let meta = ingest(&mut &bytes[..], &options).unwrap_or_else(|e| panic!("ingest: {e}; {}", self.trace()));
        att::remember(&self.root, &meta).unwrap_or_else(|e| panic!("remember: {e}; {}", self.trace()));
        att::own(&self.root, &meta.id, owner);
        self.log.push(format!("channel {owner} {k} {name}"));
        self.push(meta, Kind::Channel, owner, bytes)
    }

    fn send(&mut self, i: usize) {
        att::sent(&self.root, &self.entries[i].id);
        self.log.push(format!("sent #{i}"));
        self.entries[i].sent = true;
    }

    fn carry(&mut self, i: usize, p: usize) {
        assert!(self.entries[i].alive, "carry only what is kept");
        att::carry(&self.root, &self.entries[i].id, &project(p));
        self.log.push(format!("carry #{i} p{p}"));
        self.entries[i].carried.insert(p);
    }

    fn forget(&mut self, i: usize) {
        att::forget(&self.root, &self.entries[i].id);
        self.log.push(format!("forget #{i}"));
        self.entries[i].alive = false;
    }

    fn forget_unsent(&mut self, i: usize) {
        let e = &self.entries[i];
        let want = e.alive && e.kind == Kind::Upload && !e.sent && e.carried.is_empty() && e.owner == att::OWNER;
        let got = att::forget_unsent(&self.root, &e.id);
        self.log.push(format!("forget_unsent #{i} ({:?}, sent {}, carried {}) -> {got}", e.kind, e.sent, e.carried.len()));
        assert_eq!(got, want, "forget_unsent of #{i} {:?}; {}", e.kind, self.trace());
        if got {
            self.entries[i].alive = false;
        }
    }

    fn prune(&mut self, who: &Sender, keep: &[AttachmentId]) {
        att::prune(&self.root, who, keep);
        self.log.push(format!("prune {who:?} keep {}", keep.len()));
        self.expect_prune(who, keep);
    }

    /// What `prune` must let go of: the sender's made files, oldest first
    /// (by id, which is by the time it was kept), past its quota, never one
    /// in `keep`.
    fn expect_prune(&mut self, who: &Sender, keep: &[AttachmentId]) {
        let quota = att::quota_of(who);
        let tag = att::owner_tag(who).to_owned();
        let mut made: Vec<usize> = self.alive().filter(|(_, e)| e.kind == Kind::Made && e.owner == tag).map(|(i, _)| i).collect();
        // Made in this order, so oldest first by the time each was kept.
        let by_time = made.clone();
        made.sort_by(|a, b| self.entries[*a].id.as_str().cmp(self.entries[*b].id.as_str()));
        assert_eq!(made, by_time, "ids sort as they were kept; {}", self.trace());
        let mut files = made.len();
        let mut bytes: u64 = made.iter().map(|i| self.entries[*i].bytes.len() as u64).sum();
        for i in made {
            if files <= quota.files && bytes <= quota.bytes {
                break;
            }
            if keep.contains(&self.entries[i].id) {
                continue;
            }
            self.entries[i].alive = false;
            self.log.push(format!("  pruned #{i}"));
            files -= 1;
            bytes = bytes.saturating_sub(self.entries[i].bytes.len() as u64);
        }
    }

    /// What a `prune` beside other threads' let go of, read from the folder
    /// rather than foretold: `prune` passes over a file whose lock is held
    /// just then, and a lock is shared by many ids, so another sender's file
    /// being let go of may send the next oldest in its place. However it
    /// fell, exactly as many go as are past the quota, never one in `keep`.
    fn take_prune(&mut self, who: &Sender, keep: &[AttachmentId]) {
        let quota = att::quota_of(who);
        let tag = att::owner_tag(who);
        let made: Vec<usize> = self.alive().filter(|(_, e)| e.kind == Kind::Made && e.owner == tag).map(|(i, _)| i).collect();
        let bytes: u64 = made.iter().map(|i| self.entries[*i].bytes.len() as u64).sum();
        assert!(bytes <= quota.bytes, "only the count of files is past its quota here; {}", self.trace());
        let gone: Vec<usize> = made.iter().copied().filter(|i| att::recall(&self.root, &self.entries[*i].id).is_none()).collect();
        assert_eq!(gone.len(), made.len().saturating_sub(quota.files), "{tag}: as many go as are past the quota, not {gone:?}; {}", self.trace());
        for i in gone {
            assert!(!keep.contains(&self.entries[i].id), "#{i} was to be kept; {}", self.trace());
            self.entries[i].alive = false;
            self.log.push(format!("  pruned #{i}"));
        }
    }

    // ---- what must hold after every step

    fn verify(&self, single: bool) {
        let root = &self.root;
        let ctx = self.trace();
        for (i, e) in self.entries.iter().enumerate() {
            if e.alive {
                let meta = att::recall(root, &e.id).unwrap_or_else(|| panic!("#{i} {:?} kept but not recalled; {ctx}", e.kind));
                assert_eq!((meta.sha256.as_str(), meta.path.as_str()), (e.sha.as_str(), e.path.as_str()), "#{i}; {ctx}");
                assert_eq!(std::fs::read(&meta.path).unwrap_or_default(), e.bytes, "#{i}'s bytes; {ctx}");
                assert_eq!(att::owner_of(root, &e.id).as_deref(), Some(e.owner.as_str()), "#{i}'s owner; {ctx}");
                assert!(att::may_send(root, &e.id, &Sender::Owner), "#{i}: the owner sends anything kept; {ctx}");
                assert_eq!(att::may_send(root, &e.id, &Sender::Work(None)), e.owner == att::OWNER, "#{i}: work sends the owner's alone; {ctx}");
                for c in CONTACTS {
                    assert_eq!(att::may_send(root, &e.id, &Sender::Contact(c.to_owned())), e.owner == c, "#{i}: {c} sends its own alone; {ctx}");
                }
                assert_eq!(att::unsent_upload(root, &e.id), e.kind == Kind::Upload && !e.sent, "#{i}'s unsent mark; {ctx}");
                assert_eq!(att::made_in(root, &e.id), e.made_in, "#{i}'s origin note; {ctx}");
                for p in 0..PROJECTS {
                    assert_eq!(att::carried_into(root, &e.id, &project(p)), e.carried.contains(&p), "#{i} carried into p{p}; {ctx}");
                    let may = e.owner == att::OWNER && e.carried.contains(&p);
                    assert_eq!(att::may_send(root, &e.id, &Sender::Work(Some(project(p)))), may, "#{i}: work in p{p} sends the owner's carried there alone; {ctx}");
                }
            } else {
                assert!(att::recall(root, &e.id).is_none(), "#{i} forgotten but recalled; {ctx}");
                for end in ["json", "owner", "made", "upload", "carried", "made_in"] {
                    assert!(!root.join(".index").join(format!("{}.{end}", e.id)).exists(), "#{i} forgotten but its .{end} stays; {ctx}");
                }
                let in_projects = (0..PROJECTS).map(|p| Sender::Work(Some(project(p))));
                for who in [Sender::Work(None), Sender::Contact(CONTACTS[0].into()), Sender::Contact(CONTACTS[1].into())].into_iter().chain(in_projects) {
                    assert!(!att::may_send(root, &e.id, &who), "#{i} forgotten but sendable by {who:?}; {ctx}");
                }
                let shared = self.alive().any(|(_, o)| o.path == e.path);
                assert_eq!(Path::new(&e.path).exists(), shared, "#{i}'s bytes after it was forgotten (kept by another: {shared}); {ctx}");
            }
        }
        // Every content's list names exactly the ids that keep it.
        let shas: BTreeSet<&str> = self.entries.iter().map(|e| e.sha.as_str()).collect();
        for sha in shas {
            let listed: BTreeSet<String> = att::ids_of_content(root, sha).iter().map(|id| id.as_str().to_owned()).collect();
            let kept: BTreeSet<String> = self.alive().filter(|(_, e)| e.sha == sha).map(|(_, e)| e.id.as_str().to_owned()).collect();
            assert_eq!(listed, kept, "the ids listed under {sha}; {ctx}");
        }
        self.walk(single, &ctx);
    }

    /// The uploads folder itself: nothing orphaned, nothing left empty.
    fn walk(&self, single: bool, ctx: &str) {
        let alive_ids: BTreeSet<String> = self.alive().map(|(_, e)| e.id.as_str().to_owned()).collect();
        let alive_paths: BTreeSet<PathBuf> = self.alive().map(|(_, e)| PathBuf::from(&e.path)).collect();
        for top in std::fs::read_dir(&self.root).unwrap().flatten() {
            let name = top.file_name().to_string_lossy().into_owned();
            match name.as_str() {
                ".index" => {
                    for entry in std::fs::read_dir(top.path()).unwrap().flatten() {
                        let n = entry.file_name().to_string_lossy().into_owned();
                        if n.starts_with('.') {
                            // A write half done: never left once the keeps return.
                            assert!(!single, ".index holds a temporary {n}; {ctx}");
                            continue;
                        }
                        let id = n.split('.').next().unwrap_or_default();
                        assert!(alive_ids.contains(id), ".index/{n} names an id no longer kept; {ctx}");
                    }
                }
                ".refs" => {
                    for dir in std::fs::read_dir(top.path()).unwrap().flatten() {
                        let sha = dir.file_name().to_string_lossy().into_owned();
                        let listed: Vec<(String, String)> = std::fs::read_dir(dir.path())
                            .unwrap()
                            .flatten()
                            .map(|f| (f.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(f.path()).unwrap_or_default()))
                            .filter(|(n, _)| !n.starts_with('.'))
                            .collect();
                        assert!(!listed.is_empty(), ".refs/{sha} is left empty; {ctx}");
                        for (id, path) in listed {
                            let e = self.alive().find(|(_, e)| e.id.as_str() == id).map(|(_, e)| e).unwrap_or_else(|| panic!(".refs/{sha}/{id} names an id no longer kept; {ctx}"));
                            assert_eq!((e.sha.as_str(), e.path.as_str()), (sha.as_str(), path.as_str()), ".refs/{sha}/{id}; {ctx}");
                        }
                    }
                }
                // No previews are made of text.
                ".drefs" => assert!(std::fs::read_dir(top.path()).unwrap().flatten().next().is_none(), ".drefs holds a listing; {ctx}"),
                ".incoming" => {
                    if single {
                        assert!(files_under(&top.path()).is_empty(), ".incoming holds files left over; {ctx}");
                    }
                }
                STAGING => {}
                two if two.len() == 2 && two.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    // The two-letter folder may stay; a content's own folder
                    // goes with its last file.
                    for dir in std::fs::read_dir(top.path()).unwrap().flatten() {
                        let files: Vec<PathBuf> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|f| f.path()).collect();
                        assert!(!files.is_empty(), "{} is left empty; {ctx}", dir.path().display());
                        for file in files {
                            assert!(alive_paths.contains(&file), "{} is kept by no id (orphaned bytes); {ctx}", file.display());
                        }
                    }
                }
                other => panic!("the uploads folder holds {other} it should not; {ctx}"),
            }
        }
    }
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => out.extend(files_under(&path)),
            Ok(_) => out.push(path),
            Err(_) => {}
        }
    }
    out
}

/// One step of a schedule, picked by weight from what may be done now.
fn random_step(m: &mut Model, rng: &mut Rng, heavy: Option<usize>) {
    let n = m.entries.len();
    let alive: Vec<usize> = m.alive().map(|(i, _)| i).collect();
    let k = rng.below(5);
    let name = NAMES[rng.below(NAMES.len())];
    let roll = rng.below(100);
    match (roll, heavy) {
        // Quota trials: most steps make files for the heavy sender.
        (0..=54, Some(h)) => {
            let who = sender(h);
            let made = m.ids_alive_of(Kind::Made, att::owner_tag(&who));
            let spare: Vec<AttachmentId> = if rng.chance(30) { made.iter().filter(|_| rng.chance(15)).cloned().collect() } else { Vec::new() };
            m.keep_made(&who, k, name, &spare);
        }
        (0..=17, None) | (55..=62, Some(_)) => {
            let who = sender(rng.below(4));
            let made = m.ids_alive_of(Kind::Made, att::owner_tag(&who));
            let spare: Vec<AttachmentId> = made.iter().filter(|_| rng.chance(20)).cloned().collect();
            m.keep_made(&who, k, name, &spare);
        }
        (18..=27, None) | (63..=67, Some(_)) => {
            m.keep_ask(&sender(rng.below(4)), k, name);
        }
        (28..=41, None) | (68..=73, Some(_)) => {
            m.keep_upload(k, name);
        }
        (42..=49, None) | (74..=78, Some(_)) => {
            let owner = [att::OWNER, CONTACTS[0], CONTACTS[1]][rng.below(3)];
            m.keep_channel(owner, k, name);
        }
        (50..=57, None) | (79..=81, Some(_)) if n > 0 => {
            m.send(rng.below(n));
        }
        (58..=64, None) | (82..=84, Some(_)) if !alive.is_empty() => {
            m.carry(alive[rng.below(alive.len())], rng.below(PROJECTS));
        }
        (65..=77, None) | (85..=89, Some(_)) if n > 0 => {
            m.forget_unsent(rng.below(n));
        }
        (78..=85, None) | (90..=93, Some(_)) if n > 0 => {
            m.forget(rng.below(n));
        }
        _ => {
            // A sweep for anyone, sparing some of its files (and others').
            let who = sender(heavy.unwrap_or_else(|| rng.below(4)));
            let keep: Vec<AttachmentId> = m.entries.iter().filter(|_| rng.chance(10)).map(|e| e.id.clone()).collect();
            m.prune(&who, &keep);
        }
    }
}

// ------------------------------------------------------------------- tests

/// 200 seeded schedules with no quota pressure: keeps of every kind, sends,
/// carries, forgets and sweeps, with contents and names shared between ids.
#[test]
fn keep_send_carry_forget_and_sweep_hold_the_model() {
    let mut steps = 0;
    for seed in 1..=200u64 {
        let dir = Dir::new("life", seed);
        let mut m = Model::new(&dir.0);
        let mut rng = Rng::new(seed);
        let ops = 30 + rng.below(31);
        for _ in 0..ops {
            random_step(&mut m, &mut rng, None);
            m.verify(true);
            steps += 1;
        }
        // Forgetting everything leaves the content folders and lists empty.
        for i in 0..m.entries.len() {
            m.forget(i);
        }
        m.verify(true);
        assert!(!dir.0.join("uploads").join(".refs").read_dir().is_ok_and(|mut d| d.next().is_some()), "seed {seed}: .refs keeps lists of nothing");
    }
    assert!(steps >= 200 * 30);
}

/// 40 seeded schedules that push one sender past its quota of files
/// (a contact's 64, or, rarely and smaller, the owner's own made files
/// beside them): only its oldest made files go, never one spared, never an
/// ask's, an upload's, a channel's or another sender's.
#[test]
fn quota_sweeps_let_go_of_the_oldest_made_alone() {
    let mut pruned_any = 0;
    for seed in 1..=40u64 {
        let dir = Dir::new("quota", seed);
        let mut m = Model::new(&dir.0);
        let mut rng = Rng::new(1000 + seed);
        // One contact or the other bears the load.
        let heavy = 2 + rng.below(2);
        let who = sender(heavy);
        let tag = att::owner_tag(&who).to_owned();
        let target = CONTACT_QUOTA.files + 1 + rng.below(24);
        let mut made = 0;
        let mut guard = 0;
        while made < target && guard < 4 * target {
            guard += 1;
            let before = m.entries.iter().filter(|e| e.kind == Kind::Made && e.owner == tag).count();
            random_step(&mut m, &mut rng, Some(heavy));
            made += m.entries.iter().filter(|e| e.kind == Kind::Made && e.owner == tag).count() - before;
            // Checked whole every few steps: the walk reads every file.
            if guard % 8 == 0 {
                m.verify(true);
            }
            let alive_made = m.ids_alive_of(Kind::Made, &tag).len();
            assert!(alive_made <= CONTACT_QUOTA.files, "seed {seed}: {alive_made} made files kept past the quota; {}", m.trace());
        }
        m.verify(true);
        // The model lets a sweep take made files alone, so every step's
        // `verify` holding means the real sweep took nothing else.
        if m.log.iter().any(|l| l.starts_with("  pruned")) {
            pruned_any += 1;
        }
    }
    assert!(pruned_any >= 30, "only {pruned_any} of 40 quota trials swept anything");
}

/// A contact's bytes quota: three 20 MiB files are 60, past its 50, so the
/// oldest goes, unless it is spared, when the next oldest goes instead.
#[test]
fn bytes_quota_lets_the_oldest_go_never_one_spared() {
    for spare_oldest in [false, true] {
        let dir = Dir::new("bytes", u64::from(spare_oldest));
        let mut m = Model::new(&dir.0);
        let who = Sender::Contact(CONTACTS[0].into());
        let big = |n: u8| vec![b'a' + n; 20 << 20];
        let mut ids: Vec<AttachmentId> = Vec::new();
        for n in 0..3u8 {
            m.now += 1000;
            let spare: Vec<AttachmentId> = if spare_oldest && n == 2 { vec![ids[0].clone()] } else { Vec::new() };
            let meta = att::keep_bytes_sparing(&m.stores, &big(n), Some("big.bin"), &who, m.now, 64 << 20, &spare).unwrap();
            ids.push(meta.id.clone());
            let i = m.push(meta, Kind::Made, CONTACTS[0], big(n));
            let mut keep = spare.clone();
            keep.push(m.entries[i].id.clone());
            m.expect_prune(&who, &keep);
        }
        m.verify(true);
        let alive: Vec<bool> = m.entries.iter().map(|e| e.alive).collect();
        assert_eq!(alive, if spare_oldest { vec![true, false, true] } else { vec![false, true, true] });
    }
}

/// Refused keeps change nothing.
#[test]
fn refused_keeps_leave_nothing_behind() {
    let dir = Dir::new("refused", 0);
    let m = Model::new(&dir.0);
    assert!(att::keep_bytes(&m.stores, b"", Some("a.txt"), &Sender::Owner, START, 1 << 20).is_err());
    assert!(att::keep_bytes(&m.stores, b"too long", Some("a.txt"), &Sender::Work(None), START, 3).is_err());
    assert!(att::keep_ask_bytes(&m.stores, b"", Some("a.txt"), None, &Sender::Owner, None, START, 1 << 20).is_err());
    assert!(att::keep_ask_bytes(&m.stores, b"too long", Some("a.txt"), None, &Sender::Owner, None, START, 3).is_err());
    assert!(att::keep_upload(&m.stores, b"", Some("a.txt"), None, START).is_err());
    m.verify(true);
}

/// A thread of work in a project (`Sender::Work(Some(project))`): `may_send`
/// lets it send the owner's files carried into that project alone, those
/// made or asked for there (carried as they are kept) and those a message
/// carried there; never one carried only elsewhere or nowhere, never a
/// contact's even carried there, never one forgotten. Outside projects
/// (`Sender::Work(None)`) it sends the owner's, carried or not.
#[test]
fn work_in_a_project_sends_only_the_owners_carried_there() {
    let dir = Dir::new("work-in-project", 0);
    let mut m = Model::new(&dir.0);
    let root = m.root.clone();
    let in_p = |p: usize| Sender::Work(Some(project(p)));
    let may = |m: &Model, i: usize, who: &Sender| att::may_send(&root, &m.entries[i].id, who);

    // Made and asked for in p0 and p1: carried there as kept, theirs alone.
    let made = m.keep_made(&in_p(0), 0, "a.txt", &[]);
    let asked = m.keep_ask(&in_p(1), 1, "b.txt");
    m.verify(true);
    assert!(att::carried_into(&root, &m.entries[made].id, &project(0)), "made in p0: carried there as kept");
    assert!(may(&m, made, &in_p(0)) && !may(&m, made, &in_p(1)) && !may(&m, made, &in_p(2)));
    assert!(may(&m, asked, &in_p(1)) && !may(&m, asked, &in_p(0)) && !may(&m, asked, &in_p(2)));
    assert!(may(&m, made, &Sender::Work(None)) && may(&m, made, &Sender::Owner), "outside projects: the owner's, as ever");

    // The owner's own and an upload, in no project: no project's thread
    // sends them, until a message carries one there.
    let owners = m.keep_made(&Sender::Owner, 2, "a.txt", &[]);
    let upload = m.keep_upload(3, "b.txt");
    m.verify(true);
    for p in 0..PROJECTS {
        assert!(!may(&m, owners, &in_p(p)) && !may(&m, upload, &in_p(p)), "p{p}: never carried there");
    }
    m.carry(owners, 2);
    m.verify(true);
    assert!(may(&m, owners, &in_p(2)) && !may(&m, owners, &in_p(0)) && !may(&m, owners, &in_p(1)));

    // A contact's file, carried into p0 (and made by that contact): never
    // a thread of work's to send, in p0 or anywhere.
    let theirs = m.keep_made(&sender(2), 4, "a.txt", &[]);
    m.carry(theirs, 0);
    let brought = m.keep_channel(CONTACTS[1], 0, "b.txt");
    m.carry(brought, 0);
    m.verify(true);
    for p in 0..PROJECTS {
        assert!(!may(&m, theirs, &in_p(p)) && !may(&m, brought, &in_p(p)), "p{p}: a contact's is never work's");
    }

    // Forgotten: its carries go with it, so no project's thread sends it.
    m.forget(made);
    m.verify(true);
    assert!(!att::carried_into(&root, &m.entries[made].id, &project(0)));
    assert!(!may(&m, made, &in_p(0)));

    // A sweep for a thread of work in a project is the owner's quota, and
    // lets none of these go.
    m.prune(&in_p(1), &[]);
    m.verify(true);
    assert!(m.entries[asked].alive && m.entries[owners].alive);
}

/// Shared content: two ids of the same bytes and name keep one file; the
/// first forgotten (or swept) leaves it, the last takes it and its folders.
#[test]
fn shared_bytes_stay_until_the_last_id_goes() {
    for (a_kind, b_kind) in [(Kind::Made, Kind::Upload), (Kind::Upload, Kind::Ask), (Kind::Channel, Kind::Made), (Kind::Ask, Kind::Ask)] {
        let dir = Dir::new("shared", 0);
        let mut m = Model::new(&dir.0);
        let keep = |m: &mut Model, kind: Kind| match kind {
            Kind::Made => m.keep_made(&Sender::Owner, 3, "a.txt", &[]),
            Kind::Ask => m.keep_ask(&Sender::Owner, 3, "a.txt"),
            Kind::Upload => m.keep_upload(3, "a.txt"),
            Kind::Channel => m.keep_channel(att::OWNER, 3, "a.txt"),
        };
        let a = keep(&mut m, a_kind);
        let b = keep(&mut m, b_kind);
        // Same bytes, another name: the same content folder, another file.
        let c = m.keep_upload(3, "b.txt");
        assert_eq!(m.entries[a].path, m.entries[b].path);
        assert_ne!(m.entries[a].path, m.entries[c].path);
        assert_eq!(m.entries[a].sha, m.entries[c].sha);
        m.verify(true);
        m.forget(a);
        m.verify(true);
        assert!(Path::new(&m.entries[b].path).is_file());
        m.forget(b);
        m.verify(true);
        assert!(!Path::new(&m.entries[b].path).exists());
        // The content folder stays for the other name.
        assert!(Path::new(&m.entries[c].path).is_file());
        m.forget(c);
        m.verify(true);
        let folder = Path::new(&m.entries[c].path).parent().unwrap().to_path_buf();
        assert!(!folder.exists(), "{} stays empty", folder.display());
        assert!(att::ids_of_content(&m.root, &m.entries[c].sha).is_empty());
    }
}

// ------------------------------------------------------------ partial uploads

struct Upload {
    /// The bytes its `.part` holds, and where each piece ended.
    held: Option<Vec<u8>>,
    ends: Vec<usize>,
}

fn part(stores: &Stores, u: usize) -> PathBuf {
    stores.uploads.join(STAGING).join(format!("up{u}.part"))
}

/// Ages a `.part` past [`PIECES_STALE`].
fn age(path: &Path) {
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - PIECES_STALE - Duration::from_secs(600)).unwrap();
}

fn stale(path: &Path) -> bool {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok()).and_then(|at| at.elapsed().ok()).is_some_and(|age| age >= PIECES_STALE)
}

/// What every prune of the pieces must do: let go of the stale `.part`s of
/// uploads not being written (`except`), keep the rest.
fn expect_pieces_pruned(stores: &Stores, ups: &mut [Upload], except: Option<usize>) {
    for (u, up) in ups.iter_mut().enumerate() {
        if Some(u) != except && up.held.is_some() && stale(&part(stores, u)) {
            up.held = None;
            up.ends.clear();
        }
    }
}

fn verify_pieces(stores: &Stores, ups: &[Upload], ctx: &str) {
    for (u, up) in ups.iter().enumerate() {
        let path = part(stores, u);
        match &up.held {
            Some(bytes) => assert_eq!(std::fs::read(&path).ok().as_ref(), Some(bytes), "up{u}'s pieces; {ctx}"),
            None => assert!(!path.exists(), "up{u}'s pieces should be gone; {ctx}"),
        }
    }
    // Not a `.part`: never the sweep's.
    assert!(stores.uploads.join(STAGING).join("keep.me").is_file(), "a file that is no upload's pieces was swept; {ctx}");
}

/// 200 seeded schedules of uploads in pieces: pieces, pieces told again,
/// pieces at the wrong offset, uploads aged past stale, sweeps (directly and
/// the ones each piece does), whole files staged while a sweep runs, and
/// pieces told after their upload finished.
#[test]
fn stale_pieces_go_and_live_ones_stay() {
    const UPLOADS: usize = 4;
    let mut kept_files = 0;
    let mut swept = 0;
    for seed in 1..=200u64 {
        let dir = Dir::new("pieces", seed);
        let m = Model::new(&dir.0);
        let stores = &m.stores;
        let staging = stores.uploads.join(STAGING);
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join("keep.me"), b"not an upload").unwrap();
        age(&staging.join("keep.me"));
        let mut rng = Rng::new(5000 + seed);
        let mut ups: Vec<Upload> = (0..UPLOADS).map(|_| Upload { held: None, ends: Vec::new() }).collect();
        let mut log: Vec<String> = Vec::new();
        let mut now = START;
        for _ in 0..(20 + rng.below(21)) {
            now += 1;
            let u = rng.below(UPLOADS);
            let id = format!("up{u}");
            let chunk = content(rng.below(5));
            let ctx = format!("seed {seed}: {:?}", &log[log.len().saturating_sub(10)..]);
            match rng.below(10) {
                // A next piece (the first starts the file), sometimes the last.
                0..=2 => {
                    let offset = ups[u].held.as_ref().map_or(0, Vec::len);
                    let done = offset > 0 && rng.chance(25);
                    log.push(format!("piece {id} @{offset} done {done}"));
                    // Never the piece's own upload, stale or not: it is being written.
                    expect_pieces_pruned(stores, &mut ups, Some(u));
                    let got = att::keep_piece(stores, &id, offset as u64, &chunk, done, Some("a.txt"), None, now);
                    let mut whole = ups[u].held.take().unwrap_or_default();
                    whole.extend_from_slice(&chunk);
                    if done {
                        let Ok(Piece::Kept(meta)) = got else { panic!("the last piece: {got:?}; {ctx}") };
                        assert_eq!(std::fs::read(&meta.path).unwrap(), whole, "{ctx}");
                        assert!(att::unsent_upload(&stores.uploads, &meta.id));
                        kept_files += 1;
                        ups[u].ends.clear();
                    } else {
                        assert_eq!(got, Ok(Piece::Held { received: whole.len() as u64 }), "{ctx}");
                        ups[u].ends.push(whole.len());
                        ups[u].held = Some(whole);
                    }
                }
                // A piece told again: taken as it was.
                3 => {
                    let Some(held) = ups[u].held.clone() else { continue };
                    let n = rng.below(ups[u].ends.len());
                    let start = if n == 0 { 0 } else { ups[u].ends[n - 1] };
                    let end = ups[u].ends[n];
                    if start == 0 {
                        // Offset 0 starts the file again: not a resend here.
                        continue;
                    }
                    log.push(format!("again {id} @{start}..{end}"));
                    expect_pieces_pruned(stores, &mut ups, Some(u));
                    let got = att::keep_piece(stores, &id, start as u64, &held[start..end], false, Some("a.txt"), None, now);
                    assert_eq!(got, Ok(Piece::Held { received: held.len() as u64 }), "{ctx}");
                }
                // A piece past where the bytes held end: refused.
                4 => {
                    let offset = ups[u].held.as_ref().map_or(0, Vec::len) + 3;
                    log.push(format!("wrong {id} @{offset}"));
                    expect_pieces_pruned(stores, &mut ups, Some(u));
                    assert!(att::keep_piece(stores, &id, offset as u64, &chunk, false, Some("a.txt"), None, now).is_err(), "{ctx}");
                }
                // Left alone past stale.
                5 | 6 => {
                    if ups[u].held.is_some() {
                        log.push(format!("age {id}"));
                        age(&part(stores, u));
                    }
                }
                // The sweep the hub does as it starts.
                7 => {
                    log.push("prune".into());
                    let before = ups.iter().filter(|up| up.held.is_some()).count();
                    expect_pieces_pruned(stores, &mut ups, None);
                    swept += before - ups.iter().filter(|up| up.held.is_some()).count();
                    att::prune_pieces_of(stores);
                }
                // A whole file staged by plain HTTP while a sweep runs: never
                // swept while written, kept once told done, and no piece
                // after that is taken.
                _ => {
                    log.push(format!("whole {id}"));
                    expect_pieces_pruned(stores, &mut ups, Some(u));
                    let mut staged = att::stage_whole(stores, &id).unwrap_or_else(|e| panic!("stage_whole: {e}; {ctx}"));
                    let body: Vec<u8> = (0..1 + rng.below(4)).flat_map(content).collect();
                    staged.file.write_all(&body).unwrap();
                    staged.file.flush().unwrap();
                    age(&staged.path);
                    att::prune_pieces(&staging, PIECES_STALE);
                    expect_pieces_pruned(stores, &mut ups, Some(u));
                    assert!(staged.path.is_file(), "a file being written was swept; {ctx}");
                    assert!(att::keep_piece(stores, &id, 0, &chunk, false, None, None, now).is_err(), "a piece interleaved with a whole file; {ctx}");
                    drop(staged);
                    expect_pieces_pruned(stores, &mut ups, Some(u));
                    let got = att::keep_piece(stores, &id, body.len() as u64, &[], true, Some("whole.txt"), None, now);
                    let Ok(Piece::Kept(meta)) = got else { panic!("the whole file: {got:?}; {ctx}") };
                    assert_eq!(std::fs::read(&meta.path).unwrap(), body, "{ctx}");
                    kept_files += 1;
                    // Told after it was finished: no upload is under way.
                    expect_pieces_pruned(stores, &mut ups, Some(u));
                    assert!(att::keep_piece(stores, &id, body.len() as u64, &chunk, false, None, None, now).is_err(), "a late piece was taken; {ctx}");
                    assert!(!part(stores, u).exists(), "{ctx}");
                    ups[u].held = None;
                    ups[u].ends.clear();
                }
            }
            verify_pieces(stores, &ups, &format!("seed {seed}: {:?}", &log[log.len().saturating_sub(10)..]));
        }
    }
    assert!(kept_files >= 200, "only {kept_files} uploads finished");
    assert!(swept >= 50, "only {swept} stale uploads swept");
}

// --------------------------------------------------------------- concurrency

/// Threads keep, sweep and forget at once, each for its own contact (so
/// each thread's model is its own), with the pieces sweep running beside
/// them: once joined, the folder holds exactly what the models say. Which
/// file a prune lets go of is the folder's to say while they run
/// ([`Model::take_prune`]); once they are done it is the oldest again, one
/// passed over before among them.
#[test]
fn concurrent_keeps_sweeps_and_forgets_leave_no_orphans() {
    const THREADS: usize = 6;
    for seed in 1..=8u64 {
        let dir = Dir::new("threads", seed);
        let base = Model::new(&dir.0);
        let root = base.root.clone();
        let data = dir.0.clone();
        let handles: Vec<_> = (0..THREADS)
            .map(|t| {
                let data = data.clone();
                std::thread::spawn(move || {
                    let mut m = Model::new(&data);
                    m.tick = THREADS as Millis;
                    m.now = START + t as Millis;
                    let who = Sender::Contact(format!("ctc_t{t}"));
                    let mut rng = Rng::new(seed * 100 + t as u64);
                    for k in 0..(CONTACT_QUOTA.files + 16) {
                        // Contents of this thread's alone.
                        let bytes = format!("thread {t} body {k}\n").into_bytes();
                        m.step();
                        let meta = att::keep_bytes(&m.stores, &bytes, Some("a.txt"), &who, m.now, 1 << 20).unwrap();
                        let id = meta.id.clone();
                        m.push(meta, Kind::Made, att::owner_tag(&who), bytes);
                        m.take_prune(&who, &[id]);
                        if rng.chance(15) {
                            let alive: Vec<usize> = m.alive().map(|(i, _)| i).collect();
                            m.forget(alive[rng.below(alive.len())]);
                        }
                        if rng.chance(10) {
                            att::prune_pieces_of(&m.stores);
                        }
                    }
                    m.entries
                })
            })
            .collect();
        let mut all = Model::new(&data);
        for h in handles {
            all.entries.extend(h.join().unwrap());
        }
        assert_eq!(all.root, root);
        all.verify(true);
        for t in 0..THREADS {
            let tag = format!("ctc_t{t}");
            assert!(all.ids_alive_of(Kind::Made, &tag).len() <= CONTACT_QUOTA.files, "{tag} kept past its quota");
        }
        // Nothing holds a lock now: each sender, filled to its quota and
        // kept two past it, lets go of its oldest two, in order.
        all.now += 1_000_000;
        for t in 0..THREADS {
            let who = Sender::Contact(format!("ctc_t{t}"));
            let room = CONTACT_QUOTA.files - all.ids_alive_of(Kind::Made, att::owner_tag(&who)).len();
            for k in 0..room + 2 {
                all.keep_made(&who, k, "a.txt", &[]);
            }
            assert_eq!(all.ids_alive_of(Kind::Made, att::owner_tag(&who)).len(), CONTACT_QUOTA.files, "{who:?}");
        }
        all.verify(true);
    }
}

// -------------------------------------------------- one content, many ids

/// Threads keep and forget the very same bytes under the same name at once,
/// so a keep keeps finding them in place just as the last other id lets
/// them go: whole, in pieces and as made files. Every keep answers Ok and
/// its file is there, whole, for as long as its id is; once every id is
/// forgotten nothing is left of the bytes.
#[test]
fn the_same_bytes_kept_and_forgotten_at_once_are_never_lost() {
    const THREADS: usize = 8;
    const ROUNDS: usize = 150;
    let dir = Dir::new("one-content", 0);
    let stores = Stores::under(&dir.0);
    let bytes = content(1);
    let start = std::sync::Barrier::new(THREADS);
    std::thread::scope(|scope| {
        for t in 0..THREADS {
            let (stores, bytes, start) = (&stores, &bytes, &start);
            scope.spawn(move || {
                start.wait();
                for k in 0..ROUNDS {
                    let now = START + k as Millis;
                    let who = format!("thread {t} round {k}");
                    let meta = match (t + k) % 3 {
                        0 => att::keep_upload(stores, bytes, Some("a.txt"), Some("text/plain"), now),
                        1 => match att::keep_piece(stores, &format!("same-{t}-{k}"), 0, bytes, true, Some("a.txt"), Some("text/plain"), now) {
                            Ok(Piece::Kept(meta)) => Ok(*meta),
                            Ok(other) => panic!("{who}: {other:?}"),
                            Err(why) => Err(why),
                        },
                        _ => att::keep_bytes(stores, bytes, Some("a.txt"), &Sender::Owner, now, 1 << 20),
                    }
                    .unwrap_or_else(|why| panic!("{who}: {why}"));
                    let found = att::recall(&stores.uploads, &meta.id).unwrap_or_else(|| panic!("{who}: kept with no file"));
                    assert_eq!(&std::fs::read(&found.path).unwrap_or_else(|why| panic!("{who}: {why}")), bytes, "{who}");
                    if !att::forget_unsent(&stores.uploads, &meta.id) {
                        att::forget(&stores.uploads, &meta.id);
                    }
                    assert!(att::recall(&stores.uploads, &meta.id).is_none(), "{who}");
                }
            });
        }
    });
    let sha = pill_proto::sha256_hex(&bytes);
    assert!(!stores.uploads.join(&sha[..2]).join(&sha).exists(), "the last id let the bytes go");
    assert!(!stores.uploads.join(".refs").join(&sha).exists(), "and their list");
}
