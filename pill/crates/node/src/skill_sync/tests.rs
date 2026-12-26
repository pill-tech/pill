use super::*;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use pill_proto::{skill_bundle_hash, SkillId};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-skill-sync-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A stand-in hub's blobs: by hash, and how many pieces were asked.
#[derive(Default)]
struct Blobs {
    bytes: Mutex<HashMap<String, Vec<u8>>>,
    asked: AtomicUsize,
    /// Answers the next read as busy.
    busy_next: std::sync::atomic::AtomicBool,
}

impl Blobs {
    fn keep(&self, bytes: &[u8]) -> String {
        let sha = sha256_hex(bytes);
        self.bytes.lock().unwrap().insert(sha.clone(), bytes.to_vec());
        sha
    }

    /// As the hub answers a read: at most a piece, from the offset.
    fn answer(&self, req: ReadSkillBlob) -> Result<SkillBlobPiece, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.busy_next.swap(false, Ordering::SeqCst) {
            return Ok(SkillBlobPiece { id: req.id, busy: true, error: Some("busy".into()), ..SkillBlobPiece::default() });
        }
        let Some(bytes) = self.bytes.lock().unwrap().get(&req.sha256).cloned() else {
            return Ok(SkillBlobPiece { id: req.id, sha256: req.sha256, offset: req.offset, error: Some("no skill given to a turn on this machine holds that file".into()), ..SkillBlobPiece::default() });
        };
        let start = (req.offset as usize).min(bytes.len());
        let end = (start + req.length.clamp(1, SKILL_BLOB_PIECE_MOST) as usize).min(bytes.len());
        Ok(SkillBlobPiece { id: req.id, sha256: req.sha256, offset: start as u64, size: bytes.len() as u64, length: (end - start) as u64, base64: pill_proto::sandbox_tunnel::b64_encode(&bytes[start..end]), error: None, busy: false })
    }
}

fn entry(path: &str, bytes: &[u8], executable: bool) -> SkillFileEntry {
    SkillFileEntry { path: path.into(), sha256: sha256_hex(bytes), size: bytes.len() as u64, executable }
}

fn skill(slug: &str, files: Vec<SkillFileEntry>) -> ResolvedSkill {
    ResolvedSkill { id: SkillId::parse("skl_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap(), slug: slug.into(), bundle_hash: skill_bundle_hash(&files), files }
}

/// A bundle of a `SKILL.md`, a script that runs, and a file over a piece.
fn bundle(blobs: &Blobs) -> (ResolvedSkill, Vec<u8>) {
    let md = b"---\nname: notes\ndescription: Notes.\n---\n# Notes\n".to_vec();
    let script = b"#!/bin/sh\necho tidy\n".to_vec();
    let big: Vec<u8> = (0..(SKILL_BLOB_PIECE_MOST as usize + 777)).map(|n| (n % 241) as u8).collect();
    for bytes in [&md, &script, &big] {
        blobs.keep(bytes);
    }
    let files = vec![entry(SKILL_MD, &md, false), entry("scripts/tidy.sh", &script, true), entry("references/data.bin", &big, false)];
    (skill("notes", files), big)
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[tokio::test]
async fn a_bundle_is_fetched_once_checked_and_kept_read_only_with_its_runnable_bits() {
    let dir = scratch("fetch");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let (notes, big) = bundle(&blobs);
    let at = cache.ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(at, dir.join(SKILL_CACHE).join(skill_cache_name(&notes.bundle_hash).unwrap()));
    assert!(!at.to_string_lossy().contains("sha256:"), "no `:` in the cache's names");
    assert_eq!(std::fs::read(at.join("references/data.bin")).unwrap(), big);
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4, "the big file in two pieces, the others in one each");
    assert_eq!(mode(&at.join("scripts/tidy.sh")), 0o555, "runnable, read only");
    assert_eq!(mode(&at.join(SKILL_MD)), 0o444, "read only");
    assert_eq!(std::fs::read_to_string(at.join(CACHE_MARK)).unwrap().trim(), notes.bundle_hash);
    // Kept: never fetched again.
    cache.ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4, "a cache hit asks the hub nothing");
    // No stage left beside it; each file kept by its hash, the node's alone.
    let names: Vec<String> = std::fs::read_dir(dir.join(SKILL_CACHE)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name != BLOBS).collect();
    assert_eq!(names.len(), 1, "{names:?}");
    let kept = dir.join(SKILL_CACHE).join(BLOBS);
    assert_eq!(mode(&kept), 0o700);
    for file in &notes.files {
        assert_eq!(mode(&kept.join(&file.sha256)), 0o600, "{}", file.path);
    }
    // A file in it swapped for a link, or taken away: not whole, made
    // whole again from the files the node keeps, nothing asked of the hub.
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_file(at.join(SKILL_MD)).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", at.join(SKILL_MD)).unwrap();
    let (again, fetched) = cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert!(std::fs::symlink_metadata(again.join(SKILL_MD)).unwrap().file_type().is_file(), "made whole again");
    assert!(!fetched, "from what the node keeps");
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4);
    // A kept file changed under the node (its size the same): the bundle
    // is not put together from it; it is let go and fetched again.
    std::fs::set_permissions(&again, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_dir_all(&again).unwrap();
    let script = notes.files.iter().find(|file| file.executable).unwrap();
    std::fs::write(kept.join(&script.sha256), vec![b'x'; script.size as usize]).unwrap();
    assert!(cache.ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap_err().contains("fetched again"));
    assert!(!kept.join(&script.sha256).exists(), "let go");
    cache.ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 5, "that file alone fetched again");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn turns_fetching_the_same_bundle_at_once_fetch_it_once() {
    let dir = scratch("dedupe");
    let cache = Arc::new(Cache::new(dir.join(SKILL_CACHE)));
    let blobs = Arc::new(Blobs::default());
    let (notes, _) = bundle(&blobs);
    let one = |cache: Arc<Cache>, blobs: Arc<Blobs>, notes: ResolvedSkill| async move {
        cache
            .ensure(&notes, |req| {
                let blobs = blobs.clone();
                async move {
                    tokio::task::yield_now().await;
                    blobs.answer(req)
                }
            })
            .await
    };
    let runs: Vec<_> = (0..6).map(|_| tokio::spawn(one(cache.clone(), blobs.clone(), notes.clone()))).collect();
    let mut dirs = BTreeSet::new();
    for run in runs {
        dirs.insert(run.await.unwrap().unwrap());
    }
    assert_eq!(dirs.len(), 1);
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4, "fetched once for all six");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn bytes_or_bundles_that_are_not_what_they_say_are_refused_and_leave_nothing() {
    let dir = scratch("refused");
    let root = dir.join(SKILL_CACHE);
    let cache = Cache::new(root.clone());
    let blobs = Blobs::default();
    let (notes, _) = bundle(&blobs);
    let empty = |root: &Path| std::fs::read_dir(root).map(|dir| dir.count()).unwrap_or(0) == 0;

    // A bundle hash its files do not make: refused before anything is asked.
    let mut forged = notes.clone();
    forged.bundle_hash = format!("sha256:{}", "0".repeat(64));
    assert!(cache.ensure(&forged, |req| std::future::ready(blobs.answer(req))).await.unwrap_err().contains("bundle hash"));
    // Paths out of the folder, into `.git`, twins, a mark of the node's: refused before anything is asked.
    for path in ["../escape.sh", "/etc/passwd", ".git/hooks/post-checkout", "a/../../b", "x\\y", "Scripts/TIDY.sh", ".pill-hub-skill", "refs/.pill-skill"] {
        let mut files = notes.files.clone();
        files.push(entry(path, b"x", false));
        let bad = skill("notes", files);
        assert!(cache.ensure(&bad, |req| std::future::ready(blobs.answer(req))).await.is_err(), "{path}");
    }
    let slug = skill("../notes", notes.files.clone());
    assert!(cache.ensure(&slug, |req| std::future::ready(blobs.answer(req))).await.is_err());
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 0, "nothing asked of the hub for any of these");
    assert!(empty(&root));

    // The hub sends other bytes than the hash names: refused, nothing kept.
    let liar = Blobs::default();
    let md = b"# Real\n".to_vec();
    // As long as the real bytes, so every piece is what was asked.
    liar.bytes.lock().unwrap().insert(sha256_hex(&md), b"# Fake\n".to_vec());
    let honest = skill("real", vec![entry(SKILL_MD, &md, false)]);
    assert!(cache.ensure(&honest, |req| std::future::ready(liar.answer(req))).await.unwrap_err().contains("other bytes"));
    assert!(empty(&root), "no stage, no bundle");

    // The hub refuses: the error is said, nothing kept.
    let unknown = skill("gone", vec![entry(SKILL_MD, b"# never kept\n", false)]);
    assert!(cache.ensure(&unknown, |req| std::future::ready(blobs.answer(req))).await.unwrap_err().contains("no skill given"));
    assert!(empty(&root));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_busy_hub_is_asked_again() {
    let dir = scratch("busy");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    blobs.busy_next.store(true, Ordering::SeqCst);
    let md = b"# Busy\n".to_vec();
    blobs.keep(&md);
    let busy = skill("busy", vec![entry(SKILL_MD, &md, false)]);
    let at = cache.ensure(&busy, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(std::fs::read(at.join(SKILL_MD)).unwrap(), md);
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 2, "busy once, then answered");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_piece_must_be_what_was_asked() {
    let sha = "ab".repeat(32);
    let req = ReadSkillBlob { id: "r".into(), sha256: sha.clone(), offset: 4, length: 4 };
    let good = SkillBlobPiece { id: "r".into(), sha256: sha.clone(), offset: 4, size: 8, length: 4, base64: pill_proto::sandbox_tunnel::b64_encode(b"abcd"), error: None, busy: false };
    assert_eq!(checked_piece(&req, &good, 8).unwrap(), b"abcd");
    let bad = |change: &dyn Fn(&mut SkillBlobPiece)| {
        let mut piece = good.clone();
        change(&mut piece);
        checked_piece(&req, &piece, 8).unwrap_err()
    };
    assert!(bad(&|p| p.sha256 = "cd".repeat(32)).contains("another file"));
    assert!(bad(&|p| p.offset = 0).contains("another file"));
    assert!(bad(&|p| p.size = 9).contains("another file"));
    assert!(bad(&|p| p.length = 5).contains("length"));
    assert!(bad(&|p| p.length = 0).contains("length"), "nothing while there is more");
    assert!(bad(&|p| p.base64 = pill_proto::sandbox_tunnel::b64_encode(&[0; 64])).contains("more than"));
    assert!(bad(&|p| p.base64 = pill_proto::sandbox_tunnel::b64_encode(b"abc")).contains("another length"));
    assert!(bad(&|p| p.error = Some("refused".into())).contains("refused"));
}

/// A large skill (hundreds of files): up to [`BLOB_FETCH_AT_ONCE`] of its
/// files fetched at once, never more; a fetch cut off part way (a turn's
/// time up) keeps every file that came whole, and the next fetch asks only
/// for the rest; a file two skills share is fetched once.
#[tokio::test]
async fn a_large_skill_is_fetched_a_few_files_at_once_and_goes_on_from_where_it_was_cut_off() {
    let dir = scratch("large");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Arc::new(Blobs::default());
    let md = b"---\nname: big\ndescription: Big.\n---\n# Big\n".to_vec();
    blobs.keep(&md);
    let mut files = vec![entry(SKILL_MD, &md, false)];
    for n in 0..460 {
        let bytes = format!("reference {n}\n").into_bytes();
        blobs.keep(&bytes);
        files.push(entry(&format!("refs/r{n:03}.md"), &bytes, false));
    }
    let big = skill("big", files);
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    // A hub that answers slowly, `answers` pieces at most, then never
    // again (a line gone quiet).
    let slow = |blobs: Arc<Blobs>, now: Arc<AtomicUsize>, most: Arc<AtomicUsize>, answers: usize| {
        let served = Arc::new(AtomicUsize::new(0));
        move |req: ReadSkillBlob| {
            let (blobs, now, most, served) = (blobs.clone(), now.clone(), most.clone(), served.clone());
            async move {
                if served.fetch_add(1, Ordering::SeqCst) >= answers {
                    std::future::pending::<()>().await;
                }
                let at = now.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(at, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(3)).await;
                now.fetch_sub(1, Ordering::SeqCst);
                blobs.answer(req)
            }
        }
    };
    let kept = |dir: &Path| std::fs::read_dir(dir.join(SKILL_CACHE).join(BLOBS)).map(|entries| entries.flatten().filter(|entry| pill_proto::sha256_hex_ok(&entry.file_name().to_string_lossy())).count()).unwrap_or(0);
    // Cut off part way, as a turn's time runs out: once the hub's 100
    // answers are all kept (the line has gone quiet), not after a fixed
    // time, which a busy machine may not have reached them in.
    let quiet = async {
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while kept(&dir) < 100 {
            assert!(std::time::Instant::now() < until, "the hub's answers were never all kept: {}", kept(&dir));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        _ = cache.ensure(&big, slow(blobs.clone(), now.clone(), most.clone(), 100)) => panic!("whole, though the hub went quiet before it was"),
        () = quiet => {}
    }
    let before = kept(&dir);
    assert_eq!(before, 100, "every file that came whole is kept");
    let asked_before = blobs.asked.load(Ordering::SeqCst);
    assert_eq!(asked_before, 100);
    // Again: only the rest is asked for.
    let (at, fetched) = cache.ensure_fetched(&big, slow(blobs.clone(), now.clone(), most.clone(), usize::MAX)).await.unwrap();
    assert!(fetched);
    assert_eq!(blobs.asked.load(Ordering::SeqCst) - asked_before, big.files.len() - before, "never a file kept already");
    assert_eq!(std::fs::read_to_string(at.join("refs/r459.md")).unwrap(), "reference 459\n");
    assert_eq!(cached_bundle_files(&at), big.files.len());
    let most = most.load(Ordering::SeqCst);
    assert!(most > 1 && most <= BLOB_FETCH_AT_ONCE, "files fetched at once: {most}");
    // Another skill sharing all but one file: that one alone is fetched.
    let extra = b"# Extra\n".to_vec();
    blobs.keep(&extra);
    let mut shared = big.files.clone();
    shared.push(entry("extra.md", &extra, false));
    let asked = blobs.asked.load(Ordering::SeqCst);
    cache.ensure(&skill("bigger", shared), |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst) - asked, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Turns fetching large skills at once ask the hub for no more than
/// [`PIECES_AT_ONCE`] pieces at once, all of them together.
#[tokio::test]
async fn turns_fetching_at_once_ask_the_hub_a_few_pieces_at_once_in_all() {
    let dir = scratch("pieces");
    let cache = Arc::new(Cache::new(dir.join(SKILL_CACHE)));
    let blobs = Arc::new(Blobs::default());
    let skills: Vec<ResolvedSkill> = (0..3)
        .map(|k| {
            let md = format!("# Skill {k}\n").into_bytes();
            blobs.keep(&md);
            let mut files = vec![entry(SKILL_MD, &md, false)];
            for n in 0..40 {
                let bytes = format!("skill {k} file {n}\n").into_bytes();
                blobs.keep(&bytes);
                files.push(entry(&format!("refs/f{n}.md"), &bytes, false));
            }
            let mut skill = skill(&format!("s{k}"), files);
            skill.id = SkillId::parse(&format!("skl_01ARZ3NDEKTSV4RRFFQ69G5F1{k}")).unwrap();
            skill
        })
        .collect();
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let runs: Vec<_> = skills
        .into_iter()
        .map(|skill| {
            let (cache, blobs, now, most) = (cache.clone(), blobs.clone(), now.clone(), most.clone());
            tokio::spawn(async move {
                cache
                    .ensure(&skill, move |req| {
                        let (blobs, now, most) = (blobs.clone(), now.clone(), most.clone());
                        async move {
                            let at = now.fetch_add(1, Ordering::SeqCst) + 1;
                            most.fetch_max(at, Ordering::SeqCst);
                            tokio::time::sleep(Duration::from_millis(2)).await;
                            now.fetch_sub(1, Ordering::SeqCst);
                            blobs.answer(req)
                        }
                    })
                    .await
            })
        })
        .collect();
    for run in runs {
        run.await.unwrap().unwrap();
    }
    let most = most.load(Ordering::SeqCst);
    assert!(most > BLOB_FETCH_AT_ONCE && most <= PIECES_AT_ONCE, "pieces asked at once, every turn together: {most}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The files in a cached bundle's folder, its mark aside.
fn cached_bundle_files(at: &Path) -> usize {
    fn walk(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().flatten().map(|entry| if entry.file_type().unwrap().is_dir() { walk(&entry.path()) } else { 1 }).sum()
    }
    walk(at) - 1
}

/// The files the cache keeps by hash are let go once unused for long, a
/// file left half written once its few minutes are past, and past the cap
/// those used longest ago first, never one used within those minutes;
/// anything not the cache's own is left.
#[test]
fn the_files_kept_by_hash_are_let_go_oldest_first_within_their_cap() {
    let dir = scratch("blobs");
    let blobs = dir.join(BLOBS);
    std::fs::create_dir_all(&blobs).unwrap();
    let ago = |secs: u64| std::time::SystemTime::now() - Duration::from_secs(secs);
    let put = |name: &str, len: usize, at: std::time::SystemTime| {
        std::fs::write(blobs.join(name), vec![0u8; len]).unwrap();
        std::fs::File::options().write(true).open(blobs.join(name)).unwrap().set_modified(at).unwrap();
    };
    let (stale, old, older, fresh) = ("a".repeat(64), "b".repeat(64), "c".repeat(64), "d".repeat(64));
    put(&stale, 10, ago(40 * 24 * 3600));
    put(&older, 1000, ago(3 * 3600));
    put(&old, 1000, ago(2 * 3600));
    put(&fresh, 1000, ago(1));
    put(&format!("{BLOB_STAGE}{}.1.2", "e".repeat(64)), 10, ago(3600));
    put(&format!("{BLOB_STAGE}{}.1.3", "f".repeat(64)), 10, ago(1));
    put("notes.txt", 10, ago(40 * 24 * 3600));
    sweep_blobs(&blobs, CACHE_KEPT, STAGE_KEPT, 1_500);
    let mut left: Vec<String> = std::fs::read_dir(&blobs).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    let mut wanted = vec![fresh.clone(), "notes.txt".to_owned(), format!("{BLOB_STAGE}{}.1.3", "f".repeat(64))];
    wanted.sort();
    // Unused past kept: gone; past the cap, the one used longest ago, then
    // the next, until what is left fits; a stage left long ago gone.
    assert_eq!(left, wanted);
    // A file used within its minutes stays even over the cap.
    sweep_blobs(&blobs, CACHE_KEPT, STAGE_KEPT, 0);
    assert!(blobs.join(&fresh).exists(), "used just now");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cache_lets_go_only_of_old_bundles_and_stages_of_its_own() {
    let dir = scratch("sweep");
    let root = dir.join(SKILL_CACHE);
    let (old, young, theirs) = (format!("sha256-{}", "a".repeat(64)), format!("sha256-{}", "b".repeat(64)), "notes".to_owned());
    for name in [&old, &young, &theirs] {
        std::fs::create_dir_all(root.join(name)).unwrap();
        std::fs::write(root.join(name).join(CACHE_MARK), "x").unwrap();
    }
    let stage = root.join(format!("{CACHE_STAGE}{young}.1.2"));
    std::fs::create_dir_all(&stage).unwrap();
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(40 * 24 * 60 * 60);
    std::fs::File::options().write(true).open(root.join(&old).join(CACHE_MARK)).unwrap().set_modified(long_ago).unwrap();
    std::fs::File::options().write(true).open(root.join(&theirs).join(CACHE_MARK)).unwrap().set_modified(long_ago).unwrap();
    sweep_cache(&root, CACHE_KEPT, STAGE_KEPT, CACHE_MAX_BYTES, &BTreeSet::new());
    assert!(!root.join(&old).exists(), "unused for longer than kept");
    assert!(root.join(&young).exists(), "used lately");
    assert!(root.join(&theirs).exists(), "not one of ours");
    assert!(stage.exists(), "a stage made just now");
    sweep_cache(&root, Duration::ZERO, Duration::ZERO, CACHE_MAX_BYTES, &BTreeSet::from([young.clone()]));
    assert!(root.join(&young).exists() && stage.exists(), "held by a fetch now");
    // A stage older than its few minutes goes, the bundle used lately stays.
    let earlier = std::time::SystemTime::now() - STAGE_KEPT - Duration::from_secs(60);
    crate::test_files::set_dir_modified(&stage, earlier);
    sweep_cache(&root, CACHE_KEPT, STAGE_KEPT, CACHE_MAX_BYTES, &BTreeSet::new());
    assert!(!stage.exists() && root.join(&young).exists(), "a stage a fetch left is let go within minutes");
    sweep_cache(&root, Duration::ZERO, STAGE_KEPT, CACHE_MAX_BYTES, &BTreeSet::new());
    assert!(!root.join(&young).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Past its byte cap, the cache lets go of the bundles used longest ago
/// first, never one a fetch holds; and it is the node's alone (`0700`).
#[cfg(unix)]
#[tokio::test]
async fn the_cache_keeps_to_its_bytes_used_longest_ago_first_and_is_the_nodes_alone() {
    let dir = scratch("lru");
    let root = dir.join(SKILL_CACHE);
    let bundles: Vec<String> = ["c", "d", "e", "f"].iter().map(|x| format!("sha256-{}", x.repeat(64))).collect();
    for (n, name) in bundles.iter().enumerate() {
        std::fs::create_dir_all(root.join(name).join("refs")).unwrap();
        std::fs::write(root.join(name).join("refs/data.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(root.join(name).join(CACHE_MARK), "x").unwrap();
        // c used longest ago, f most lately.
        let at = std::time::SystemTime::now() - Duration::from_secs(3600 * (4 - n as u64));
        std::fs::File::options().write(true).open(root.join(name).join(CACHE_MARK)).unwrap().set_modified(at).unwrap();
    }
    // Room for one and a half of the three not held: the two used longest
    // ago go; the held one is never counted nor let go.
    sweep_cache(&root, CACHE_KEPT, STAGE_KEPT, 1_500, &BTreeSet::from([bundles[0].clone()]));
    let left: Vec<bool> = bundles.iter().map(|name| root.join(name).exists()).collect();
    assert_eq!(left, [true, false, false, true], "held c stays; d and e go; f stays");
    // A bundle fetched makes the cache's folder the node's alone.
    let cache = Cache::new(root.clone());
    let blobs = Blobs::default();
    let md = b"# Mine\n".to_vec();
    blobs.keep(&md);
    cache.ensure(&skill("mine", vec![entry(SKILL_MD, &md, false)]), |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(mode(&root), 0o700);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A look at the node's own skill folders stops once its time is up, with
/// what it found by then.
#[test]
fn the_look_at_the_nodes_own_folders_stops_in_time() {
    let dir = scratch("detect-deadline");
    let (home, data) = (dir.join("home"), dir.join("data"));
    std::fs::create_dir_all(home.join(".claude/skills/one")).unwrap();
    std::fs::write(home.join(".claude/skills/one/SKILL.md"), "x").unwrap();
    let paths = crate::harness_tools::Paths::with_home(&data, home);
    assert!(detect_within(&paths, &pill_proto::wire::Settings::default(), Duration::ZERO).is_empty(), "no time: nothing");
    assert_eq!(detect_within(&paths, &pill_proto::wire::Settings::default(), DETECT_WITHIN).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn row(thread: &str, folder: &Path, parent: Option<&str>, harness: &str) -> crate::store::ThreadRow {
    crate::store::ThreadRow {
        thread: pill_proto::ThreadId::parse(thread).unwrap(),
        chat: format!("chat-{thread}"),
        title: "t".into(),
        harness: harness.into(),
        model: None,
        folder: folder.to_string_lossy().into_owned(),
        parent: parent.map(|p| pill_proto::ThreadId::parse(p).unwrap()),
        token: None,
        merge: String::new(),
        quiet_after_ms: None,
        created_at: 1,
        ask_before: Default::default(),
        effort: None,
        run_auth: None,
    }
}

/// Where a turn's skills land (#S2 P1-2, P2-1, P2-4c): in the thread's own
/// working folder; in a cloud sandbox's workspace (`sandbox_server`) for
/// the thread it was made for; but for a thread that shares its working
/// folder (a member's checkout, the folder of the thread that started it,
/// a sandbox's workspace for a helper) in its own folder of them, read
/// only, and the shared folder is never written in nor pruned: a helper
/// never takes its parent's skills away.
#[cfg(unix)]
#[test]
fn a_turns_skills_land_in_its_own_folder_whenever_its_working_folder_is_shared() {
    let dir = scratch("lay-out-where");
    let paths = crate::harness_tools::Paths::with_home(&dir.join("data"), dir.join("home"));
    let cache = Cache::new(dir.join("data").join(SKILL_CACHE));
    let settings = pill_proto::wire::Settings::default();
    let given = |slug: &str| -> Vec<(ResolvedSkill, Option<PathBuf>)> {
        let at = dir.join("cached").join(slug);
        std::fs::create_dir_all(&at).unwrap();
        let text = format!("# {slug}\n");
        std::fs::write(at.join(SKILL_MD), &text).unwrap();
        vec![(skill(slug, vec![entry(SKILL_MD, text.as_bytes(), false)]), Some(at))]
    };
    let active = PathBuf::from(crate::harness_tools::HUB_SKILL_DIR_DEFAULT);
    let (parent, helper) = ("thr_01JD0000000000000000000001", "thr_01JD0000000000000000000002");
    let parent_folder = paths.data.join("threads").join(parent);
    std::fs::create_dir_all(&parent_folder).unwrap();

    // Its own folder: laid out there.
    let own = row(parent, &parent_folder, None, "mock");
    assert!(lay_out_on_disk(&given("parents"), false, &own, &settings, &paths, false, false, &cache, Some(&[][..])).changed);
    assert!(parent_folder.join(&active).join("parents/SKILL.md").is_file());

    // A helper in its parent's folder: in its own folder of them, read only;
    // the parent's are never taken away.
    let help = row(helper, &parent_folder, Some(parent), "mock");
    assert!(shares_folder(&paths, &help, false));
    lay_out_on_disk(&given("helpers"), false, &help, &settings, &paths, false, false, &cache, Some(&[][..]));
    let helper_own = crate::harness_tools::hub_skills_own(&paths, helper);
    assert!(helper_own.join(&active).join("helpers/SKILL.md").is_file());
    assert_eq!(mode(&helper_own.join(&active).join("helpers/SKILL.md")), 0o444);
    assert!(parent_folder.join(&active).join("parents/SKILL.md").is_file(), "the parent's stay");
    assert!(!parent_folder.join(&active).join("helpers").exists(), "never in the folder it shares");

    // A member's checkout: the same, nothing written there.
    let members = dir.join("members-checkout");
    std::fs::create_dir_all(&members).unwrap();
    let reader = row("thr_01JD0000000000000000000003", &members, None, "mock");
    lay_out_on_disk(&given("readers"), false, &reader, &settings, &paths, false, false, &cache, Some(&[][..]));
    assert!(std::fs::read_dir(&members).unwrap().next().is_none(), "the member's checkout untouched");
    assert!(crate::harness_tools::hub_skills_own(&paths, "thr_01JD0000000000000000000003").join(&active).join("readers/SKILL.md").is_file());

    // A cloud sandbox: the workspace is its thread's, laid out and pruned
    // there; a helper sharing it gets its own folder, and never prunes it.
    let workspace = dir.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let boxed = row("thr_01JD0000000000000000000004", &workspace, None, "mock");
    lay_out_on_disk(&given("boxed"), false, &boxed, &settings, &paths, true, false, &cache, Some(&[][..]));
    assert!(workspace.join(&active).join("boxed/SKILL.md").is_file());
    let boxed_helper = row("thr_01JD0000000000000000000005", &workspace, Some("thr_01JD0000000000000000000004"), "mock");
    lay_out_on_disk(&[], false, &boxed_helper, &settings, &paths, true, false, &cache, Some(&[][..]));
    assert!(workspace.join(&active).join("boxed/SKILL.md").is_file(), "a helper given none never prunes the workspace");
    let changed = lay_out_on_disk(&[], false, &boxed, &settings, &paths, true, false, &cache, Some(&[][..]));
    assert!(changed.changed && !workspace.join(&active).join("boxed").exists(), "its own thread's next turn, given none, does");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A turn given no skill is passed over only where nothing is left to take
/// away: never after a turn that was given one, nor while anything stands
/// in a place skills may be, whoever put it there and whenever; and never a
/// thread that shares its folder. Where it is passed over, laying out none
/// would change nothing.
#[cfg(unix)]
#[test]
fn a_turn_given_no_skill_is_passed_over_only_where_none_is_left() {
    let dir = scratch("lay-out-none");
    let paths = crate::harness_tools::Paths::with_home(&dir.join("data"), dir.join("home"));
    let cache = Cache::new(dir.join("data").join(SKILL_CACHE));
    let settings = pill_proto::wire::Settings {
        harnesses: vec![pill_proto::wire::HarnessSettings {
            harness: "mock".into(),
            tools: Some(pill_proto::wire::HarnessTools { skills: Some("{home}/skills".into()), project_skills: Some(".mock/skills".into()), mcp: None }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let thread = "thr_01JD0000000000000000000001";
    let folder = paths.data.join("threads").join(thread);
    std::fs::create_dir_all(&folder).unwrap();
    let own = row(thread, &folder, None, "mock");
    let passed = |row: &crate::store::ThreadRow| nothing_to_lay_out(row, &settings, &paths, false, true);
    let lay = |skills: &[(ResolvedSkill, Option<PathBuf>)]| lay_out_on_disk(skills, false, &own, &settings, &paths, false, true, &cache, Some(&[][..]));

    // Made a moment ago: nothing there, nothing to do, and doing it anyway
    // changes nothing.
    assert!(passed(&own), "a thread with none ever");
    let before = listing(&folder);
    assert!(!lay(&[]).changed);
    assert_eq!(listing(&folder), before, "laying out none is the same as passing it over");

    // Given one, then none: looked at, and taken away.
    let cached = dir.join("cached/notes");
    std::fs::create_dir_all(&cached).unwrap();
    std::fs::write(cached.join(SKILL_MD), "# notes\n").unwrap();
    assert!(lay(&[(skill("notes", vec![entry(SKILL_MD, b"# notes\n", false)]), Some(cached))]).changed);
    let laid = folder.join(".mock/skills/notes");
    assert!(laid.join(SKILL_MD).is_file());
    assert!(!passed(&own), "one laid out before is never passed over");
    // Nor on another harness, whose own folder of skills is elsewhere.
    assert!(!passed(&row(thread, &folder, None, "other")), "nor once the thread switched harness");
    assert!(lay(&[]).changed && !laid.exists(), "taken away");
    assert!(passed(&own), "and then there is none left");

    // Anything in a place they may be, or that names them, is looked at.
    let record = folder.join(crate::harness_tools::HUB_RECORD);
    std::fs::write(&record, "{}").unwrap();
    assert!(!passed(&own), "a record of some laid out");
    std::fs::remove_file(&record).unwrap();
    let home = paths.write_target("mock", "{home}/skills").unwrap();
    for at in [
        folder.join(crate::harness_tools::HUB_OVERLAYS),
        folder.join(crate::harness_tools::HUB_SKILLS_OWN).join(".agents"),
        folder.join(crate::harness_tools::HUB_SKILL_DIR_DEFAULT).join(".pill-hub-new.1"),
        home.join("linked-before"),
    ] {
        std::fs::create_dir_all(&at).unwrap();
        assert!(!passed(&own), "{}", at.display());
        std::fs::remove_dir(&at).unwrap();
        assert!(passed(&own), "gone again: {}", at.display());
    }
    // A link in the place of one of those folders is never taken for none.
    std::fs::remove_dir_all(folder.join(".mock/skills")).unwrap();
    std::os::unix::fs::symlink(dir.join("nowhere"), folder.join(".mock/skills")).unwrap();
    assert!(!passed(&own), "a link, even to nothing");
    std::fs::remove_file(folder.join(".mock/skills")).unwrap();
    // What the node linked before stays on a hub that keeps no skills:
    // nothing of the home is to be done then.
    std::fs::create_dir_all(home.join("linked-before")).unwrap();
    assert!(nothing_to_lay_out(&own, &settings, &paths, false, false) && !passed(&own));

    // A thread in a folder it shares has one of its own made each turn.
    std::fs::remove_dir_all(&home).unwrap();
    let helper = row("thr_01JD0000000000000000000002", &folder, Some(thread), "mock");
    assert!(passed(&own) && !passed(&helper));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn the_skill_folders_on_a_machine_are_listed_bounded_and_never_changed() {
    let dir = scratch("detect");
    let (home, data) = (dir.join("home"), dir.join("data"));
    let paths = crate::harness_tools::Paths::with_home(&data, home.clone());
    let write = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(home.join(".claude/skills/Review Kit/SKILL.md"), "---\nname: review\n---\n");
    write(home.join(".claude/skills/Review Kit/scripts/run.sh"), "echo 1\n");
    write(home.join(".agents/skills/no-md/README.md"), "nothing\n");
    write(home.join(".claude/skills/.hidden/SKILL.md"), "x");
    write(dir.join("outside/secret/a.txt"), "0123456789");
    // A link inside a skill's folder, out of it: never followed.
    std::os::unix::fs::symlink(dir.join("outside"), home.join(".claude/skills/Review Kit/escape")).unwrap();
    // The node's own entry, a link to a folder of the member's, and a home's
    // link to it: listed once, followed once.
    write(dir.join("mine/kit/SKILL.md"), "# kit\n");
    std::fs::create_dir_all(data.join("skills")).unwrap();
    std::os::unix::fs::symlink(dir.join("mine/kit"), data.join("skills/kit")).unwrap();
    std::fs::create_dir_all(data.join("homes/claude-code/skills")).unwrap();
    std::os::unix::fs::symlink(data.join("skills/kit"), data.join("homes/claude-code/skills/kit")).unwrap();
    let before = listing(&dir);

    let found = detect(&paths, &pill_proto::wire::Settings::default());
    let by: HashMap<&str, &LocalSkillDetected> = found.iter().map(|skill| (skill.slug.as_str(), skill)).collect();
    assert_eq!(found.len(), 3, "{found:?}");
    let review = by["review-kit"];
    assert!(review.has_skill_md && review.path.ends_with(".claude/skills/Review Kit"));
    assert_eq!((review.file_count, review.total_bytes), (2, 21 + 7), "the link out of it is not walked");
    assert!(!by["no-md"].has_skill_md);
    assert!(by["kit"].has_skill_md && by["kit"].file_count == 1);
    assert!(found.iter().all(|skill| !skill.already_on_hub), "the hub's to say");
    assert_eq!(listing(&dir), before, "nothing changed on the disk");
    assert_eq!(slug_of("Hello World!"), Some("hello-world-".into()));
    assert_eq!(slug_of("__"), None);
    assert_eq!(slug_of(&"x".repeat(100)).unwrap().len(), 64);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every path under `dir`, with its size and mode, links not followed.
#[cfg(unix)]
fn listing(dir: &Path) -> Vec<(PathBuf, u64, u32)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).unwrap().flatten() {
            let meta = std::fs::symlink_metadata(entry.path()).unwrap();
            out.push((entry.path(), meta.len(), meta.permissions().mode()));
            if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    out.sort();
    out
}
